//! Balanced deterministic BVH shared by segment and triangle queries.

use std::ops::Range;

use crate::budget::{overflow, product};
use crate::error::ModelError;
use crate::math::{Vec3D, sub};
use crate::socket::Aabb64;

use super::Work;

const LEAF_CAPACITY: usize = 4;

/// A primitive with its stable ID in source order.
pub(super) struct Entry<T> {
    pub(super) id: usize,
    pub(super) bounds: Aabb64,
    pub(super) geometry: T,
}

struct Node {
    bounds: Aabb64,
    contents: Contents,
}

enum Contents {
    Leaf(Range<usize>),
    Branch([usize; 2]),
}

/// Median-split f64 bounds with contiguous leaves and a logarithmic traversal stack.
pub(super) struct Bvh<T> {
    entries: Vec<Entry<T>>,
    nodes: Vec<Node>,
}

impl<T> Bvh<T> {
    pub(super) fn build(
        mut entries: Vec<Entry<T>>,
        work: &mut Work<'_, '_>,
    ) -> Result<Self, ModelError> {
        let mut nodes = Vec::new();
        if !entries.is_empty() {
            // After k splits the largest possible node contains ceil(n / 2^k) entries.
            let leaves = entries
                .len()
                .div_ceil(LEAF_CAPACITY)
                .checked_next_power_of_two()
                .ok_or_else(overflow)?;
            nodes = work.vec(product(2, leaves)? - 1)?;
            build_node(&mut entries, 0, &mut nodes, work)?;
        }
        Ok(Self { entries, nodes })
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn bounds(&self) -> Option<Aabb64> {
        self.nodes.last().map(|node| node.bounds)
    }

    /// Visits intersecting leaves until a primitive reports a hit.
    ///
    /// `state` can shrink the active search radius after each candidate. Each
    /// node and primitive test is charged before its callback runs.
    pub(super) fn any<Q>(
        &self,
        state: &mut Q,
        work: &mut Work<'_, '_>,
        intersects: impl Fn(&Q, &Aabb64) -> bool,
        hits: impl Fn(&mut Q, &Entry<T>) -> bool,
    ) -> Result<bool, ModelError> {
        match self.nodes.len().checked_sub(1) {
            Some(root) => self.any_in(root, state, work, &intersects, &hits),
            None => Ok(false),
        }
    }

    fn any_in<Q>(
        &self,
        index: usize,
        state: &mut Q,
        work: &mut Work<'_, '_>,
        intersects: &impl Fn(&Q, &Aabb64) -> bool,
        hits: &impl Fn(&mut Q, &Entry<T>) -> bool,
    ) -> Result<bool, ModelError> {
        work.step(1)?;
        let node = &self.nodes[index];
        if !intersects(state, &node.bounds) {
            return Ok(false);
        }
        match &node.contents {
            Contents::Leaf(range) => {
                for entry in &self.entries[range.clone()] {
                    work.step(1)?;
                    if hits(state, entry) {
                        return Ok(true);
                    }
                }
            }
            Contents::Branch(children) => {
                for &child in children {
                    if self.any_in(child, state, work, intersects, hits)? {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }
}

fn build_node<T>(
    entries: &mut [Entry<T>],
    start: usize,
    nodes: &mut Vec<Node>,
    work: &mut Work<'_, '_>,
) -> Result<usize, ModelError> {
    work.step(1)?;
    let mut bounds = entries[0].bounds;
    let mut centers = Aabb64::from_point(center(bounds));
    for entry in entries.iter().skip(1) {
        work.step(1)?;
        bounds = bounds.union(&entry.bounds);
        centers.expand(center(entry.bounds));
    }
    let contents = if entries.len() <= LEAF_CAPACITY {
        work.step(entries.len())?;
        entries.sort_unstable_by_key(|entry| entry.id);
        Contents::Leaf(start..start + entries.len())
    } else {
        let span = sub(centers.max, centers.min);
        let axis = (1..3).fold(
            0,
            |longest, i| if span[i] > span[longest] { i } else { longest },
        );
        let middle = entries.len() / 2;
        // Introselect is linear and in-place. Unique IDs break equal-center ties.
        work.step(entries.len())?;
        entries.select_nth_unstable_by(middle, |a, b| {
            a.bounds.min[axis]
                .midpoint(a.bounds.max[axis])
                .total_cmp(&b.bounds.min[axis].midpoint(b.bounds.max[axis]))
                .then_with(|| a.id.cmp(&b.id))
        });
        let (left, right) = entries.split_at_mut(middle);
        Contents::Branch([
            build_node(left, start, nodes, work)?,
            build_node(right, start + middle, nodes, work)?,
        ])
    };
    let index = nodes.len();
    nodes.push(Node { bounds, contents });
    Ok(index)
}

pub(super) fn bounds<const N: usize>(points: [Vec3D; N]) -> Aabb64 {
    let mut bounds = Aabb64::from_point(points[0]);
    for point in points.into_iter().skip(1) {
        bounds.expand(point);
    }
    bounds
}

fn center(bounds: Aabb64) -> Vec3D {
    std::array::from_fn(|axis| bounds.min[axis].midpoint(bounds.max[axis]))
}
