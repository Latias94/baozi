use std::cmp::Ordering::{self, Equal, Greater, Less};
use std::ops::Range;

use crate::budget::{overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, add, cross, dot, is_finite, length, mul_scalar, normalize, sub};
use crate::mesh::{PolyMesh, VertId};
use crate::ops::quad_triangles;
use crate::profile::triangulate_loops_with_control;

use super::{Arena, Work, charge_mesh, invalid, polygon};

#[path = "grid_solver.rs"]
mod solver;

type Point = [f64; 2];

pub(super) struct Sphere {
    /// Center in the original corner's local coordinates.
    pub center: Vec3D,
    pub radius: f64,
}

pub(super) fn fill(
    boundary: Vec<VertId>,
    samples: Option<usize>,
    sphere: Option<Sphere>,
    origin: VertId,
    arena: &mut Arena,
    work: &mut Work<'_>,
) -> Result<Vec<Vec<VertId>>, ModelError> {
    work.step(1)?;
    let count = boundary.len();
    if count < 3
        || samples
            .is_some_and(|k| !(1..=64).contains(&k) || count / k < 3 || !count.is_multiple_of(k))
    {
        return Err(invalid("invalid bevel corner perimeter"));
    }
    let grid = samples
        .filter(|&k| k > 1)
        .map(|k| {
            // Both the grid and its triangulation fallback retain the entire perimeter.
            work.check_vertex_budget(count)?;
            Grid::new(count / k, k, work)
        })
        .transpose()?;
    let mut points = work.vec(grid.as_ref().map_or(count, |g| g.center.end))?;
    for &id in &boundary {
        work.step(1)?;
        points.push(arena.points[id.0 as usize]);
    }
    let base = arena.points[origin.0 as usize];
    let chart = Chart::new(&points, work)?
        .ok_or_else(|| invalid("bevel corner has no stable projection plane"))?;
    let mut projected = work.vec(count)?;
    let mut centroid = [0.0; 3];
    for &point in &points {
        work.step(1)?;
        let planar = chart.project(point);
        if !planar.into_iter().all(f64::is_finite) {
            return Err(invalid(
                "bevel corner perimeter has a non-finite projection",
            ));
        }
        projected.push(planar);
        centroid = add(centroid, mul_scalar(sub(point, base), 1.0 / count as f64));
    }
    if !simple_boundary(&projected, work)? {
        return Err(invalid(
            "bevel corner perimeter is not simple in its local projection",
        ));
    }

    if let Some(grid) = grid {
        let sphere_embeds = if let Some(sphere) = sphere {
            grid.project_sphere(&mut points, base, centroid, &sphere, work)?
                && grid.embeds(&points, chart, work)?
        } else {
            false
        };
        if sphere_embeds {
            return grid.emit(&boundary, &points, origin, arena, work);
        }
        points.truncate(count);
        if let Some(interior) = solver::harmonic(&grid, &points, base, centroid, work)? {
            work.step(interior.len())?;
            points.extend(interior);
            if grid.embeds(&points, chart, work)? {
                return grid.emit(&boundary, &points, origin, arena, work);
            }
        }
    } else if samples == Some(1) {
        if face_embeds(&points, chart, work)? {
            let mut faces = work.vec(1)?;
            faces.push(boundary);
            return Ok(faces);
        }
    } else {
        let center = add(base, centroid);
        if inside_kernel(&points, center, chart, work)? {
            let mut faces = work.vec(count)?;
            let center = arena.push(center, origin, work)?;
            for i in 0..count {
                let triangle = [boundary[i], boundary[(i + 1) % count], center];
                faces.push(face_from(triangle.into_iter(), work)?);
            }
            return Ok(faces);
        }
    }

    let triangles = triangulate(&projected, work)?;
    let mut faces = work.vec(triangles.len())?;
    for triangle in triangles {
        work.step(1)?;
        if !chart.accepts(triangle.map(|i| points[i])) {
            return Err(invalid(
                "bevel corner triangulation has a folded or degenerate triangle",
            ));
        }
        faces.push(face_from(triangle.map(|i| boundary[i]).into_iter(), work)?);
    }
    Ok(faces)
}

