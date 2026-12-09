//! Deterministic convex collision geometry with conservative containment checks.

use std::cmp::Ordering::{Equal, Greater, Less};
use std::collections::{BTreeMap, btree_map::Entry};

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, TagInterner};
use crate::math::{
    Vec3D, add, canonical_float, cross, dot, is_finite, length, mul_scalar, normalize, sub,
};
use crate::mesh::{Corner, Face, PolyMesh, VertId};
use crate::socket::Aabb64;

mod clip;
mod decomposition;
mod precision;
mod simplify;

pub use decomposition::convex_decomposition;

// Floating-point distances in the normalized frame are used to rank candidates.
const TOLERANCE: f64 = 128.0 * f64::EPSILON;

/// Builds a closed, outward-wound convex hull of the supplied finite positions.
/// A vertex cap can select a conservative outer approximation. The returned face
/// planes are checked against every source vertex, including vertices removed by simplification.
/// An outer approximation preserves containment and nondegenerate triangles after single-precision rounding.
pub fn convex_hull(
    points: &[Vec3D],
    max_vertices: Option<u32>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    control.check()?;
    if max_vertices.is_some_and(|limit| limit < 4) {
        return Err(invalid("convex_hull max_vertices must be at least 4"));
    }
    let mut hull = Hull::build(points.iter().copied(), ledger, control)?;
    let limit = max_vertices.map_or(usize::MAX, |limit| limit as usize);
    if hull.vertices.len() > limit {
        if limit >= 8 {
            if let Some(mesh) = clip::outer_mesh(&hull, points, limit, ledger, control)? {
                return Ok(mesh);
            }
            return simplify::bounds_hull(points, ledger, control)?.into_mesh(ledger, control);
        }
        hull = simplify::outer_hull(&hull, points, limit, ledger, control)?;
    } else {
        hull.verify(points.iter().copied(), ledger, control)?;
    }
    if !precision::stable_in_f32(&hull, ledger, control)? {
        hull = match precision::outer_f32_hull(&hull, points, ledger, control)? {
            Some(repaired) => repaired,
            None if limit >= 8 => simplify::bounds_hull(points, ledger, control)?,
            None => return Err(precision::unrepresentable()),
        };
    }
    hull.into_mesh(ledger, control)
}

struct Hull {
    vertices: Vec<Vec3D>,
    faces: Vec<[usize; 3]>,
}

impl Hull {
    fn build(
        points: impl ExactSizeIterator<Item = Vec3D>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        Self::build_with_planes(points, true, ledger, control)
    }

    fn build_exact_orientation(
        points: impl ExactSizeIterator<Item = Vec3D>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        Self::build_with_planes(points, false, ledger, control)
    }

    fn build_with_planes(
        points: impl ExactSizeIterator<Item = Vec3D>,
        strict_planes: bool,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        let count = points.len();
        ledger.charge_geometry(count, 0)?;
        ledger.charge_buffer(count, size_of::<Vec3D>() + size_of::<[u64; 3]>() + 32)?;
        ledger.charge_work(product(count, sort_factor(count))?)?;
        let mut sorted = BTreeMap::new();
        for point in points {
            control.check()?;
            if !is_finite(point) {
                return Err(invalid("convex hull source contains a non-finite vertex"));
            }
            let point = point.map(canonical_float);
            sorted.insert(point.map(ordered_bits), point);
        }
        let count = sorted.len();
        if count < 4 {
            return Err(degenerate());
        }
        ledger.charge_buffer(count, 2 * size_of::<Vec3D>() + 3 * size_of::<usize>())?;
        let mut vertices = Vec::with_capacity(count);
        for vertex in sorted.into_values() {
            control.check()?;
            vertices.push(vertex);
        }
        let frame = Frame::new(&vertices, ledger, control)?;
        ledger.charge_work(count)?;
        let mut points = Vec::with_capacity(count);
        for &vertex in &vertices {
            control.check()?;
            points.push(frame.local(vertex));
        }
        let seed = simplex(&points, ledger, control)?;
        let mut faces = Vec::new();
        reserve_facets(&mut faces, 4, ledger)?;
        for ids in tetrahedron_faces(&vertices, seed).ok_or_else(degenerate)? {
            faces.push(Facet::new(ids, &points, strict_planes)?);
        }
        let mut next = vec![NONE; count];
        let mut orphans = Vec::with_capacity(count);
        ledger.charge_work(count)?;
        for i in 0..count {
            control.check()?;
            if !seed.contains(&i) {
                assign(
                    i, &points, &vertices, &mut faces, &mut next, ledger, control,
                )?;
            }
        }
        while let Some(eye) = farthest_outside(&faces, &points, &next, ledger, control)? {
            control.check()?;
            let mut horizon = BTreeMap::new();
            let mut index = 0;
            while index < faces.len() {
                control.check()?;
                ledger.charge_work(1)?;
                let face = &faces[index];
                if face.is_outside(eye, &vertices) {
                    horizon_edges(face.ids, &mut horizon, ledger, control)?;
                    let mut i = face.outside;
                    while i != NONE {
                        control.check()?;
                        ledger.charge_work(1)?;
                        if i != eye {
                            orphans.push(i);
                        }
                        i = next[i];
                    }
                    faces.swap_remove(index);
                } else {
                    index += 1;
                }
            }
            if horizon.len() < 3 {
                return Err(invalid("convex hull could not resolve a closed horizon"));
            }
            reserve_facets(&mut faces, horizon.len(), ledger)?;
            for (a, b) in horizon.into_values() {
                control.check()?;
                let ids = [a, b, eye];
                let facet = Facet::new(ids, &points, strict_planes)?;
                ledger.charge_work(seed.len())?;
                let triangle = ids.map(|i| vertices[i]);
                let mut has_strict_inside = false;
                for &i in &seed {
                    match PolyMesh::sweep_orientation(triangle, vertices[i]) {
                        Greater => {
                            return Err(invalid("convex hull could not orient a horizon facet"));
                        }
                        Less => has_strict_inside = true,
                        Equal => {}
                    }
                }
                if !has_strict_inside {
                    return Err(degenerate());
                }
                faces.push(facet);
            }
            for i in orphans.drain(..) {
                control.check()?;
                assign(
                    i, &points, &vertices, &mut faces, &mut next, ledger, control,
                )?;
            }
        }
        Self::compact(&vertices, &faces, ledger, control)
    }

