use std::collections::{BTreeMap, btree_map::Entry};

use super::{Frame, Hull, TOLERANCE, invalid, sort_factor};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, add, cross, dot, mul_scalar, normalize, position_key, sub};
use crate::mesh::{PolyMesh, VolumeSum};
use crate::physics::inertia::solid_error;
use crate::socket::Aabb64;

type Triangle = [Vec3D; 3];
type PointKey = [u64; 3];

mod hull;

/// Splits a closed solid into conservative convex pieces along axis-aligned planes.
/// `max_concavity` bounds the fraction of each hull outside its solid piece.
/// `resolution` sets the number of intervals per axis in the plane search. The
/// hull count cap may be reached before every piece satisfies the concavity bound.
pub fn convex_decomposition(
    mesh: &PolyMesh,
    max_hulls: u32,
    max_concavity: f64,
    resolution: u32,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<PolyMesh>, ModelError> {
    control.check()?;
    if !(1..=32).contains(&max_hulls)
        || !(4..=32).contains(&resolution)
        || !max_concavity.is_finite()
        || max_concavity <= 0.0
    {
        return Err(invalid(
            "convex decomposition requires max_hulls in 1..=32, resolution in 4..=32 and finite positive max_concavity",
        ));
    }
    let mut surface = Vec::new();
    mesh.checked_shells(ledger, control, 0, |shell, ledger| {
        let count = shell.triangles().len();
        ledger.charge_work(count)?;
        ledger.charge_buffer(count, size_of::<Triangle>())?;
        surface
            .try_reserve_exact(count)
            .map_err(|_| crate::budget::overflow())?;
        for triangle in shell.triangles() {
            control.check()?;
            surface.push(triangle.map(|id| mesh.positions[id.0 as usize]));
        }
        Ok(())
    })
    .map_err(solid_error)?;
    let span = Frame::new(&mesh.positions, ledger, control)?.span;
    let max_hulls = max_hulls as usize;
    ledger.charge_buffer(max_hulls, size_of::<Region>() + size_of::<PolyMesh>())?;
    let mut regions = Vec::with_capacity(max_hulls);
    ledger.charge_buffer(mesh.positions.len(), size_of::<Vec3D>())?;
    ledger.charge_work(mesh.positions.len())?;
    regions.push(Region::new(
        surface,
        mesh.positions.clone(),
        span,
        ledger,
        control,
    )?);
    while regions.len() < max_hulls {
        control.check()?;
        ledger.charge_work(regions.len())?;
        let mut largest = None;
        for (index, region) in regions.iter().enumerate() {
            control.check()?;
            if region.concavity() > max_concavity
                && largest.is_none_or(|i: usize| region.excess() > regions[i].excess())
            {
                largest = Some(index);
            }
        }
        let Some(index) = largest else { break };
        let [low, high] = best_split(&regions[index], resolution, span, ledger, control)?;
        ledger.release_memory(regions[index].bytes());
        regions[index] = low;
        regions.push(high);
    }
    let mut meshes = Vec::with_capacity(regions.len());
    for region in regions {
        control.check()?;
        let bytes = region.bytes();
        let hull = hull::for_delivery(region, ledger, control)?;
        ledger.release_memory(bytes);
        ledger.charge_buffer(hull.vertices.capacity(), size_of::<Vec3D>())?;
        meshes.push(hull.into_mesh(ledger, control)?);
    }
    Ok(meshes)
}

struct Region {
    surface: Vec<Triangle>,
    source: Vec<Vec3D>,
    volume: f64,
    hull: Hull,
    hull_volume: f64,
}

impl Region {
    fn new(
        surface: Vec<Triangle>,
        source: Vec<Vec3D>,
        span: f64,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        ledger.charge_work(surface.len())?;
        let volume = signed_volume(&surface, span, control)?;
        let hull = hull::build(points(&surface, &source), ledger, control)?;
        ledger.charge_memory(hull::bytes(&hull))?;
        ledger.charge_work(hull.faces.len())?;
        let origin = hull.vertices[0];
        let hull_volume = tetrahedra(
            hull.faces.iter().map(|face| face.map(|i| hull.vertices[i])),
            origin,
            span,
            control,
        )?;
        if hull_volume < volume - volume * 1e-9 || !hull_volume.is_finite() || hull_volume <= 0.0 {
            return Err(invalid(
                "decomposition clipped surface has an inconsistent convex hull volume",
            ));
        }
        Ok(Self {
            surface,
            source,
            volume,
            hull,
            hull_volume,
        })
    }

    fn concavity(&self) -> f64 {
        self.excess() / self.hull_volume
    }

    fn excess(&self) -> f64 {
        (self.hull_volume - self.volume).max(0.0)
    }

    fn bytes(&self) -> usize {
        self.surface.capacity() * size_of::<Triangle>()
            + self.source.capacity() * size_of::<Vec3D>()
            + hull::bytes(&self.hull)
    }
}

fn points<'a>(
    surface: &'a [Triangle],
    source: &'a [Vec3D],
) -> impl ExactSizeIterator<Item = Vec3D> + Clone + 'a {
    let surface = surface.as_flattened();
    (0..surface.len() + source.len()).map(|i| {
        if i < surface.len() {
            surface[i]
        } else {
            source[i - surface.len()]
        }
    })
}

