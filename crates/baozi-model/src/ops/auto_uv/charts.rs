use crate::budget::overflow;
use crate::math::{Vec3D, cross, dot, length, normalize, sub};
use crate::mesh::PolyMesh;
use crate::{ModelError, ModelErrorKind};

use super::surface::{Surface, Triangle};
use super::validation::{Bounds, overlaps, turn};
use super::{UNASSIGNED, Work};

pub(super) type Projection = [[f64; 2]; 3];

pub(super) struct Charts {
    pub(super) islands: Vec<usize>,
    pub(super) projected: Vec<Projection>,
    pub(super) bounds: Vec<Bounds>,
}

impl Charts {
    pub(super) fn grow(
        mesh: &PolyMesh,
        surface: &Surface,
        angle_deg: f64,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let count = surface.triangles.len();
        let mut charts = Self {
            islands: work.filled(count, UNASSIGNED)?,
            projected: work.filled(count, [[0.0; 2]; 3])?,
            bounds: Vec::new(),
        };
        let mut members = work.vec(count)?;
        let mut index = ChartIndex::new();
        let angle = angle_deg.to_radians();
        let mut neighbors = work.filled(count, [None; 3])?;
        for (i, sides) in surface.neighbors.iter().enumerate() {
            work.step(1)?;
            for (side, edge) in sides.iter().enumerate() {
                if let Some(edge) = edge {
                    let j = edge.triangle;
                    let allowed = !edge.uv_seam
                        && !edge.boolean_seam
                        && within_angle(
                            surface.triangles[i].normal,
                            surface.triangles[j].normal,
                            angle,
                        );
                    neighbors[i][side] = Some((j, allowed));
                }
            }
        }
        for (first, seed) in surface.triangles.iter().enumerate() {
            work.step(1)?;
            if charts.islands[first] != UNASSIGNED {
                continue;
            }
            let basis = Basis::new(mesh, seed);
            let chart = charts.bounds.len();
            let projected = basis.project(seed.points(mesh));
            if !positive(projected) {
                return Err(projection_error());
            }
            let mut chart_bounds = Bounds::of(projected);
            charts.islands[first] = chart;
            charts.projected[first] = projected;
            members.clear();
            members.push(first);
            index.clear();
            index.insert(first, chart_bounds, work)?;
            let mut head = 0;
            while let Some(&current) = members.get(head) {
                work.step(1)?;
                head += 1;
                for &(next, allowed) in neighbors[current].iter().flatten() {
                    work.step(1)?;
                    if !allowed || charts.islands[next] != UNASSIGNED {
                        continue;
                    }
                    // A second route around a hard chart boundary must not join
                    // both sides of that boundary into this chart.
                    if neighbors[next]
                        .iter()
                        .flatten()
                        .any(|&(other, allowed)| !allowed && charts.islands[other] == chart)
                    {
                        continue;
                    }
                    let candidate = &surface.triangles[next];
                    if !within_angle(seed.normal, candidate.normal, angle) {
                        continue;
                    }
                    let projected = basis.project(candidate.points(mesh));
                    if !positive(projected) {
                        continue;
                    }
                    let candidate_bounds = Bounds::of(projected);
                    if index.overlaps(projected, candidate_bounds, &charts.projected, work)? {
                        continue;
                    }
                    index.insert(next, candidate_bounds, work)?;
                    chart_bounds.include(candidate_bounds);
                    charts.islands[next] = chart;
                    charts.projected[next] = projected;
                    members.push(next);
                }
            }
            work.push(&mut charts.bounds, chart_bounds)?;
        }
        Ok(charts)
    }

    // Projection can become non-injective after packing and rounding to f32.
    // Reproject the offending chart as single triangles in delivery order.
    pub(super) fn split(
        &mut self,
        chart: usize,
        mesh: &PolyMesh,
        surface: &Surface,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        let mut count = 0;
        for (i, island) in self.islands.iter_mut().enumerate() {
            work.step(1)?;
            if *island != chart {
                continue;
            }
            let triangle = &surface.triangles[i];
            let projected = Basis::new(mesh, triangle).project(triangle.points(mesh));
            if !positive(projected) {
                return Err(projection_error());
            }
            self.projected[i] = projected;
            let bounds = Bounds::of(projected);
            if count == 0 {
                self.bounds[chart] = bounds;
            } else {
                *island = self.bounds.len();
                work.push(&mut self.bounds, bounds)?;
            }
            count += 1;
        }
        Ok(count > 1)
    }

