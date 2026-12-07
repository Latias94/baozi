use std::cmp::Ordering::{self, Equal, Greater, Less};
use std::ops::Range;

use crate::error::ModelError;
use crate::mesh::VertId;
use crate::socket::Aabb64;

use super::cells::{Entry, overlaps};
use super::{Kind, Owner, Scene, Work, invalid};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Group {
    Static,
    Boundary,
    Edge(u32),
    Corner(u32),
}

impl Group {
    pub(super) fn of(kind: Kind, scene: &Scene<'_>) -> Self {
        match kind {
            Kind::SourceTriangle(_) => Self::Static,
            Kind::Boundary(_) => Self::Boundary,
            Kind::OutputTriangle(face) | Kind::Patch(face) => match scene.owners[face.0 as usize] {
                Owner::Retained(_) => Self::Static,
                Owner::Edge(edge) => Self::Edge(edge.0),
                Owner::Corner(vertex) => Self::Corner(vertex.0),
            },
        }
    }
}

pub(super) fn check(
    scene: &Scene<'_>,
    entries: &mut [Entry],
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    if entries.is_empty() {
        return Ok(());
    }
    work.sort(entries.len())?;
    let group_key = |entry: &Entry| (Group::of(entry.kind, scene), entry.kind.moves());
    entries.sort_unstable_by_key(group_key);
    let mut nodes = Vec::new();
    let mut roots = Vec::new();
    let mut start = 0;
    let mut bounds = entries[0].bounds;
    for group in entries.chunk_by_mut(|a, b| group_key(a) == group_key(b)) {
        work.step(group.len())?;
        let root = build(group, start, &mut nodes, work)?;
        bounds = bounds.union(&nodes[root].bounds);
        work.reserve_one(&mut roots)?;
        roots.push((Group::of(group[0].kind, scene), root));
        start += group.len();
    }
    let axis = extent_axis(bounds);
    work.sort(roots.len())?;
    roots.sort_unstable_by(|&(a, i), &(b, j)| {
        nodes[i].bounds.min[axis]
            .total_cmp(&nodes[j].bounds.min[axis])
            .then(a.cmp(&b))
            .then(nodes[i].moves.cmp(&nodes[j].moves))
    });
    let tree = Tree {
        scene,
        entries,
        nodes,
    };
    for (i, &(group, root)) in roots.iter().enumerate() {
        work.step(1)?;
        // Ordered rails and locally embedded corner patches are checked as
        // units against other owners. Skip their internal pairs as a group.
        if group == Group::Boundary {
            tree.within(root, work)?;
        }
        for &(other_group, other) in &roots[i + 1..] {
            work.step(1)?;
            if tree.nodes[other].bounds.min[axis] > tree.nodes[root].bounds.max[axis] {
                break;
            }
            if group == other_group {
                continue;
            }
            let groups = [group, other_group];
            let moves = [root, other].map(|i| tree.nodes[i].moves);
            if !moves.contains(&true) || moves != [true; 2] && scene.join_origin(groups).is_some() {
                // Endpoint copies of attached patches are checked by the
                // synchronized moving pair. Keep unrelated static tests.
                continue;
            }
            let motion = if moves == [true; 2] {
                JointMotion::new(scene, groups)
            } else {
                None
            };
            tree.between(root, other, motion, work)?;
        }
    }
    work.step(0)
}

struct Node {
    bounds: Aabb64,
    end_bounds: Aabb64,
    contents: Contents,
    moves: bool,
}

enum Contents {
    Leaf(Range<usize>),
    Branch([usize; 2]),
}

fn build(
    entries: &mut [Entry],
    start: usize,
    nodes: &mut Vec<Node>,
    work: &mut Work<'_>,
) -> Result<usize, ModelError> {
    let mut bounds = entries[0].bounds;
    let mut end_bounds = entries[0].end_bounds;
    let mut centers = Aabb64::from_point(center(end_bounds));
    let moves = entries[0].kind.moves();
    for entry in entries.iter() {
        work.step(1)?;
        bounds = bounds.union(&entry.bounds);
        end_bounds = end_bounds.union(&entry.end_bounds);
        centers.expand(center(entry.end_bounds));
    }
    let contents = if entries.len() <= 4 {
        Contents::Leaf(start..start + entries.len())
    } else {
        let axis = extent_axis(centers);
        let split = entries.len() / 2;
        work.step(entries.len())?;
        entries.select_nth_unstable_by(split, |a, b| {
            center(a.end_bounds)[axis]
                .total_cmp(&center(b.end_bounds)[axis])
                .then(a.kind.cmp(&b.kind))
                .then(a.samples.cmp(&b.samples))
        });
        let (left, right) = entries.split_at_mut(split);
        Contents::Branch([
            build(left, start, nodes, work)?,
            build(right, start + split, nodes, work)?,
        ])
    };
    work.reserve_one(nodes)?;
    let index = nodes.len();
    nodes.push(Node {
        bounds,
        end_bounds,
        contents,
        moves,
    });
    Ok(index)
}

