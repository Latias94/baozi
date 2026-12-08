use crate::ModelError;
use crate::budget::overflow;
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

    fn expanded(self, gap: f64) -> Self {
        Self {
            min: self.min.map(|v| (v - gap).next_down()),
            max: self.max.map(|v| (v + gap).next_up()),
        }
    }

    fn spatial_key(self) -> u32 {
        let spread = |mut bits: u32| {
            bits = (bits | bits << 8) & 0x00ff_00ff;
            bits = (bits | bits << 4) & 0x0f0f_0f0f;
            bits = (bits | bits << 2) & 0x3333_3333;
            (bits | bits << 1) & 0x5555_5555
        };
        let [x, y] =
            std::array::from_fn(|i| spread(((self.min[i] + self.max[i]) * 32_767.5) as u32));
        x | y << 1
    }
}

pub(super) enum Invalid {
    Triangles,
    Atlas,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Repair {
    Keep,
    Isolate,
    Stabilize,
}

#[derive(Clone, Copy)]
struct Triangle {
    geometry: ProjectedTriangle,
    bounds: Bounds,
    island: usize,
    spatial_key: u32,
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
    index: BoundsIndex,
    pub(super) repairs: Vec<Repair>,
}

impl Validator {
    pub(super) fn new(count: usize, work: &mut Work<'_>) -> Result<Self, ModelError> {
        Ok(Self {
            ordered: work.vec(count)?,
            sort_scratch: Vec::new(),
            winding: work.filled(count, None)?,
            index: BoundsIndex::new(),
            repairs: work.filled(count, Repair::Keep)?,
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
        self.index.clear();
        for chunk in self.winding.chunks_mut(256) {
            work.step(chunk.len())?;
            chunk.fill(None);
        }
        let mut broken = false;
        for (index, (&uv, &island)) in uvs.iter().zip(islands).enumerate() {
            work.step(1)?;
            self.repairs[index] = Repair::Keep;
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
                    return Ok(Err(Invalid::Triangles));
                }
                self.repairs[index] = Repair::Stabilize;
                broken = true;
                continue;
            }
            self.winding[island] = Some(positive);
            self.ordered.push(Triangle {
                geometry: ProjectedTriangle::new(surface, index, points, !positive),
                bounds,
                island,
                spatial_key: bounds.spatial_key(),
            });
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
                    return Ok(Err(Invalid::Triangles));
                }
            }
        }
        // Interleave both coordinate axes so the bounding tree prunes pairs
        // even when a large set of narrow or stacked islands shares one axis.
        work.sort(&mut self.ordered, &mut self.sort_scratch, |a, b| {
            (a.spatial_key, a.geometry.index).cmp(&(b.spatial_key, b.geometry.index))
        })?;
        let gap = f64::from(atlas.spacing) / f64::from(atlas.resolution);
        for (i, &a) in self.ordered.iter().enumerate() {
            work.step(1)?;
            if self.index.any(a.bounds.expanded(gap), work, |j, work| {
                work.step(1)?;
                let b = self.ordered[j];
                let bounds_touch = a.bounds.intersects(b.bounds);
                if a.island == b.island {
                    if bounds_touch && conflicts(surface, a.geometry, b.geometry) {
                        if !require_positive {
                            return Ok(true);
                        }
                        // Cutting one endpoint of every conflicting pair resolves
                        // all observed overlaps while retaining earlier triangles.
                        self.repairs[a.geometry.index.max(b.geometry.index)] = Repair::Isolate;
                        broken = true;
                    }
                    return Ok(false);
                }
                if bounds_touch && interiors_overlap(a.geometry.points, b.geometry.points) {
                    return Ok(true);
                }
                let separated = (0..2).any(|axis| {
                    let low = a.bounds.max[axis].min(b.bounds.max[axis]);
                    let high = a.bounds.min[axis].max(b.bounds.min[axis]);
                    pixel_gap(low, high, atlas.resolution, atlas.spacing)
                });
                Ok(atlas.spacing != 0
                    && !separated
                    && !separated_by_gap(a.geometry.points, b.geometry.points, atlas, work)?)
            })? {
                return Ok(Err(Invalid::Atlas));
            }
            self.index.insert(i, a.bounds, work)?;
        }
        Ok(if broken {
            Err(Invalid::Triangles)
        } else {
            Ok(())
        })
    }
}

// Append leaves to balanced bounding-box trees. Equal-sized trees are merged
// on insertion, so growth and validation can query accepted triangles in place.
pub(super) struct BoundsIndex {
    nodes: Vec<Node>,
    roots: [Option<usize>; usize::BITS as usize],
}

struct Node {
    bounds: Bounds,
    contents: Contents,
}

enum Contents {
    Leaf(usize),
    Branch(usize, usize),
}

impl BoundsIndex {
    pub(super) fn new() -> Self {
        Self {
            nodes: Vec::new(),
            roots: [None; usize::BITS as usize],
        }
    }

    pub(super) fn clear(&mut self) {
        self.nodes.clear();
        self.roots.fill(None);
    }

    pub(super) fn insert(
        &mut self,
        triangle: usize,
        mut bounds: Bounds,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let mut contents = Contents::Leaf(triangle);
        for slot in &mut self.roots {
            work.step(1)?;
            let root = self.nodes.len();
            work.push(&mut self.nodes, Node { bounds, contents })?;
            let Some(left) = slot.take() else {
                *slot = Some(root);
                return Ok(());
            };
            bounds.include(self.nodes[left].bounds);
            contents = Contents::Branch(left, root);
        }
        Err(overflow())
    }

    pub(super) fn any(
        &self,
        bounds: Bounds,
        work: &mut Work<'_>,
        mut test: impl FnMut(usize, &mut Work<'_>) -> Result<bool, ModelError>,
    ) -> Result<bool, ModelError> {
        for &root in self.roots.iter().flatten() {
            if self.visit(root, bounds, work, &mut test)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn visit(
        &self,
        index: usize,
        bounds: Bounds,
        work: &mut Work<'_>,
        test: &mut impl FnMut(usize, &mut Work<'_>) -> Result<bool, ModelError>,
    ) -> Result<bool, ModelError> {
        work.step(1)?;
        let node = &self.nodes[index];
        if !node.bounds.intersects(bounds) {
            return Ok(false);
        }
        match node.contents {
            Contents::Leaf(index) => test(index, work),
            Contents::Branch(left, right) => {
                Ok(self.visit(left, bounds, work, test)?
                    || self.visit(right, bounds, work, test)?)
            }
        }
    }
}
