use crate::ModelError;
use crate::mesh::VertId;

use super::contact::{ProjectedTriangle, conflicts, interiors_overlap};
use super::gap::{pixel_gap, separated_by_gap};
use super::orient_robust;
use super::surface::Surface;
use super::{Atlas, UvTriangle, Work};

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub(super) min: [f64; 2],
    pub(super) max: [f64; 2],
}

impl Bounds {
    pub(super) fn of(points: [[f64; 2]; 3]) -> Self {
        let [a, b, c] = points;
        Self {
            min: std::array::from_fn(|i| a[i].min(b[i]).min(c[i])),
            max: std::array::from_fn(|i| a[i].max(b[i]).max(c[i])),
        }
    }

    pub(super) fn include(&mut self, other: Self) {
        for i in 0..2 {
            self.min[i] = self.min[i].min(other.min[i]);
            self.max[i] = self.max[i].max(other.max[i]);
        }
    }

    pub(super) fn extent(self) -> [f64; 2] {
        std::array::from_fn(|i| self.max[i] - self.min[i])
    }

    pub(super) fn intersects(self, other: Self) -> bool {
        (0..2).all(|i| self.min[i] <= other.max[i] && other.min[i] <= self.max[i])
    }
}

pub(super) enum Invalid {
    Degenerate,
    Overlap(usize, usize),
    Atlas,
}

#[derive(Clone, Copy)]
struct Triangle {
    geometry: ProjectedTriangle,
    bounds: Bounds,
    island: usize,
}

impl Triangle {
    fn topology(&self) -> (usize, [VertId; 3]) {
        let mut vertices = self.geometry.vertices;
        vertices.sort_unstable();
        (self.island, vertices)
    }
}

pub(super) struct Validator {
    ordered: Vec<Triangle>,
    sort_scratch: Vec<Triangle>,
    winding: Vec<Option<bool>>,
    pub(super) degenerate: Vec<usize>,
}

impl Validator {
    pub(super) fn new(count: usize, work: &mut Work<'_>) -> Result<Self, ModelError> {
        Ok(Self {
            ordered: work.vec(count)?,
            sort_scratch: Vec::new(),
            winding: work.filled(count, None)?,
            degenerate: Vec::new(),
        })
    }

    pub(super) fn check(
        &mut self,
        uvs: &[UvTriangle],
        islands: &[usize],
        surface: &Surface,
        atlas: Atlas,
        require_positive: bool,
        work: &mut Work<'_>,
    ) -> Result<Result<(), Invalid>, ModelError> {
        self.ordered.clear();
        self.degenerate.clear();
        for chunk in self.winding.chunks_mut(256) {
            work.step(chunk.len())?;
            chunk.fill(None);
        }
        for (index, (&uv, &island)) in uvs.iter().zip(islands).enumerate() {
            work.step(1)?;
            if !uv.into_iter().flatten().all(|v| (0.0..=1.0).contains(&v)) {
                return Ok(Err(Invalid::Atlas));
            }
            let points = uv.map(|point| point.map(f64::from));
            let bounds = Bounds::of(points);
            if (0..2).any(|i| {
                !pixel_gap(0.0, bounds.min[i], atlas.resolution, atlas.gutter)
                    || !pixel_gap(bounds.max[i], 1.0, atlas.resolution, atlas.gutter)
            }) {
                return Ok(Err(Invalid::Atlas));
            }
            let [a, b, c] = points;
            let area = orient_robust(a, b, c);
            let positive = area > 0.0;
            if area == 0.0
                || require_positive && !positive
                || self.winding[island].is_some_and(|sign| sign != positive)
            {
                if !require_positive {
                    return Ok(Err(Invalid::Degenerate));
                }
                work.push(&mut self.degenerate, index)?;
                continue;
            }
            self.winding[island] = Some(positive);
            self.ordered.push(Triangle {
                geometry: ProjectedTriangle::new(surface, index, points, !positive),
                bounds,
                island,
            });
        }
        if !self.degenerate.is_empty() {
            return Ok(Err(Invalid::Degenerate));
        }
        // Authored UVs may place duplicate surface triangles in different
        // locations within the same connected island. Check vertex identities
        // before the geometric sweep can discard disjoint bounding boxes.
        if !require_positive {
            work.sort(&mut self.ordered, &mut self.sort_scratch, |a, b| {
                a.topology().cmp(&b.topology())
            })?;
            for pair in self.ordered.windows(2) {
                work.step(1)?;
                if pair[0].topology() == pair[1].topology() {
                    return Ok(Err(Invalid::Overlap(
                        pair[0].geometry.index,
                        pair[1].geometry.index,
                    )));
                }
            }
        }
        work.sort(&mut self.ordered, &mut self.sort_scratch, |a, b| {
            a.bounds.min[0]
                .total_cmp(&b.bounds.min[0])
                .then(a.geometry.index.cmp(&b.geometry.index))
        })?;
        let spacing = atlas.spacing;
        for (i, a) in self.ordered.iter().enumerate() {
            work.step(1)?;
            for b in &self.ordered[i + 1..] {
                work.step(1)?;
                if a.bounds.max[0] < b.bounds.min[0]
                    && pixel_gap(a.bounds.max[0], b.bounds.min[0], atlas.resolution, spacing)
                {
                    break;
                }
                if a.bounds.intersects(b.bounds) {
                    work.step(1)?;
                    if a.island == b.island {
                        if conflicts(surface, a.geometry, b.geometry) {
                            return Ok(Err(Invalid::Overlap(a.geometry.index, b.geometry.index)));
                        }
                    } else if interiors_overlap(a.geometry.points, b.geometry.points) {
                        return Ok(Err(Invalid::Atlas));
                    }
                }
                if a.island != b.island && spacing != 0 {
                    let low = a.bounds.max[1].min(b.bounds.max[1]);
                    let high = a.bounds.min[1].max(b.bounds.min[1]);
                    if !pixel_gap(low, high, atlas.resolution, spacing)
                        && !separated_by_gap(a.geometry.points, b.geometry.points, atlas, work)?
                    {
                        return Ok(Err(Invalid::Atlas));
                    }
                }
            }
        }
        Ok(Ok(()))
    }
}