struct Tree<'a, 'mesh> {
    scene: &'a Scene<'mesh>,
    entries: &'a [Entry],
    nodes: Vec<Node>,
}

impl Tree<'_, '_> {
    fn within(&self, root: usize, work: &mut Work<'_>) -> Result<(), ModelError> {
        work.step(1)?;
        match &self.nodes[root].contents {
            Contents::Leaf(range) => {
                for a in range.clone() {
                    for b in a + 1..range.end {
                        self.candidate(a, b, None, work)?;
                    }
                }
            }
            &Contents::Branch([left, right]) => {
                self.within(left, work)?;
                self.between(left, right, None, work)?;
                self.within(right, work)?;
            }
        }
        Ok(())
    }

    fn between(
        &self,
        a: usize,
        b: usize,
        motion: Option<JointMotion>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        work.step(1)?;
        let [left, right] = [&self.nodes[a], &self.nodes[b]];
        if !overlaps(left.bounds, right.bounds)
            || motion.is_some_and(|m| !m.overlaps(left.end_bounds, right.end_bounds))
        {
            return Ok(());
        }
        match (&left.contents, &right.contents) {
            (Contents::Leaf(left), Contents::Leaf(right)) => {
                for a in left.clone() {
                    for b in right.clone() {
                        self.candidate(a, b, motion.map(|m| m.origin), work)?;
                    }
                }
            }
            (Contents::Branch(children), _) => {
                for &child in children {
                    self.between(child, b, motion, work)?;
                }
            }
            (_, Contents::Branch(children)) => {
                for &child in children {
                    self.between(a, child, motion, work)?;
                }
            }
        }
        Ok(())
    }

    fn candidate(
        &self,
        a: usize,
        b: usize,
        join: Option<VertId>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        work.step(1)?;
        let [a, b] = [&self.entries[a], &self.entries[b]];
        if overlaps(a.bounds, b.bounds) && self.scene.intersects(a, b, join, work)? {
            return Err(invalid(format!(
                "bevel swept collision between {:?} and {:?}",
                a.kind, b.kind,
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct JointMotion {
    origin: VertId,
    rays: [[Ordering; 3]; 2],
}

impl JointMotion {
    fn new(scene: &Scene<'_>, groups: [Group; 2]) -> Option<Self> {
        let origin = scene.common_origin(groups)?;
        let point = scene.source.positions[origin.0 as usize];
        let rays = groups.map(|group| {
            let ends = scene.patch_source(group).expect("joined patch source");
            ends.into_iter()
                .find(|&id| id != origin)
                .map_or([Equal; 3], |other| {
                    let end = scene.source.positions[other.0 as usize];
                    std::array::from_fn(|i| {
                        end[i].partial_cmp(&point[i]).expect("finite displacement")
                    })
                })
        });
        Some(Self { origin, rays })
    }

    fn overlaps(self, a: Aabb64, b: Aabb64) -> bool {
        let [u, v] = self.rays;
        (0..3).all(|i| {
            (a.max[i] >= b.min[i] || u[i] == Greater || v[i] == Less)
                && (b.max[i] >= a.min[i] || v[i] == Greater || u[i] == Less)
        })
    }
}

fn extent_axis(bounds: Aabb64) -> usize {
    (1..3).fold(0, |axis, next| {
        if bounds.max[next] - bounds.min[next] > bounds.max[axis] - bounds.min[axis] {
            next
        } else {
            axis
        }
    })
}

fn center(bounds: Aabb64) -> [f64; 3] {
    std::array::from_fn(|i| bounds.min[i].midpoint(bounds.max[i]))
}
