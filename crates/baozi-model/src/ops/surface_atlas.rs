use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::math::{Vec3D, add, mul_scalar, normalize, sub};
use crate::mesh::{FaceId, PolyMesh};
use crate::ops::auto_uv::orient_robust;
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
    let triangles = surface_triangles(mesh, None, ledger, control)?;
    if triangles.is_empty() {
        return Err(invalid("surface atlas requires delivered triangles"));
    }
    Ok(triangles)
}

pub(crate) fn surface_triangles(
    mesh: &PolyMesh,
    selection: Option<&[bool]>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<SurfaceTriangle>, ModelError> {
    let selected = |id| selection.is_none_or(|faces| faces[id]);
    let count = mesh
        .faces
        .iter()
        .enumerate()
        .try_fold(0usize, |sum, (id, face)| {
            control.check()?;
            sum.checked_add(if selected(id) {
                face.corners.len().saturating_sub(2)
            } else {
                0
            })
            .ok_or_else(overflow)
        })?;
    ledger.charge_work(count)?;
    let mut triangles = buffer(count, ledger)?;
    for (face_id, face) in mesh.faces.iter().enumerate() {
        control.check()?;
        if !selected(face_id) {
            continue;
        }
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
    Ok(triangles)
}

pub(crate) struct Atlas<'a> {
    pub(crate) triangles: &'a [SurfaceTriangle],
    pub(crate) islands: &'a [usize],
    pub(crate) resolution: u32,
    pub(crate) dilation_px: u32,
    pub(crate) active_faces: Option<&'a [bool]>,
}

pub(crate) struct Texel {
    pub(crate) triangle: usize,
    pub(crate) position: Vec3D,
    pub(crate) weights: [f64; 3],
    pub(crate) pixel: [usize; 2],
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
        ledger.charge_bake_work(product(count, 3)?)?;
        let mut owners = buffer(count, ledger)?;
        let mut candidates = buffer(count, ledger)?;
        for row in 1..=side {
            control.check()?;
            owners.resize(row * side, u32::MAX);
            candidates.resize(row * side, Candidate::EMPTY);
        }
        ledger.charge_bake_work(product(atlas.triangles.len(), 2)?)?;
        for (id, triangle) in atlas.triangles.iter().enumerate() {
            control.check()?;
            let projected = PixelTriangle::atlas(triangle, side)?;
            let owner = u32::try_from(id).map_err(|_| overflow())?;
            let active = atlas.active_faces.is_none_or(|faces| faces[triangle.face]);
            let [[lo_x, hi_x], [lo_y, hi_y]] = projected.bounds([side; 2], true);
            ledger.charge_bake_work(product(hi_x - lo_x, hi_y - lo_y)?)?;
            for y in lo_y..hi_y {
                control.check()?;
                for x in lo_x..hi_x {
                    let pixel = y * side + x;
                    if owners[pixel] == u32::MAX
                        && let Some(weights) = projected.center_weights(pixel_center(x, y))
                    {
                        if active {
                            self.write(pixel, shade(texel(id, triangle, weights, [x, y]), ledger)?);
                        }
                        owners[pixel] = owner;
                    }
                }
            }
        }
        // Ownership still describes center coverage during this pass. Collect all
        // conservative candidates before updating it so chart order cannot hide a
        // closer triangle in another part of the same texel.
        for (id, triangle) in atlas.triangles.iter().enumerate() {
            control.check()?;
            let id = u32::try_from(id).map_err(|_| overflow())?;
            let projected = PixelTriangle::atlas(triangle, side)?;
            let [[lo_x, hi_x], [lo_y, hi_y]] = projected.bounds([side; 2], false);
            ledger.charge_bake_work(product(hi_x - lo_x, hi_y - lo_y)?)?;
            for y in lo_y..hi_y {
                control.check()?;
                for x in lo_x..hi_x {
                    let pixel = y * side + x;
                    if owners[pixel] != u32::MAX || !projected.intersects_cell(x, y) {
                        continue;
                    }
                    let (distance, _) = projected.closest_edge(pixel_center(x, y));
                    let entry = &mut candidates[pixel];
                    if (distance, id) < (entry.distance, entry.triangle) {
                        *entry = Candidate {
                            distance,
                            triangle: id,
                        };
                    }
                }
            }
        }
        for (pixel, candidate) in candidates.into_iter().enumerate() {
            if pixel.is_multiple_of(128) {
                control.check()?;
            }
            if candidate.triangle == u32::MAX {
                continue;
            }
            ledger.charge_bake_work(1)?;
            let id = candidate.triangle as usize;
            let triangle = &atlas.triangles[id];
            if atlas.active_faces.is_none_or(|faces| faces[triangle.face]) {
                let projected = PixelTriangle::atlas(triangle, side)?;
                let (_, weights) = projected.closest_edge(pixel_center(pixel % side, pixel / side));
                self.write(
                    pixel,
                    shade(
                        texel(id, triangle, weights, [pixel % side, pixel / side]),
                        ledger,
                    )?,
                );
            }
            owners[pixel] = candidate.triangle;
        }
        ledger.release_memory(product(count, size_of::<Candidate>())?);
        dilation::dilate(
            self,
            &owners,
            atlas.islands,
            side,
            atlas.dilation_px as usize,
            ledger,
            control,
        )?;
        drop(owners);
        ledger.release_memory(product(count, size_of::<u32>())?);
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    distance: f64,
    triangle: u32,
}

impl Candidate {
    const EMPTY: Self = Self {
        distance: f64::INFINITY,
        triangle: u32::MAX,
    };
}

pub(crate) struct PixelTriangle {
    uv: [[f64; 2]; 3],
    area: f64,
}

impl PixelTriangle {
    fn atlas(triangle: &SurfaceTriangle, side: usize) -> Result<Self, ModelError> {
        Self::from_uv(triangle.uv0.map(|uv| uv.map(f64::from)), [side; 2])
            .ok_or_else(|| invalid("surface atlas has a degenerate UV triangle"))
    }

    pub(crate) fn from_uv(uv: [[f64; 2]; 3], size: [usize; 2]) -> Option<Self> {
        let uv = uv.map(|p| std::array::from_fn(|axis| p[axis] * size[axis] as f64));
        let area = orient_robust(uv[0], uv[1], uv[2]);
        (area != 0.0 && area.is_finite()).then_some(Self { uv, area })
    }

    pub(crate) fn bounds(&self, size: [usize; 2], centers: bool) -> [[usize; 2]; 2] {
        std::array::from_fn(|axis| {
            let [a, b, c] = self.uv.map(|p| p[axis]);
            let min = a.min(b).min(c);
            let max = a.max(b).max(c);
            let [lo, hi] = if centers {
                [(min - 0.5).ceil(), (max - 0.5).floor() + 1.0]
            } else {
                [min.floor(), max.floor() + 1.0]
            };
            [lo, hi].map(|i| (i as usize).min(size[axis]))
        })
    }

    fn center_weights(&self, p: [f64; 2]) -> Option<[f64; 3]> {
        let [a, b, c] = self.uv;
        let edges = [
            orient_robust(b, c, p),
            orient_robust(c, a, p),
            orient_robust(a, b, p),
        ];
        if edges.iter().any(|&edge| edge * self.area.signum() < 0.0) {
            return None;
        }
        let weights = edges.map(|edge| (edge / self.area).clamp(0.0, 1.0));
        let sum: f64 = weights.iter().sum();
        Some(weights.map(|w| w / sum))
    }

    pub(crate) fn intersects_cell(&self, x: usize, y: usize) -> bool {
        // The scan bounds already test the two axis-aligned separating axes.
        // On each triangle edge test the cell's furthest corner towards the interior.
        let sign = self.area.signum();
        (0..3).all(|i| {
            let a = self.uv[i];
            let b = self.uv[(i + 1) % 3];
            let support = [
                (x + usize::from((a[1] - b[1]) * sign > 0.0)) as f64,
                (y + usize::from((b[0] - a[0]) * sign > 0.0)) as f64,
            ];
            orient_robust(a, b, support) * sign >= 0.0
        })
    }

    fn closest_edge(&self, p: [f64; 2]) -> (f64, [f64; 3]) {
        let mut best = (f64::INFINITY, [0.0; 3]);
        for i in 0..3 {
            let j = (i + 1) % 3;
            let [ax, ay] = self.uv[i];
            let [bx, by] = self.uv[j];
            let (dx, dy) = (bx - ax, by - ay);
            let (px, py) = (p[0] - ax, p[1] - ay);
            let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (x, y) = (t.mul_add(dx, -px), t.mul_add(dy, -py));
            let distance = x * x + y * y;
            if distance < best.0 {
                let mut weights = [0.0; 3];
                weights[i] = 1.0 - t;
                weights[j] = t;
                best = (distance, weights);
            }
        }
        best
    }
}

fn pixel_center(x: usize, y: usize) -> [f64; 2] {
    [x as f64 + 0.5, y as f64 + 0.5]
}

fn texel(triangle: usize, data: &SurfaceTriangle, weights: [f64; 3], pixel: [usize; 2]) -> Texel {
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
        pixel,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelBudget;

    #[test]
    fn one_pixel_voronoi_midline_is_unclaimed() {
        const SIDE: u32 = 256;
        let triangle = |face, x| SurfaceTriangle {
            face,
            positions: [[0.0; 3]; 3],
            normal: [0.0, 0.0, 1.0],
            uv0: [[x, 7.25], [x + 0.25, 7.25], [x, 7.75]].map(|p| p.map(|u| u / SIDE as f32)),
            material: MaterialSlotId(0),
        };
        for active in [[true, true], [true, false]] {
            let mut ledger = ModelLedger::new(&ModelBudget::default());
            let control = CsgControl::default();
            let mut maps = RasterMaps::new(SIDE, true, &mut ledger, control).unwrap();
            maps.render(
                Atlas {
                    triangles: &[triangle(0, 14.25), triangle(1, 16.25)],
                    islands: &[0, 1],
                    resolution: SIDE,
                    dilation_px: 1,
                    active_faces: Some(&active),
                },
                &mut ledger,
                control,
                |texel, _| {
                    let left = texel.triangle == 0;
                    Ok(SurfaceColor {
                        base: if left {
                            [1.0, 0.0, 0.0, 1.0]
                        } else {
                            [0.0, 0.0, 1.0, 1.0]
                        },
                        orm: if left {
                            [0.0, 0.0, 0.0]
                        } else {
                            [1.0, 1.0, 1.0]
                        },
                    })
                },
            )
            .unwrap();
            let row = 7 * SIDE as usize;
            assert_eq!(
                &maps.base.data[row + 12..row + 19],
                &[
                    [0; 4],
                    [255, 0, 0, 255],
                    [255, 0, 0, 255],
                    [0; 4],
                    if active[1] { [0, 0, 255, 255] } else { [0; 4] },
                    if active[1] { [0, 0, 255, 255] } else { [0; 4] },
                    [0; 4],
                ]
            );
            assert_eq!(maps.orm.unwrap().data[row + 15], [255, 255, 0, 255]);
        }
    }

    #[test]
    fn a_shared_cell_without_center_coverage_uses_the_closest_island() {
        let side = 64.0;
        let triangle = |x: f32| SurfaceTriangle {
            face: 0,
            positions: [[0.0; 3]; 3],
            normal: [0.0, 0.0, 1.0],
            uv0: [[x, 7.125], [x + 0.125, 7.125], [x, 7.875]].map(|p| p.map(|u| u / side)),
            material: MaterialSlotId(0),
        };
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let control = CsgControl::default();
        let mut maps = RasterMaps::new(64, false, &mut ledger, control).unwrap();
        maps.render(
            Atlas {
                triangles: &[triangle(5.0), triangle(5.625)],
                islands: &[0, 1],
                resolution: 64,
                dilation_px: 0,
                active_faces: None,
            },
            &mut ledger,
            control,
            |texel, _| {
                assert!(texel.weights.iter().all(|w| (0.0..=1.0).contains(w)));
                assert_eq!(texel.weights.into_iter().sum::<f64>(), 1.0);
                assert_eq!(texel.triangle, 1);
                Ok(SurfaceColor {
                    base: [1.0; 4],
                    orm: [1.0; 3],
                })
            },
        )
        .unwrap();
        assert_eq!(maps.base.data[7 * 64 + 5], [255; 4]);
    }
}
