use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::math::{Vec3D, add, mul_scalar, normalize, sub};
use crate::mesh::{FaceId, PolyMesh};
use crate::texture::baked::{BakedPixels, rgba_srgb, unit_byte};

mod dilation;

pub(crate) struct SurfaceTriangle {
    pub(crate) face: usize,
    pub(crate) positions: [Vec3D; 3],
    pub(crate) normal: Vec3D,
    pub(crate) uv0: [[f32; 2]; 3],
    pub(crate) material: MaterialSlotId,
}

pub(crate) fn delivered_triangles(
    mesh: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<SurfaceTriangle>, ModelError> {
    let count = mesh.faces.iter().try_fold(0usize, |sum, face| {
        control.check()?;
        sum.checked_add(face.corners.len().saturating_sub(2))
            .ok_or_else(overflow)
    })?;
    ledger.charge_work(count)?;
    let mut triangles = buffer(count, ledger)?;
    for (face_id, face) in mesh.faces.iter().enumerate() {
        control.check()?;
        let face_index = FaceId(u32::try_from(face_id).map_err(|_| overflow())?);
        let corners = face.corners.len();
        // Includes the delivered index buffer and planar projection/earcut scratch.
        ledger.charge_buffer(corners, 160)?;
        let triangulation_work = if mesh.has_tessellation(face_index) {
            corners
        } else {
            product(corners, corners)?
        };
        ledger.charge_work(triangulation_work)?;
        for triangle in mesh.triangulate_face_with_control(face_index, control)? {
            control.check()?;
            let corners = triangle.map(|i| face.corners[i]);
            let normal = normalize(mesh.triangle_area_vector(face_index, corners)?)
                .ok_or_else(|| invalid("surface triangle has no geometric normal"))?;
            triangles.push(SurfaceTriangle {
                face: face_id,
                positions: corners.map(|c| mesh.positions[c.vertex.0 as usize]),
                normal,
                uv0: corners.map(|c| c.uv0),
                material: face.meta.material,
            });
        }
    }
    if triangles.is_empty() {
        return Err(invalid("surface atlas requires delivered triangles"));
    }
    Ok(triangles)
}

pub(crate) struct Atlas<'a> {
    pub(crate) triangles: &'a [SurfaceTriangle],
    pub(crate) islands: &'a [usize],
    pub(crate) resolution: u32,
    pub(crate) gutter_px: u32,
}

pub(crate) struct Texel {
    pub(crate) triangle: usize,
    pub(crate) position: Vec3D,
    pub(crate) weights: [f64; 3],
}

pub(crate) struct SurfaceColor {
    pub(crate) base: [f32; 4],
    /// Occlusion, roughness, and metallic, respectively.
    pub(crate) orm: [f32; 3],
}

pub(crate) struct RasterMaps {
    pub(crate) base: BakedPixels,
    pub(crate) orm: Option<BakedPixels>,
}

impl RasterMaps {
    pub(crate) fn new(
        resolution: u32,
        need_orm: bool,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let base = BakedPixels::new(resolution, [0; 4], ledger, control)?;
        let orm = need_orm
            .then(|| BakedPixels::new(resolution, [255, 255, 0, 255], ledger, control))
            .transpose()?;
        Ok(Self { base, orm })
    }

    fn write(&mut self, pixel: usize, color: SurfaceColor) {
        self.base.data[pixel] = rgba_srgb(color.base);
        if let Some(orm) = &mut self.orm {
            let [r, g, b] = color.orm.map(unit_byte);
            orm.data[pixel] = [r, g, b, 255];
        }
    }

    fn copy(&mut self, dest: usize, source: usize) {
        self.base.data[dest] = self.base.data[source];
        if let Some(orm) = &mut self.orm {
            orm.data[dest] = orm.data[source];
        }
    }

