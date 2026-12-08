use crate::budget::overflow;
use crate::math::{Vec3D, cross, dot, length, normalize, sub};
use crate::mesh::PolyMesh;
use crate::{ModelError, ModelErrorKind};

use super::contact::{ProjectedTriangle, conflicts};
use super::orient_robust;
use super::surface::{Surface, Triangle};
use super::validation::Bounds;
use super::{UNASSIGNED, Work, clamped_priority};

pub(super) type Projection = [[f64; 2]; 3];

/// A chart's local bounds and linear multiplier in the atlas.
#[derive(Clone, Copy)]
pub(super) struct ChartBounds {
    pub(super) bounds: Bounds,
    pub(super) density: f64,
    pub(super) protect_extent: bool,
}

impl ChartBounds {
    fn new(bounds: Bounds, density: f64) -> Self {
        Self {
            bounds,
            density,
            protect_extent: false,
        }
    }

    pub(super) fn weighted_extent(self) -> [f64; 2] {
        self.bounds.extent().map(|extent| extent * self.density)
    }
}

pub(super) struct Charts {
    pub(super) islands: Vec<usize>,
    pub(super) projected: Vec<Projection>,
    pub(super) bounds: Vec<ChartBounds>,
    members: Vec<usize>,
}

impl Charts {
    pub(super) fn grow(
        mesh: &PolyMesh,
        surface: &Surface,
        angle_deg: f64,
        priorities: Option<&[f64]>,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let count = surface.triangles.len();
        let mut charts = Self {
            islands: work.filled(count, UNASSIGNED)?,
            projected: work.filled(count, [[0.0; 2]; 3])?,
            bounds: Vec::new(),
            members: work.vec(count)?,
        };
        let mut index = ChartIndex::new();
        let angle = angle_deg.to_radians();
        let mut neighbors = work.filled(count, [None; 3])?;
        let priority = |triangle: usize| {
            priorities.map_or(1.0, |weights| {
                clamped_priority(weights[surface.triangles[triangle].face.0 as usize])
            })
        };
        for (i, sides) in surface.neighbors.iter().enumerate() {
            work.step(1)?;
            let current_priority = priority(i);
            for (side, edge) in sides.iter().enumerate() {
                if let Some(edge) = edge {
                    let j = edge.triangle;
                    let allowed = !edge.uv_seam
                        && !edge.boolean_seam
                        && !edge.material_seam
                        && current_priority == priority(j)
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
            charts.members.clear();
            charts.members.push(first);
            index.clear();
            index.insert(first, chart_bounds, work)?;
            let mut head = 0;
            while let Some(&current) = charts.members.get(head) {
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
                    if index.conflicts(
                        surface,
                        ProjectedTriangle::new(surface, next, projected, false),
                        candidate_bounds,
                        &charts.projected,
                        work,
                    )? {
                        continue;
                    }
                    index.insert(next, candidate_bounds, work)?;
                    chart_bounds.include(candidate_bounds);
                    charts.islands[next] = chart;
                    charts.projected[next] = projected;
                    charts.members.push(next);
                }
            }
            work.push(
                &mut charts.bounds,
                ChartBounds::new(chart_bounds, priority(first)),
            )?;
        }
        Ok(charts)
    }

    // Isolate the offending triangle after packing and rounding. Keep the
    // original projection for each remaining connected component, so a local
    // collapse does not fragment an otherwise valid chart.
    pub(super) fn split(
        &mut self,
        offender: usize,
        mesh: &PolyMesh,
        surface: &Surface,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        let chart = self.islands[offender];
        let mut remaining = false;
        for (i, island) in self.islands.iter_mut().enumerate() {
            work.step(1)?;
            if *island == chart && i != offender {
                *island = UNASSIGNED;
                remaining = true;
            }
        }
        if !remaining {
            return Ok(false);
        }

        let density = self.bounds[chart].density;
        let bounds = self.reproject(mesh, surface, offender)?;
        self.islands[offender] = self.bounds.len();
        work.push(&mut self.bounds, ChartBounds::new(bounds, density))?;

        let mut next_chart = chart;
        for first in 0..self.islands.len() {
            work.step(1)?;
            if self.islands[first] != UNASSIGNED {
                continue;
            }
            self.members.clear();
            self.members.push(first);
            self.islands[first] = next_chart;
            let mut bounds = Bounds::of(self.projected[first]);
            while let Some(i) = self.members.pop() {
                work.step(1)?;
                for neighbor in surface.neighbors[i].iter().flatten() {
                    let other = neighbor.triangle;
                    if self.islands[other] == UNASSIGNED {
                        self.islands[other] = next_chart;
                        bounds.include(Bounds::of(self.projected[other]));
                        self.members.push(other);
                    }
                }
            }
            // A component consisting of one triangle gets its own local basis,
            // just as the offending triangle does.
            if surface.neighbors[first]
                .iter()
                .flatten()
                .all(|neighbor| self.islands[neighbor.triangle] != next_chart)
            {
                bounds = self.reproject(mesh, surface, first)?;
            }
            let chart_bounds = ChartBounds::new(bounds, density);
            if next_chart == chart {
                self.bounds[chart] = chart_bounds;
            } else {
                work.push(&mut self.bounds, chart_bounds)?;
            }
            next_chart = self.bounds.len();
        }
        Ok(true)
    }

    pub(super) fn preserve_area(
        &mut self,
        index: usize,
        mesh: &PolyMesh,
        surface: &Surface,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        if self.split(index, mesh, surface, work)? {
            return Ok(true);
        }
        let chart = &mut self.bounds[self.islands[index]];
        if chart.protect_extent {
            return Ok(false);
        }
        // Put the longest side directly on an atlas axis. The two endpoints
        // then round to the same ordinate, so even a needle has stable winding
        // once the packer reserves room for its altitude.
        let points = surface.triangles[index].points(mesh);
        let lengths =
            std::array::from_fn::<_, 3, _>(|i| length(sub(points[(i + 1) % 3], points[i])));
        let side = (0..3)
            .max_by(|&a, &b| lengths[a].total_cmp(&lengths[b]))
            .expect("three sides");
        let [a, b, c] = std::array::from_fn(|i| points[(side + i) % 3]);
        let edge = sub(b, a);
        let offset = sub(c, a);
        let width = lengths[side];
        let height = length(cross(edge, offset)) / width;
        let mut projection = [
            [0.0, 0.0],
            [width, 0.0],
            [dot(offset, edge) / width, height],
        ];
        projection.rotate_right(side);
        if !positive(projection) {
            return Err(projection_error());
        }
        self.projected[index] = projection;
        chart.bounds = Bounds::of(projection);
        chart.protect_extent = true;
        Ok(true)
    }

    fn reproject(
        &mut self,
        mesh: &PolyMesh,
        surface: &Surface,
        index: usize,
    ) -> Result<Bounds, ModelError> {
        let triangle = &surface.triangles[index];
        let projected = Basis::new(mesh, triangle).project(triangle.points(mesh));
        if !positive(projected) {
            return Err(projection_error());
        }
        self.projected[index] = projected;
        Ok(Bounds::of(projected))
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

    fn conflicts(
        &self,
        surface: &Surface,
        triangle: ProjectedTriangle,
        bounds: Bounds,
        projected: &[Projection],
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        for &root in self.roots.iter().rev().flatten() {
            if self.conflicts_node(root, surface, triangle, bounds, projected, work)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn conflicts_node(
        &self,
        root: usize,
        surface: &Surface,
        triangle: ProjectedTriangle,
        bounds: Bounds,
        projected: &[Projection],
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        work.step(1)?;
        let node = &self.nodes[root];
        if !node.bounds.intersects(bounds) {
            return Ok(false);
        }
        match node.contents {
            Contents::Triangle(other) => {
                work.step(1)?;
                Ok(conflicts(
                    surface,
                    triangle,
                    ProjectedTriangle::new(surface, other, projected[other], false),
                ))
            }
            Contents::Branch([left, right]) => Ok(self
                .conflicts_node(left, surface, triangle, bounds, projected, work)?
                || self.conflicts_node(right, surface, triangle, bounds, projected, work)?),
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
    let area = orient_robust(a, b, c);
    area > 0.0 && area.is_finite()
}

fn projection_error() -> ModelError {
    ModelError::new(
        ModelErrorKind::PrecisionCollapse,
        "auto_uv could not represent a delivered triangle in its local projection",
    )
}
