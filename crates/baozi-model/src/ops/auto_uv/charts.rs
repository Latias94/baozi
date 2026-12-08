use crate::math::{Vec3D, cross, dot, length, normalize, sub};
use crate::mesh::PolyMesh;
use crate::{ModelError, ModelErrorKind};

use super::contact::{ProjectedTriangle, conflicts};
use super::orient_robust;
use super::surface::{Surface, Triangle};
use super::validation::{Bounds, BoundsIndex, Repair};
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
        let mut index = BoundsIndex::new();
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
                    let allowed = (!edge.uv_seam || edge.face_local_uvs)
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
                    let candidate = ProjectedTriangle::new(surface, next, projected, false);
                    if index.any(candidate_bounds, work, |other, work| {
                        work.step(1)?;
                        let other =
                            ProjectedTriangle::new(surface, other, charts.projected[other], false);
                        Ok(conflicts(surface, candidate, other))
                    })? {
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

    // Isolate all offending triangles at once and keep the original projection
    // on the connected components that remain.
    pub(super) fn repair(
        &mut self,
        repairs: &[Repair],
        mesh: &PolyMesh,
        surface: &Surface,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        let mut changed = false;
        let mut islands = work.filled(self.islands.len(), UNASSIGNED)?;
        let mut bounds = work.vec(self.bounds.len())?;
        for (first, &repair) in repairs.iter().enumerate() {
            work.step(1)?;
            if islands[first] != UNASSIGNED {
                continue;
            }
            let former = self.islands[first];
            let id = bounds.len();
            islands[first] = id;
            let mut chart = self.bounds[former];
            let merged = surface.neighbors[first]
                .iter()
                .flatten()
                .any(|edge| self.islands[edge.triangle] == former);
            if repair == Repair::Stabilize && !chart.protect_extent {
                chart.bounds = self.preserve_area(mesh, surface, first)?;
                chart.protect_extent = true;
                changed = true;
            } else if repair == Repair::Isolate && merged {
                chart.bounds = self.reproject(mesh, surface, first)?;
                changed = true;
            } else if repair == Repair::Keep && merged {
                self.members.clear();
                self.members.push(first);
                chart.bounds = Bounds::of(self.projected[first]);
                let mut singleton = true;
                while let Some(i) = self.members.pop() {
                    work.step(1)?;
                    for neighbor in surface.neighbors[i].iter().flatten() {
                        let other = neighbor.triangle;
                        if self.islands[other] == former
                            && islands[other] == UNASSIGNED
                            && repairs[other] == Repair::Keep
                        {
                            singleton = false;
                            islands[other] = id;
                            chart.bounds.include(Bounds::of(self.projected[other]));
                            self.members.push(other);
                        }
                    }
                }
                if singleton {
                    chart.bounds = self.reproject(mesh, surface, first)?;
                }
            }
            work.push(&mut bounds, chart)?;
        }
        self.islands = islands;
        self.bounds = bounds;
        Ok(changed)
    }

    fn preserve_area(
        &mut self,
        mesh: &PolyMesh,
        surface: &Surface,
        index: usize,
    ) -> Result<Bounds, ModelError> {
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
        Ok(Bounds::of(projection))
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
