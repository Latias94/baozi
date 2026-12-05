use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ops::Range;

use super::control::{Stop, Work, WorkResult, sort};
use super::distance::{self, Witness};
use super::math::{Bounds, Point};
use super::predicates::Indeterminate;
use super::tri_tri::Triangle;

const LEAF_SIZE: usize = 8;

#[derive(Default)]
pub(super) struct Bvh {
    nodes: Vec<Node>,
    order: Vec<Item>,
}

struct Node {
    bounds: Bounds,
    range: Range<usize>,
    children: Option<[usize; 2]>,
}

struct Item {
    code: u64,
    index: usize,
}

impl Bvh {
    pub(super) fn build(triangles: &[Triangle], work: &mut Work<'_>) -> WorkResult<Self> {
        if triangles.is_empty() {
            return Ok(Self::default());
        }
        let leaves = triangles
            .len()
            .div_ceil(LEAF_SIZE)
            .checked_next_power_of_two()
            .ok_or(Stop::Budget)?;
        let nodes = leaves
            .checked_mul(2)
            .and_then(|value| value.checked_sub(1))
            .ok_or(Stop::Budget)?;
        let mut tree = Self {
            nodes: work.vec(nodes)?,
            order: work.vec(triangles.len())?,
        };
        let mut bounds = triangles[0].bounds;
        for triangle in triangles {
            work.step()?;
            bounds = bounds.union(triangle.bounds);
        }
        for (index, triangle) in triangles.iter().enumerate() {
            work.step()?;
            tree.order.push(Item {
                code: morton(bounds, triangle.bounds.center()),
                index,
            });
        }
        sort(&mut tree.order, |item| (item.code, item.index), work)?;
        tree.subdivide(triangles, 0..triangles.len(), work)?;
        Ok(tree)
    }

    fn subdivide(
        &mut self,
        triangles: &[Triangle],
        range: Range<usize>,
        work: &mut Work<'_>,
    ) -> WorkResult<usize> {
        work.step()?;
        let index = self.nodes.len();
        let bounds = triangles[self.order[range.start].index].bounds;
        self.nodes.push(Node {
            bounds,
            range: range.clone(),
            children: None,
        });
        if range.len() <= LEAF_SIZE {
            for item in &self.order[range] {
                self.nodes[index].bounds =
                    self.nodes[index].bounds.union(triangles[item.index].bounds);
            }
        } else {
            let mid = range.start + range.len() / 2;
            let left = self.subdivide(triangles, range.start..mid, work)?;
            let right = self.subdivide(triangles, mid..range.end, work)?;
            self.nodes[index].children = Some([left, right]);
            self.nodes[index].bounds = self.nodes[left].bounds.union(self.nodes[right].bounds);
        }
        Ok(index)
    }