    pub(crate) fn render(
        &mut self,
        atlas: Atlas<'_>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
        mut shade: impl FnMut(Texel, &mut ModelLedger) -> Result<SurfaceColor, ModelError>,
    ) -> Result<(), ModelError> {
        let side = atlas.resolution as usize;
        let count = product(side, side)?;
        ledger.charge_work(count)?;
        let mut owners = buffer(count, ledger)?;
        for row in 1..=side {
            control.check()?;
            owners.resize(row * side, u32::MAX);
        }
        ledger.charge_work(atlas.triangles.len())?;
        let mut islands = buffer(atlas.triangles.len(), ledger)?;
        islands.resize(atlas.triangles.len(), IslandCoverage::default());
        for (id, (triangle, &island)) in atlas.triangles.iter().zip(atlas.islands).enumerate() {
            control.check()?;
            let island_info = &mut islands[island];
            island_info.first.get_or_insert(id);
            let uv = triangle.uv0.map(|p| p.map(|x| f64::from(x) * side as f64));
            let area = orient(uv[0], uv[1], uv[2]);
            let [lo_x, hi_x] = pixel_bounds(uv.map(|xy| xy[0]), side);
            let [lo_y, hi_y] = pixel_bounds(uv.map(|xy| xy[1]), side);
            ledger.charge_work(product(hi_x - lo_x, hi_y - lo_y)?)?;
            for y in lo_y..hi_y {
                control.check()?;
                for x in lo_x..hi_x {
                    let pixel = y * side + x;
                    if owners[pixel] != u32::MAX {
                        continue;
                    }
                    let p = [x as f64 + 0.5, y as f64 + 0.5];
                    let edges = [
                        orient(uv[1], uv[2], p),
                        orient(uv[2], uv[0], p),
                        orient(uv[0], uv[1], p),
                    ];
                    if edges.iter().all(|&edge| {
                        edge == 0.0 || edge.is_sign_positive() == area.is_sign_positive()
                    }) {
                        let weights = edges.map(|edge| edge / area);
                        self.write(pixel, shade(texel(id, triangle, weights), ledger)?);
                        owners[pixel] = island as u32;
                        island_info.covered = true;
                    }
                }
            }
        }
        // A subpixel chart still needs a texel to sample and to seed its gutter.
        ledger.charge_work(islands.len())?;
        for (island, coverage) in islands.iter().enumerate() {
            let Some(triangle) = coverage.first.filter(|_| !coverage.covered) else {
                continue;
            };
            control.check()?;
            let triangle_data = &atlas.triangles[triangle];
            let weights = [1.0 / 3.0; 3];
            let [x, y] =
                interpolate_uv(triangle_data.uv0, weights).map(|uv| (uv * side as f64) as usize);
            let pixel = y.min(side - 1) * side + x.min(side - 1);
            if owners[pixel] != u32::MAX {
                return Err(invalid(
                    "UV islands cannot be rasterized independently at this resolution",
                ));
            }
            self.write(
                pixel,
                shade(texel(triangle, triangle_data, weights), ledger)?,
            );
            owners[pixel] = island as u32;
        }
        dilation::dilate(
            self,
            &owners,
            side,
            atlas.gutter_px as usize,
            ledger,
            control,
        )
    }
}

#[derive(Clone, Default)]
struct IslandCoverage {
    first: Option<usize>,
    covered: bool,
}

fn texel(triangle: usize, data: &SurfaceTriangle, weights: [f64; 3]) -> Texel {
    let [a, b, c] = data.positions;
    let position = add(
        a,
        add(
            mul_scalar(sub(b, a), weights[1]),
            mul_scalar(sub(c, a), weights[2]),
        ),
    );
    Texel {
        triangle,
        position,
        weights,
    }
}

pub(crate) fn interpolate_uv(uv: [[f32; 2]; 3], weights: [f64; 3]) -> [f64; 2] {
    std::array::from_fn(|j| {
        uv.iter()
            .zip(weights)
            .map(|(uv, weight)| f64::from(uv[j]) * weight)
            .sum()
    })
}

fn pixel_bounds(values: [f64; 3], side: usize) -> [usize; 2] {
    let lo = values.into_iter().fold(f64::INFINITY, f64::min);
    let hi = values.into_iter().fold(f64::NEG_INFINITY, f64::max);
    [
        (lo - 0.5).ceil() as usize,
        ((hi - 0.5).floor() + 1.0) as usize,
    ]
    .map(|i| i.min(side))
}

fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

pub(crate) fn buffer<T>(capacity: usize, ledger: &mut ModelLedger) -> Result<Vec<T>, ModelError> {
    ledger.charge_buffer(capacity, size_of::<T>())?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(capacity)
        .map_err(|err| ModelError::new(ModelErrorKind::BudgetExceeded, err.to_string()))?;
    Ok(values)
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