fn signed_volume(
    surface: &[Triangle],
    span: f64,
    control: CsgControl<'_>,
) -> Result<f64, ModelError> {
    let first = surface
        .first()
        .ok_or_else(|| invalid("decomposition split has no surface"))?;
    let volume = tetrahedra(surface.iter().copied(), first[0], span, control)?;
    if !volume.is_finite() || volume <= 0.0 {
        return Err(invalid("decomposition split has no positive solid volume"));
    }
    Ok(volume)
}

fn tetrahedra(
    triangles: impl Iterator<Item = Triangle>,
    origin: Vec3D,
    span: f64,
    control: CsgControl<'_>,
) -> Result<f64, ModelError> {
    let mut volume = VolumeSum::default();
    for triangle in triangles {
        control.check()?;
        let [a, b, c] =
            triangle.map(|point| sub(point, origin).map(|coordinate| coordinate / span));
        volume.add(dot(a, cross(b, c)) / 6.0);
    }
    Ok(volume.total)
}

fn best_split(
    region: &Region,
    resolution: u32,
    span: f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<[Region; 2], ModelError> {
    let bounds = super::bounds(&region.hull.vertices, ledger, control)?;
    let mut best: Option<[Region; 2]> = None;
    for axis in 0..3 {
        control.check()?;
        for index in 1..resolution {
            control.check()?;
            let offset =
                (bounds.max[axis] - bounds.min[axis]) * (f64::from(index) / f64::from(resolution));
            let plane = Split {
                axis,
                coordinate: bounds.min[axis] + offset,
                snap: span * TOLERANCE,
            };
            let prior_bytes = ledger.usage().memory_bytes;
            match split(region, bounds, plane, span, ledger, control) {
                Ok(pair) => {
                    ledger.release_memory(ledger.usage().memory_bytes - prior_bytes);
                    if best.as_ref().is_none_or(|prior| preferred(&pair, prior)) {
                        if let Some(prior) = best.take() {
                            ledger.release_memory(prior.iter().map(Region::bytes).sum());
                        }
                        ledger.charge_memory(pair.iter().map(Region::bytes).sum())?;
                        best = Some(pair);
                    }
                }
                Err(error) => {
                    ledger.release_memory(ledger.usage().memory_bytes - prior_bytes);
                    if error.kind != ModelErrorKind::InvalidRecipe {
                        return Err(error);
                    }
                }
            }
        }
    }
    best.ok_or_else(|| {
        invalid("decomposition could not find a conservative split with two positive volumes")
    })
}

fn preferred([a, b]: &[Region; 2], [c, d]: &[Region; 2]) -> bool {
    let cost = a.excess() + b.excess();
    let prior = c.excess() + d.excess();
    let tolerance = TOLERANCE * (a.volume + b.volume);
    cost < prior - tolerance
        || ((cost - prior).abs() <= tolerance && a.volume.min(b.volume) > c.volume.min(d.volume))
}

fn split(
    region: &Region,
    bounds: Aabb64,
    plane: Split,
    span: f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<[Region; 2], ModelError> {
    // Each input triangle can deliver two triangles and a cap edge per side.
    // Reserve both sides and all edge/volume scratch before clipping.
    let count = region.surface.len();
    let output = product(count, 6)?;
    ledger.charge_work(product(output, 8 + sort_factor(output))?)?;
    ledger.charge_buffer(output, size_of::<Triangle>())?;
    ledger.charge_buffer(
        product(count, 2)?,
        size_of::<(PointKey, PointKey)>() + size_of::<CapEdge>() + 64,
    )?;
    if !(bounds.min[plane.axis] < plane.coordinate && plane.coordinate < bounds.max[plane.axis]) {
        return Err(invalid("decomposition split plane is outside the region"));
    }
    let mut halves = std::array::from_fn(|_| Half::new(output / 2));
    for &triangle in &region.surface {
        control.check()?;
        let triangle = triangle.map(|point| plane.snap_point(point));
        if triangle
            .iter()
            .all(|point| point[plane.axis] == plane.coordinate)
        {
            // The cap reconstructs coplanar boundary from the adjacent triangles.
            continue;
        }
        halves[0].append(triangle, plane, false, control)?;
        halves[1].append(triangle, plane, true, control)?;
    }
    let [low, high] = halves;
    // Keep the original points in their true half-space even when their
    // working copies were snapped onto the cut plane for volume integration.
    ledger.charge_work(region.source.len())?;
    ledger.charge_buffer(product(region.source.len(), 2)?, size_of::<Vec3D>())?;
    let mut low_source = Vec::with_capacity(region.source.len());
    let mut high_source = Vec::with_capacity(region.source.len());
    for &point in &region.source {
        control.check()?;
        if point[plane.axis] <= plane.coordinate {
            low_source.push(point);
        }
        if point[plane.axis] >= plane.coordinate {
            high_source.push(point);
        }
    }
    let low = Region::new(low.close(control)?, low_source, span, ledger, control)?;
    let high = Region::new(high.close(control)?, high_source, span, ledger, control)?;
    if (low.volume + high.volume - region.volume).abs() > region.volume * 1e-9 {
        return Err(invalid("decomposition clipping lost solid volume"));
    }
    Ok([low, high])
}

#[derive(Clone, Copy)]
struct Split {
    axis: usize,
    coordinate: f64,
    snap: f64,
}

impl Split {
    fn snap_point(self, mut point: Vec3D) -> Vec3D {
        if (point[self.axis] - self.coordinate).abs() <= self.snap {
            point[self.axis] = self.coordinate;
        }
        point
    }

    fn intersection(self, mut a: Vec3D, mut b: Vec3D) -> Vec3D {
        // Interpolate identical edges in the same direction on both sides and
        // on adjacent faces. Preserve vertices already on the cut plane exactly.
        if a[self.axis] == self.coordinate {
            return a;
        }
        if b[self.axis] == self.coordinate {
            return b;
        }
        if a[self.axis] > b[self.axis] {
            std::mem::swap(&mut a, &mut b);
        }
        let t = (self.coordinate - a[self.axis]) / (b[self.axis] - a[self.axis]);
        let mut point = add(a, mul_scalar(sub(b, a), t));
        point[self.axis] = self.coordinate;
        point
    }
}

struct Half {
    triangles: Vec<Triangle>,
    cut: BTreeMap<(PointKey, PointKey), CapEdge>,
}

struct CapEdge {
    points: [Vec3D; 2],
    count: isize,
}

impl Half {
    fn new(capacity: usize) -> Self {
        Self {
            triangles: Vec::with_capacity(capacity),
            cut: BTreeMap::new(),
        }
    }

    fn append(
        &mut self,
        triangle: Triangle,
        plane: Split,
        high: bool,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        let inside = |p: Vec3D| {
            if high {
                p[plane.axis] >= plane.coordinate
            } else {
                p[plane.axis] <= plane.coordinate
            }
        };
        let mut clipped = [[0.0; 3]; 4];
        let mut len = 0;
        let mut push = |p| {
            if len == 0 || clipped[len - 1] != p {
                clipped[len] = p;
                len += 1;
            }
        };
        let mut a = triangle[2];
        for b in triangle {
            control.check()?;
            if inside(a) != inside(b) {
                push(plane.intersection(a, b));
            }
            if inside(b) {
                push(b);
            }
            a = b;
        }
        if len > 1 && clipped[0] == clipped[len - 1] {
            len -= 1;
        }
        if len < 3 {
            return Ok(());
        }
        for i in 1..len - 1 {
            control.check()?;
            self.push_triangle([clipped[0], clipped[i], clipped[i + 1]]);
        }
        for i in 0..len {
            control.check()?;
            let a = clipped[i];
            let b = clipped[(i + 1) % len];
            if a[plane.axis] == plane.coordinate && b[plane.axis] == plane.coordinate {
                self.cap_edge(b, a);
            }
        }
        Ok(())
    }

    fn push_triangle(&mut self, [a, b, c]: Triangle) {
        if normalize(cross(sub(b, a), sub(c, a))).is_some() {
            self.triangles.push([a, b, c]);
        }
    }

    fn cap_edge(&mut self, a: Vec3D, b: Vec3D) {
        let x = position_key(a);
        let y = position_key(b);
        let (key, points, direction) = if x < y {
            ((x, y), [a, b], 1)
        } else {
            ((y, x), [b, a], -1)
        };
        match self.cut.entry(key) {
            Entry::Vacant(edge) => {
                edge.insert(CapEdge {
                    points,
                    count: direction,
                });
            }
            Entry::Occupied(mut edge) => {
                edge.get_mut().count += direction;
                if edge.get().count == 0 {
                    edge.remove();
                }
            }
        }
    }

    fn close(mut self, control: CsgControl<'_>) -> Result<Vec<Triangle>, ModelError> {
        if let Some((_, first)) = self.cut.first_key_value() {
            let anchor = first.points[0];
            // A signed fan closes each cut as an oriented chain. It preserves the
            // integral even for concave cuts and holes, and adds only boundary
            // vertices to the hull. Subsequent cuts of this chain stay conservative.
            for edge in std::mem::take(&mut self.cut).into_values() {
                control.check()?;
                let [mut a, mut b] = edge.points;
                if edge.count < 0 {
                    std::mem::swap(&mut a, &mut b);
                }
                if a == anchor || b == anchor {
                    continue;
                }
                for _ in 0..edge.count.unsigned_abs() {
                    control.check()?;
                    self.push_triangle([anchor, a, b]);
                }
            }
        }
        Ok(self.triangles)
    }
}