    fn compact(
        vertices: &[Vec3D],
        facets: &[Facet],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let count = vertices.len().min(product(facets.len(), 3)?);
        ledger.charge_work(
            vertices
                .len()
                .checked_add(facets.len())
                .ok_or_else(overflow)?,
        )?;
        ledger.charge_buffer(count, size_of::<Vec3D>())?;
        ledger.charge_buffer(facets.len(), size_of::<[usize; 3]>())?;
        let mut indices = vec![NONE; vertices.len()];
        let mut packed = Vec::with_capacity(count);
        let mut faces = Vec::with_capacity(facets.len());
        for facet in facets {
            control.check()?;
            faces.push(facet.ids.map(|old| {
                if indices[old] == NONE {
                    indices[old] = packed.len();
                    packed.push(vertices[old]);
                }
                indices[old]
            }));
        }
        Ok(Self {
            vertices: packed,
            faces,
        })
    }

    fn has_nondegenerate_planes(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        let Ok(frame) = Frame::new(&self.vertices, ledger, control) else {
            return Ok(false);
        };
        ledger.charge_work(self.faces.len())?;
        for &face in &self.faces {
            control.check()?;
            if Plane::new(face.map(|i| frame.local(self.vertices[i]))).is_err() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn verify(
        &self,
        source: impl ExactSizeIterator<Item = Vec3D> + Clone,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        if !encloses(&self.vertices, &self.faces, source, ledger, control)? {
            return Err(invalid(
                "convex hull does not conservatively enclose all source vertices",
            ));
        }
        Ok(())
    }

    fn into_mesh(
        self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<PolyMesh, ModelError> {
        ledger.charge_geometry(self.vertices.len(), self.faces.len())?;
        ledger.charge_buffer(self.faces.len(), 576)?;
        ledger.charge_work(product(self.faces.len(), sort_factor(self.faces.len()))?)?;
        let mut faces = Vec::with_capacity(self.faces.len());
        for ids in self.faces {
            control.check()?;
            let mut corners = Vec::with_capacity(3);
            for id in ids {
                corners.push(Corner {
                    vertex: VertId(u32::try_from(id).map_err(|_| overflow())?),
                    uv0: [0.0; 2],
                });
            }
            faces.push(Face {
                corners,
                meta: FaceMeta::default(),
            });
        }
        let mesh =
            PolyMesh::new_with_control(self.vertices, faces, TagInterner::default(), control)
                .map_err(crate::physics::inertia::solid_error)?;
        mesh.validate_surface_mesh_with_control(ledger, control)
            .map_err(crate::physics::inertia::solid_error)?;
        Ok(mesh)
    }
}

fn encloses(
    vertices: &[Vec3D],
    faces: &[[usize; 3]],
    source: impl ExactSizeIterator<Item = Vec3D> + Clone,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    encloses_with(vertices, faces, source, ledger, control, |point| point)
}

fn encloses_with(
    vertices: &[Vec3D],
    faces: &[[usize; 3]],
    source: impl ExactSizeIterator<Item = Vec3D> + Clone,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    map_vertex: impl Fn(Vec3D) -> Vec3D,
) -> Result<bool, ModelError> {
    ledger.charge_work(product(faces.len(), source.len())?)?;
    for &face in faces {
        control.check()?;
        let triangle = face.map(|i| map_vertex(vertices[i]));
        for point in source.clone() {
            control.check()?;
            // The predicate filters on original coordinates and falls back to exact dyadics.
            if PolyMesh::sweep_orientation(triangle, point).is_gt() {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn tetrahedron_faces(vertices: &[Vec3D], [a, b, c, d]: [usize; 4]) -> Option<[[usize; 3]; 4]> {
    let mut faces = [[a, b, c], [a, b, d], [a, c, d], [b, c, d]];
    for (face, opposite) in faces.iter_mut().zip([d, c, b, a]) {
        match PolyMesh::sweep_orientation(face.map(|i| vertices[i]), vertices[opposite]) {
            Greater => face.swap(0, 1),
            Equal => return None,
            Less => (),
        }
    }
    Some(faces)
}

#[derive(Clone, Copy)]
struct Frame {
    origin: Vec3D,
    span: f64,
}

impl Frame {
    fn new(
        points: &[Vec3D],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let bounds = bounds(points, ledger, control)?;
        let span = sub(bounds.max, bounds.min).into_iter().fold(0.0, f64::max);
        if !span.is_finite() || span == 0.0 {
            return Err(degenerate());
        }
        let origin = add(mul_scalar(bounds.min, 0.5), mul_scalar(bounds.max, 0.5));
        Ok(Self { origin, span })
    }

    fn local(self, point: Vec3D) -> Vec3D {
        sub(point, self.origin).map(|value| value / self.span)
    }

    fn source(self, point: Vec3D) -> Vec3D {
        add(mul_scalar(point, self.span), self.origin)
    }
}

fn bounds(
    points: &[Vec3D],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Aabb64, ModelError> {
    let mut bounds = Aabb64::from_point(*points.first().ok_or_else(degenerate)?);
    ledger.charge_work(points.len())?;
    for &point in points {
        control.check()?;
        bounds.expand(point);
    }
    Ok(bounds)
}

#[derive(Clone, Copy)]
struct Plane {
    normal: Vec3D,
    origin: Vec3D,
}

impl Plane {
    fn new([a, b, c]: [Vec3D; 3]) -> Result<Self, ModelError> {
        let normal = normalize(cross(sub(b, a), sub(c, a))).ok_or_else(degenerate)?;
        Ok(Self { normal, origin: a })
    }

    fn heuristic([a, b, c]: [Vec3D; 3]) -> Self {
        let normal = normalize(cross(sub(b, a), sub(c, a))).unwrap_or([0.0; 3]);
        Self { normal, origin: a }
    }

    fn distance(&self, point: Vec3D) -> f64 {
        dot(self.normal, sub(point, self.origin))
    }
}

const NONE: usize = usize::MAX;

struct Facet {
    ids: [usize; 3],
    plane: Plane,
    outside: usize,
}

impl Facet {
    fn new(ids: [usize; 3], points: &[Vec3D], strict_planes: bool) -> Result<Self, ModelError> {
        let triangle = ids.map(|i| points[i]);
        let plane = if strict_planes {
            Plane::new(triangle)?
        } else {
            Plane::heuristic(triangle)
        };
        Ok(Self {
            ids,
            plane,
            outside: NONE,
        })
    }

    fn is_outside(&self, point: usize, vertices: &[Vec3D]) -> bool {
        PolyMesh::sweep_orientation(self.ids.map(|i| vertices[i]), vertices[point]).is_gt()
    }
}

fn simplex(
    points: &[Vec3D],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<[usize; 4], ModelError> {
    let a = points[0];
    let b = farthest(points, |p| length(sub(p, a)), ledger, control)?;
    let line = normalize(sub(points[b], a)).ok_or_else(degenerate)?;
    let c = farthest(points, |p| length(cross(line, sub(p, a))), ledger, control)?;
    let plane = Plane::new([a, points[b], points[c]])?;
    let d = farthest(points, |p| plane.distance(p).abs(), ledger, control)?;
    Ok([0, b, c, d])
}

fn farthest(
    points: &[Vec3D],
    measure: impl Fn(Vec3D) -> f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<usize, ModelError> {
    ledger.charge_work(points.len())?;
    let mut best = TOLERANCE;
    let mut index = None;
    for (i, &point) in points.iter().enumerate() {
        control.check()?;
        let score = measure(point);
        if score > best {
            best = score;
            index = Some(i);
        }
    }
    index.ok_or_else(degenerate)
}

fn assign(
    point: usize,
    points: &[Vec3D],
    vertices: &[Vec3D],
    faces: &mut [Facet],
    next: &mut [usize],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    ledger.charge_work(faces.len())?;
    let mut best = f64::NEG_INFINITY;
    let mut owner = None;
    for face in faces {
        control.check()?;
        let distance = face.plane.distance(points[point]);
        if distance > best && face.is_outside(point, vertices) {
            best = distance;
            owner = Some(face);
        }
    }
    if let Some(face) = owner {
        next[point] = face.outside;
        face.outside = point;
    }
    Ok(())
}

fn farthest_outside(
    faces: &[Facet],
    points: &[Vec3D],
    next: &[usize],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<usize>, ModelError> {
    for face in faces {
        control.check()?;
        ledger.charge_work(1)?;
        let mut index = face.outside;
        if index == NONE {
            continue;
        }
        let mut best = (face.plane.distance(points[index]), index);
        while index != NONE {
            control.check()?;
            ledger.charge_work(1)?;
            let distance = face.plane.distance(points[index]);
            if distance > best.0 || (distance == best.0 && index < best.1) {
                best = (distance, index);
            }
            index = next[index];
        }
        return Ok(Some(best.1));
    }
    Ok(None)
}

fn horizon_edges(
    [a, b, c]: [usize; 3],
    horizon: &mut BTreeMap<(usize, usize), (usize, usize)>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    ledger.charge_buffer(3, 4 * size_of::<usize>() + 32)?;
    ledger.charge_work(3 * sort_factor(horizon.len().saturating_add(3)))?;
    for (a, b) in [(a, b), (b, c), (c, a)] {
        control.check()?;
        match horizon.entry((a.min(b), a.max(b))) {
            Entry::Vacant(edge) => {
                edge.insert((a, b));
            }
            Entry::Occupied(edge) if *edge.get() == (b, a) => {
                edge.remove();
            }
            Entry::Occupied(_) => return Err(invalid("inconsistent convex hull horizon winding")),
        }
    }
    Ok(())
}

fn reserve_facets(
    faces: &mut Vec<Facet>,
    additional: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    ledger.charge_geometry(0, additional)?;
    let needed = faces.len().checked_add(additional).ok_or_else(overflow)?;
    if needed > faces.capacity() {
        let capacity = needed.max(faces.capacity().saturating_mul(2));
        ledger.charge_buffer(capacity - faces.capacity(), size_of::<Facet>())?;
        ledger.charge_work(faces.len())?;
        faces
            .try_reserve_exact(capacity - faces.len())
            .map_err(|_| overflow())?;
    }
    Ok(())
}

fn sort_factor(count: usize) -> usize {
    count.checked_ilog2().unwrap_or(0) as usize + 1
}

fn ordered_bits(value: f64) -> u64 {
    let bits = value.to_bits();
    if value.is_sign_negative() {
        !bits
    } else {
        bits ^ (1 << 63)
    }
}

fn degenerate() -> ModelError {
    invalid("convex hull source must span a finite, nondegenerate three-dimensional volume")
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::ModelBudget;

    #[test]
    fn capped_hull_never_drops_a_strictly_outside_near_plane_vertex() {
        let points = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.25, 0.25, -2.0_f64.powi(-48)],
        ];
        let build = |cap| {
            convex_hull(
                &points,
                cap,
                &mut ModelLedger::new(&ModelBudget::default()),
                CsgControl::default(),
            )
        };
        match build(Some(4)) {
            Ok(hull) => {
                assert_eq!(hull.positions.len(), 4);
                for face in &hull.faces {
                    let triangle =
                        std::array::from_fn(|i| hull.positions[face.corners[i].vertex.0 as usize]);
                    for point in points {
                        assert!(
                            !PolyMesh::sweep_orientation(triangle, point).is_gt(),
                            "{point:?} lies outside {triangle:?}"
                        );
                    }
                }
            }
            Err(error) => assert_eq!(error.kind, ModelErrorKind::InvalidRecipe),
        }
        let uncapped = build(None).unwrap();
        assert!(uncapped.positions.contains(&points[4]));

        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let control = CsgControl::default();
        let original = Hull::build(points[..4].iter().copied(), &mut ledger, control).unwrap();
        let error = original
            .verify(points.into_iter(), &mut ledger, control)
            .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    }
}