    pub(super) fn visit_pairs(
        &self,
        rhs: &Self,
        limit: f64,
        work: &mut Work<'_>,
        mut visit: impl FnMut(usize, usize, &mut Work<'_>) -> WorkResult<()>,
    ) -> WorkResult<()> {
        if !self.nodes.is_empty() && !rhs.nodes.is_empty() {
            self.pair_at(rhs, [0, 0], limit, work, &mut visit)?;
        }
        Ok(())
    }

    fn pair_at(
        &self,
        rhs: &Self,
        [lhs, right]: [usize; 2],
        limit: f64,
        work: &mut Work<'_>,
        visit: &mut impl FnMut(usize, usize, &mut Work<'_>) -> WorkResult<()>,
    ) -> WorkResult<()> {
        work.step()?;
        let (a, b) = (&self.nodes[lhs], &rhs.nodes[right]);
        if a.bounds.distance_lower(b.bounds) <= limit {
            if let Some(children) = self.children(rhs, [lhs, right]) {
                for child in children {
                    self.pair_at(rhs, child, limit, work, visit)?;
                }
            } else {
                for x in &self.order[a.range.clone()] {
                    for y in &rhs.order[b.range.clone()] {
                        work.step()?;
                        visit(x.index, y.index, work)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn children(&self, rhs: &Self, [lhs, right]: [usize; 2]) -> Option<[[usize; 2]; 2]> {
        let (a, b) = (&self.nodes[lhs], &rhs.nodes[right]);
        if let Some(children) = a.children
            && (b.children.is_none() || a.range.len() >= b.range.len())
        {
            return Some(children.map(|child| [child, right]));
        }
        b.children
            .map(|children| children.map(|child| [lhs, child]))
    }

    pub(super) fn nearest_pair(
        &self,
        rhs: &Self,
        triangles: [&[Triangle]; 2],
        horizon: f64,
        work: &mut Work<'_>,
    ) -> WorkResult<Result<Option<PairWitness>, Indeterminate>> {
        if self.nodes.is_empty() || rhs.nodes.is_empty() {
            return Ok(Ok(None));
        }
        let result = work.scoped(|work| {
            let mut pending = BinaryHeap::new();
            let mut best: Option<PairWitness> = None;
            let mut numeric = false;
            let entry = |key: [usize; 2]| Entry {
                lower: self.nodes[key[0]]
                    .bounds
                    .distance_lower(rhs.nodes[key[1]].bounds),
                key,
            };
            work.push(&mut pending, entry([0, 0]))?;
            while let Some(Entry { lower, key }) = pending.pop() {
                work.step()?;
                let upper = best.map_or(horizon, |found| found.witness.distance);
                if lower > upper {
                    break;
                }
                if let Some(children) = self.children(rhs, key) {
                    for child in children
                        .map(entry)
                        .into_iter()
                        .filter(|child| child.lower <= upper)
                    {
                        work.push(&mut pending, child)?;
                    }
                    continue;
                }
                let [lhs, right] = key;
                for x in &self.order[self.nodes[lhs].range.clone()] {
                    for y in &rhs.order[rhs.nodes[right].range.clone()] {
                        work.step()?;
                        let (a, b) = (&triangles[0][x.index], &triangles[1][y.index]);
                        let upper = best.map_or(horizon, |found| found.witness.distance);
                        if a.bounds.distance_lower(b.bounds) > upper {
                            continue;
                        }
                        work.check_triangle()?;
                        match distance::triangles(a, b) {
                            Ok(closest) if closest.best.distance <= horizon => {
                                let candidate = PairWitness {
                                    witness: closest.best,
                                    keys: [a.attribution, b.attribution],
                                };
                                if best.is_none_or(|found| candidate.key() < found.key()) {
                                    best = Some(candidate);
                                }
                            }
                            Ok(_) => {}
                            Err(_) => numeric = true,
                        }
                    }
                }
            }
            Ok(if numeric {
                Err(Indeterminate)
            } else {
                Ok(best)
            })
        })?;
        Ok(result)
    }

    pub(super) fn nearest_point(
        &self,
        triangles: &[Triangle],
        point: Point,
        horizon: f64,
        work: &mut Work<'_>,
    ) -> WorkResult<Result<Option<Witness>, Indeterminate>> {
        let mut best = None;
        let mut numeric = false;
        if !self.nodes.is_empty() {
            self.point_at(
                triangles,
                0,
                Bounds::of([point]),
                horizon,
                &mut best,
                &mut numeric,
                work,
            )?;
        }
        Ok(if numeric {
            Err(Indeterminate)
        } else {
            Ok(best.map(|(witness, _)| witness))
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn point_at(
        &self,
        triangles: &[Triangle],
        index: usize,
        point: Bounds,
        horizon: f64,
        best: &mut Option<(Witness, usize)>,
        numeric: &mut bool,
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        work.step()?;
        let node = &self.nodes[index];
        let upper = best.map_or(horizon, |(found, _)| found.distance);
        if node.bounds.distance_lower(point) > upper {
            return Ok(());
        }
        if let Some(mut children) = node.children {
            if self.nodes[children[0]].bounds.distance_lower(point)
                > self.nodes[children[1]].bounds.distance_lower(point)
            {
                children.swap(0, 1);
            }
            for child in children {
                self.point_at(triangles, child, point, horizon, best, numeric, work)?;
            }
        } else {
            for item in &self.order[node.range.clone()] {
                let triangle = &triangles[item.index];
                let upper = best.map_or(horizon, |(found, _)| found.distance);
                if triangle.bounds.distance_lower(point) <= upper {
                    work.check_triangle()?;
                    match distance::point_triangle(point.min, triangle) {
                        Ok(witness) if witness.distance <= horizon => {
                            let key = (witness.distance.to_bits(), item.index);
                            if best.is_none_or(|(found, index)| {
                                key < (found.distance.to_bits(), index)
                            }) {
                                *best = Some((witness, item.index));
                            }
                        }
                        Ok(_) => {}
                        Err(_) => *numeric = true,
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn visit_segment(
        &self,
        bounds: Bounds,
        work: &mut Work<'_>,
        mut visit: impl FnMut(usize, &mut Work<'_>) -> WorkResult<bool>,
    ) -> WorkResult<bool> {
        if !self.nodes.is_empty() {
            self.segment_at(0, bounds, work, &mut visit)
        } else {
            Ok(true)
        }
    }

    fn segment_at(
        &self,
        index: usize,
        bounds: Bounds,
        work: &mut Work<'_>,
        visit: &mut impl FnMut(usize, &mut Work<'_>) -> WorkResult<bool>,
    ) -> WorkResult<bool> {
        work.step()?;
        let node = &self.nodes[index];
        if !bounds.overlaps(node.bounds) {
            return Ok(true);
        }
        if let Some([left, right]) = node.children {
            Ok(self.segment_at(left, bounds, work, visit)?
                && self.segment_at(right, bounds, work, visit)?)
        } else {
            for item in &self.order[node.range.clone()] {
                if !visit(item.index, work)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PairWitness {
    pub(super) witness: Witness,
    keys: [usize; 2],
}

impl PairWitness {
    fn key(self) -> (u64, [usize; 2]) {
        (self.witness.distance.to_bits(), self.keys)
    }
}

struct Entry {
    lower: f64,
    key: [usize; 2],
}

impl PartialEq for Entry {
    fn eq(&self, rhs: &Self) -> bool {
        self.cmp(rhs) == Ordering::Equal
    }
}

impl Eq for Entry {}

impl PartialOrd for Entry {
    fn partial_cmp(&self, rhs: &Self) -> Option<Ordering> {
        Some(self.cmp(rhs))
    }
}

impl Ord for Entry {
    fn cmp(&self, rhs: &Self) -> Ordering {
        rhs.lower
            .total_cmp(&self.lower)
            .then_with(|| rhs.key.cmp(&self.key))
    }
}

fn morton(bounds: Bounds, point: Point) -> u64 {
    let cells: [u64; 3] = std::array::from_fn(|axis| {
        let extent = bounds.max[axis] - bounds.min[axis];
        let fraction = (point[axis] - bounds.min[axis]) / extent;
        (fraction.clamp(0.0, 1.0) * 1023.0) as u64
    });
    (0..10)
        .flat_map(|bit| (0..3).map(move |axis| ((cells[axis] >> bit) & 1) << (3 * bit + axis)))
        .fold(0, |lhs, rhs| lhs | rhs)
}