    pub(super) fn compact_ids(&mut self, work: &mut Work<'_>) -> Result<(), ModelError> {
        let mut ids = work.filled(self.bounds.len(), UNASSIGNED)?;
        let mut next = 0;
        for island in &mut self.islands {
            work.step(1)?;
            let id = &mut ids[*island];
            if *id == UNASSIGNED {
                *id = next;
                next += 1;
            }
            *island = *id;
        }
        Ok(())
    }
}

// Append accepted triangles to balanced bounding-box trees. Two trees of
// equal size merge into the next level, keeping insertion and query depth
// bounded while nearby triangles in growth order share bounding boxes.
struct ChartIndex {
    nodes: Vec<Node>,
    roots: [Option<usize>; usize::BITS as usize],
}

struct Node {
    bounds: Bounds,
    contents: Contents,
}

enum Contents {
    Triangle(usize),
    Branch([usize; 2]),
}

impl ChartIndex {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            roots: [None; usize::BITS as usize],
        }
    }

    fn clear(&mut self) {
        self.nodes.clear();
        self.roots.fill(None);
    }

    fn insert(
        &mut self,
        triangle: usize,
        mut bounds: Bounds,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let mut root = self.nodes.len();
        work.push(
            &mut self.nodes,
            Node {
                bounds,
                contents: Contents::Triangle(triangle),
            },
        )?;
        for slot in &mut self.roots {
            work.step(1)?;
            let Some(left) = slot.take() else {
                *slot = Some(root);
                return Ok(());
            };
            bounds.include(self.nodes[left].bounds);
            let children = [left, root];
            root = self.nodes.len();
            work.push(
                &mut self.nodes,
                Node {
                    bounds,
                    contents: Contents::Branch(children),
                },
            )?;
        }
        Err(overflow())
    }

    fn overlaps(
        &self,
        triangle: Projection,
        bounds: Bounds,
        projected: &[Projection],
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        for &root in self.roots.iter().rev().flatten() {
            if self.overlaps_node(root, triangle, bounds, projected, work)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn overlaps_node(
        &self,
        root: usize,
        triangle: Projection,
        bounds: Bounds,
        projected: &[Projection],
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        work.step(1)?;
        let node = &self.nodes[root];
        if !node.bounds.overlaps(bounds) {
            return Ok(false);
        }
        match node.contents {
            Contents::Triangle(other) => {
                work.step(1)?;
                Ok(overlaps(triangle, projected[other], turn))
            }
            Contents::Branch([left, right]) => Ok(self
                .overlaps_node(left, triangle, bounds, projected, work)?
                || self.overlaps_node(right, triangle, bounds, projected, work)?),
        }
    }
}

struct Basis {
    origin: Vec3D,
    u: Vec3D,
    v: Vec3D,
}

impl Basis {
    fn new(mesh: &PolyMesh, seed: &Triangle) -> Self {
        let normal = seed.normal;
        let mut axis = 0;
        for i in 1..3 {
            if normal[i].abs() < normal[axis].abs() {
                axis = i;
            }
        }
        let mut reference = [0.0; 3];
        reference[axis] = 1.0;
        let u = normalize(cross(reference, normal)).expect("least aligned axis spans the plane");
        Self {
            origin: seed.points(mesh)[0],
            u,
            v: cross(normal, u),
        }
    }

    fn project(&self, points: [Vec3D; 3]) -> Projection {
        points.map(|point| {
            let offset = sub(point, self.origin);
            [dot(offset, self.u), dot(offset, self.v)]
        })
    }
}

fn within_angle(a: Vec3D, b: Vec3D, radians: f64) -> bool {
    length(cross(a, b)).atan2(dot(a, b)) <= radians
}

fn positive([a, b, c]: Projection) -> bool {
    let area = turn(a, b, c);
    area > 0.0 && area.is_finite()
}

fn projection_error() -> ModelError {
    ModelError::new(
        ModelErrorKind::PrecisionCollapse,
        "auto_uv could not represent a delivered triangle in its local projection",
    )
}