struct Grid {
    sides: usize,
    samples: usize,
    quads: Vec<[usize; 4]>,
    center: Range<usize>,
}

impl Grid {
    fn new(sides: usize, samples: usize, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let h = samples / 2;
        let even = samples.is_multiple_of(2);
        let (vertices, quads) = if even {
            (
                product(sides, h * (h + 1))?
                    .checked_add(1)
                    .ok_or_else(overflow)?,
                product(sides, h * h)?,
            )
        } else {
            (
                product(sides, (h + 1) * (h + 1))?,
                product(sides, h * (h + 1))?,
            )
        };
        let mut quads = work.vec(quads)?;
        let mut outer = 0;
        let mut width = samples;
        while width >= 2 {
            work.step(1)?;
            let inner = outer + sides * width;
            let inner_width = width - 2;
            for side in 0..sides {
                work.step(1)?;
                let a = outer + side * width;
                let b = inner + side * inner_width;
                let prev = if side == 0 { inner - 1 } else { a - 1 };
                // Consume two perimeter edges at each corner, then pair the
                // remaining edges of that side with the shorter inner side.
                quads.push([prev, a, a + 1, b]);
                for j in 1..=inner_width {
                    work.step(1)?;
                    let next = if b + j == inner + sides * inner_width {
                        inner
                    } else {
                        b + j
                    };
                    quads.push([a + j, a + j + 1, next, b + j - 1]);
                }
            }
            outer = inner;
            width = inner_width;
        }
        Ok(Self {
            sides,
            samples,
            quads,
            center: outer..vertices,
        })
    }

    fn edges(&self) -> impl Iterator<Item = [usize; 2]> + '_ {
        self.quads
            .iter()
            .flat_map(|&[a, b, c, d]| [[a, b], [b, c], [c, d], [d, a]])
            .chain(
                self.center
                    .clone()
                    .filter(|_| self.center.len() > 1)
                    .map(|i| {
                        [
                            i,
                            if i + 1 == self.center.end {
                                self.center.start
                            } else {
                                i + 1
                            },
                        ]
                    }),
            )
    }

    fn project_sphere(
        &self,
        points: &mut Vec<Vec3D>,
        base: Vec3D,
        centroid: Vec3D,
        sphere: &Sphere,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        if !is_finite(sphere.center) || !sphere.radius.is_finite() || sphere.radius <= 0.0 {
            return Ok(false);
        }
        let count = points.len();
        for &point in points.iter() {
            work.step(1)?;
            if !sphere.contains(sub(point, base)) {
                return Ok(false);
            }
        }
        let k = self.samples;
        for width in (1..k).rev().filter(|width| (k - width).is_multiple_of(2)) {
            work.step(1)?;
            for side in 0..self.sides {
                work.step(1)?;
                for j in 0..width {
                    work.step(1)?;
                    let sample = j * k;
                    let i = side * k + sample / width;
                    let t = (sample % width) as f64 / width as f64;
                    let a = sub(points[i], base);
                    let b = sub(points[(i + 1) % count], base);
                    let edge = add(a, mul_scalar(sub(b, a), t));
                    let local = add(
                        centroid,
                        mul_scalar(sub(edge, centroid), width as f64 / k as f64),
                    );
                    let Some(point) = sphere.project(local, base) else {
                        return Ok(false);
                    };
                    points.push(point);
                }
            }
        }
        if self.center.len() == 1 {
            work.step(1)?;
            let Some(pole) = sphere.project(centroid, base) else {
                return Ok(false);
            };
            points.push(pole);
        }
        Ok(true)
    }

    fn embeds(
        &self,
        points: &[Vec3D],
        chart: Chart,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        // The triangles form an oriented disk. With a simple projected boundary,
        // the winding number bounds coverage to one even at interior vertices.
        for quad in &self.quads {
            work.step(1)?;
            if !face_embeds(&quad.map(|i| points[i]), chart, work)? {
                return Ok(false);
            }
        }
        if self.center.len() > 1 {
            return face_embeds(&points[self.center.clone()], chart, work);
        }
        Ok(true)
    }

    fn emit(
        &self,
        boundary: &[VertId],
        points: &[Vec3D],
        origin: VertId,
        arena: &mut Arena,
        work: &mut Work<'_>,
    ) -> Result<Vec<Vec<VertId>>, ModelError> {
        let interior_count = self.center.end - boundary.len();
        let triangle_count = product(self.quads.len(), 2)?
            .checked_add(self.center.len().saturating_sub(2))
            .ok_or_else(overflow)?;
        charge_mesh(work.ledger, interior_count, 0, 0)?;
        work.ledger.charge_geometry(0, triangle_count)?;
        let mut interior = work.vec(interior_count)?;
        let mut faces = work.vec(self.quads.len() + usize::from(self.center.len() > 1))?;
        for &point in &points[boundary.len()..] {
            work.step(1)?;
            interior.push(arena.push(point, origin, work)?);
        }
        let id = |i| {
            if i < boundary.len() {
                boundary[i]
            } else {
                interior[i - boundary.len()]
            }
        };
        for quad in &self.quads {
            work.step(1)?;
            faces.push(face_from(quad.map(id).into_iter(), work)?);
        }
        if self.center.len() > 1 {
            faces.push(face_from(self.center.clone().map(id), work)?);
        }
        Ok(faces)
    }
}

impl Sphere {
    fn contains(&self, local: Vec3D) -> bool {
        (length(sub(local, self.center)) - self.radius).abs() <= 1e-6 * self.radius
    }

    fn project(&self, local: Vec3D, base: Vec3D) -> Option<Vec3D> {
        let radial = sub(local, self.center);
        let distance = length(radial);
        if !distance.is_finite() || distance <= 1e-6 * self.radius {
            return None;
        }
        let point = add(
            base,
            add(self.center, mul_scalar(normalize(radial)?, self.radius)),
        );
        (is_finite(point) && self.contains(sub(point, base))).then_some(point)
    }
}

fn face_from(
    vertices: impl ExactSizeIterator<Item = VertId>,
    work: &mut Work<'_>,
) -> Result<Vec<VertId>, ModelError> {
    let mut out = work.vec(vertices.len())?;
    for vertex in vertices {
        work.step(1)?;
        out.push(vertex);
    }
    Ok(out)
}

#[derive(Clone, Copy)]
struct Chart {
    origin: Vec3D,
    axes: [Vec3D; 2],
}

impl Chart {
    fn new(points: &[Vec3D], work: &mut Work<'_>) -> Result<Option<Self>, ModelError> {
        Ok(polygon_normal(points, work)?.and_then(|normal| {
            let mut axis = [0.0; 3];
            let (dominant, _, _) = polygon::projection(normal);
            axis[(dominant + 1) % 3] = 1.0;
            let u = normalize(cross(axis, normal))?;
            Some(Self {
                origin: points[0],
                axes: [u, cross(normal, u)],
            })
        }))
    }

    fn project(self, point: Vec3D) -> Point {
        self.axes.map(|axis| dot(axis, sub(point, self.origin)))
    }

    fn accepts(self, points: [Vec3D; 3]) -> bool {
        let area = length(triangle_area(points));
        let projected = points.map(|p| self.project(p));
        area.is_finite()
            && area > 0.0
            && projected.into_iter().flatten().all(f64::is_finite)
            && winding(projected) == Greater
    }
}

fn triangle_area([a, b, c]: [Vec3D; 3]) -> Vec3D {
    cross(sub(b, a), sub(c, a))
}

fn polygon_normal(points: &[Vec3D], work: &mut Work<'_>) -> Result<Option<Vec3D>, ModelError> {
    let first = points[0];
    let mut last = sub(points[1], first);
    let mut area = [0.0; 3];
    for &point in &points[2..] {
        work.step(1)?;
        let next = sub(point, first);
        area = add(area, cross(last, next));
        last = next;
    }
    Ok(normalize(area))
}

fn face_embeds(points: &[Vec3D], chart: Chart, work: &mut Work<'_>) -> Result<bool, ModelError> {
    if let Ok(triangle) = <[Vec3D; 3]>::try_from(points) {
        return Ok(chart.accepts(triangle));
    }
    let Some(normal) = polygon_normal(points, work)? else {
        return Ok(false);
    };
    // Rebuild uses planar_face before choosing the explicit quad diagonal.
    let mut planar = true;
    for &point in &points[1..] {
        work.step(1)?;
        let local = sub(point, points[0]);
        if dot(normal, local).abs() > length(local) * 1e-10 {
            planar = false;
            break;
        }
    }
    if !planar && let Ok(quad) = <[Vec3D; 4]>::try_from(points) {
        return Ok(quad_triangles(quad, normal).is_some_and(|triangles| {
            triangles
                .into_iter()
                .all(|triangle| chart.accepts(triangle.map(|i| quad[i as usize])))
        }));
    }

    // Match the rebuild's face-local projection for the delivered triangles.
    let (_, u, v) = polygon::projection(normal);
    let mut projected = work.vec(points.len())?;
    for &point in points {
        work.step(1)?;
        let local = sub(point, points[0]);
        projected.push([local[u], local[v]]);
    }
    let triangles = match triangulate(&projected, work) {
        Err(error) if error.kind == ModelErrorKind::InvalidRecipe => return Ok(false),
        result => result?,
    };
    for triangle in triangles {
        work.step(1)?;
        let world = triangle.map(|i| points[i]);
        if !chart.accepts(world) || (!planar && dot(triangle_area(world), normal) <= 0.0) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn triangulate(points: &[Point], work: &mut Work<'_>) -> Result<Vec<[usize; 3]>, ModelError> {
    let count = points.len();
    // The wrapper can scan the entire polygon per ear and uses linear edge scratch.
    work.step(product(count, count)?)?;
    work.ledger.charge_buffer(count, 384)?;
    let triangles = triangulate_loops_with_control(points, &[], work.control, |message| {
        invalid(format!("bevel corner triangulation: {message}"))
    })?;
    if triangles.len() != count - 2 {
        return Err(invalid(
            "bevel corner triangulation does not cover its boundary",
        ));
    }
    Ok(triangles)
}

fn winding(points: [Point; 3]) -> Ordering {
    PolyMesh::projected_orientation(points.map(|[x, y]| [x, y, 0.0]), 2)
}

fn inside_kernel(
    points: &[Vec3D],
    center: Vec3D,
    chart: Chart,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    for i in 0..points.len() {
        work.step(1)?;
        if !chart.accepts([points[i], points[(i + 1) % points.len()], center]) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn simple_boundary(points: &[Point], work: &mut Work<'_>) -> Result<bool, ModelError> {
    let n = points.len();
    for i in 0..n {
        work.step(1)?;
        let j = (i + 1) % n;
        let [a, b] = [points[i], points[j]];
        if a == b {
            return Ok(false);
        }
        for k in i + 1..n {
            work.step(1)?;
            let l = (k + 1) % n;
            let [c, d] = [points[k], points[l]];
            if (0..2).any(|axis| {
                a[axis].max(b[axis]) < c[axis].min(d[axis])
                    || c[axis].max(d[axis]) < a[axis].min(b[axis])
            }) {
                continue;
            }
            let [ac, ad] = [c, d].map(|p| winding([a, b, p]));
            let [ca, cb] = [a, b].map(|p| winding([c, d, p]));
            if opposite(ac, ad) && opposite(ca, cb)
                || ac == Equal && k != j && on_segment(c, a, b)
                || ad == Equal && l != i && on_segment(d, a, b)
                || ca == Equal && i != l && on_segment(a, c, d)
                || cb == Equal && j != k && on_segment(b, c, d)
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn opposite(a: Ordering, b: Ordering) -> bool {
    matches!((a, b), (Less, Greater) | (Greater, Less))
}

fn on_segment(p: Point, a: Point, b: Point) -> bool {
    (0..2).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]))
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use crate::budget::{ModelBudget, ModelLedger};
    use crate::csg::CsgControl;

    use super::*;

    fn patch(
        mut points: Vec<Vec3D>,
        base: Vec3D,
        samples: Option<usize>,
        sphere: Option<Sphere>,
        ledger: &mut ModelLedger,
    ) -> (Vec<Vec<VertId>>, Arena) {
        let origin = VertId(points.len() as u32);
        let boundary = (0..origin.0).map(VertId).collect();
        points.push(base);
        let mesh = PolyMesh::new(points, Vec::new(), Default::default()).unwrap();
        let mut work = Work {
            ledger,
            control: CsgControl::default(),
        };
        let mut arena = Arena::new(&mesh, &mut work).unwrap();
        let faces = fill(boundary, samples, sphere, origin, &mut arena, &mut work).unwrap();
        (faces, arena)
    }

    #[test]
    fn spherical_grid_keeps_its_samples_on_a_translated_octant() {
        let radius = 0.75;
        let center = [-radius; 3];
        let base = [65_536.0, -131_072.0, 32_768.0];
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        for k in [2, 3, 4, 64] {
            let mut boundary = Vec::new();
            for axis in 0..3 {
                for j in 0..k {
                    let angle = FRAC_PI_2 * (j as f64 / k as f64);
                    let (sine, cosine) = angle.sin_cos();
                    let mut unit = [0.0; 3];
                    unit[axis] = cosine;
                    unit[(axis + 1) % 3] = sine;
                    boundary.push(add(base, add(center, mul_scalar(unit, radius))));
                }
            }
            let before = ledger.usage();
            let (faces, arena) = patch(
                boundary,
                base,
                Some(k),
                Some(Sphere { center, radius }),
                &mut ledger,
            );
            let h = k / 2;
            let (vertices, face_count) = if k.is_multiple_of(2) {
                (3 * h * (h + 1) + 1, 3 * h * h)
            } else {
                (3 * (h + 1) * (h + 1), 3 * h * (h + 1) + 1)
            };
            assert_eq!(faces.len(), face_count, "k = {k}");
            assert_eq!(arena.points.len(), vertices + 1, "k = {k}");
            let usage = ledger.usage();
            assert_eq!(usage.vertices - before.vertices, vertices - 3 * k);
            let triangles: usize = faces.iter().map(|face| face.len() - 2).sum();
            assert_eq!(usage.triangles - before.triangles, triangles);
            for &point in &arena.points[3 * k + 1..] {
                let distance = length(sub(sub(point, base), center));
                assert!(
                    (distance - radius).abs() < 1e-9,
                    "k = {k}, radius = {distance}"
                );
            }
        }
    }

    #[test]
    fn the_u_shaped_perimeter_falls_back_without_an_orphan_center() {
        let points = [
            [0., 0.],
            [4., 0.],
            [4., 4.],
            [3., 4.],
            [3., 1.],
            [1., 1.],
            [1., 4.],
            [0., 4.],
        ];
        let points: Vec<_> = points.into_iter().map(|[x, y]| [x, y, 0.]).collect();
        for samples in [Some(2), None] {
            let mut ledger = ModelLedger::new(&ModelBudget {
                max_vertices: points.len(),
                ..ModelBudget::default()
            });
            let (faces, arena) = patch(points.clone(), [0.0; 3], samples, None, &mut ledger);
            assert_eq!(arena.points.len(), points.len() + 1);
            assert_eq!(faces.len(), points.len() - 2);
            assert_eq!(ledger.usage().vertices, 0);
            assert_eq!(ledger.usage().triangles, 0);
            for (i, j) in (0..8).zip((1..8).chain([0])) {
                assert!(faces.iter().any(|face| {
                    polygon::edges(face).any(|[&a, &b]| [a, b] == [VertId(i), VertId(j)])
                }));
            }
        }
    }
}
