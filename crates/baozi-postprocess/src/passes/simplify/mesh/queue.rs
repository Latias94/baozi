use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

use super::super::{SimplifyMesh, qem};
use super::Mesh;
use super::connectivity::{Edge, Sides};
use crate::util::topology::checkpoint;
use crate::{PassContext, PostProcessError};

type Queue = BinaryHeap<Reverse<Candidate>>;

pub(super) struct Candidate {
    pub(super) keep: usize,
    pub(super) remove: usize,
    cost: f64,
    length_squared: f64,
    pub(super) radius: f64,
    generation: usize,
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cost
            .total_cmp(&other.cost)
            .then_with(|| self.length_squared.total_cmp(&other.length_squared))
            .then_with(|| {
                (self.keep, self.remove, self.generation).cmp(&(
                    other.keep,
                    other.remove,
                    other.generation,
                ))
            })
    }
}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Candidate {}

impl Mesh<'_> {
    pub(in crate::passes) fn reduce(
        &mut self,
        target: usize,
        options: &SimplifyMesh,
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        if self.remaining <= target {
            return Ok(());
        }
        let mut candidates = Vec::new();
        for (index, (&edge, &sides)) in self.edges.iter().enumerate() {
            checkpoint(Some(context), index)?;
            let batch = self.candidates(edge, sides, options);
            candidates.try_reserve(batch.iter().flatten().count())?;
            candidates.extend(batch.into_iter().flatten());
        }
        let mut queue = Queue::from(candidates);
        let mut touched = Vec::new();
        let mut generation = self.generation;
        while self.remaining > target {
            context.check_cancelled()?;
            let Some(Reverse(candidate)) = queue.pop() else {
                break;
            };
            let edge = Edge::new(candidate.keep, candidate.remove);
            let Some(&sides) = self.edges.get(&edge) else {
                continue;
            };
            if sides.generation != candidate.generation
                || self.last_extremum(candidate.remove)
                || !self.can_collapse(candidate.keep, candidate.remove, edge, sides, context)?
            {
                continue;
            }
            generation += 1;
            touched.clear();
            self.collapse(candidate, sides, generation, &mut touched, context)?;
            if self.remaining <= target {
                break;
            }
            for &vertex in &touched {
                self.refresh(vertex, generation, options, &mut queue, context)?;
            }
            // At most two live entries can represent an edge. Bound the backlog of stale ones.
            if queue.len() > self.edges.len().saturating_mul(4) {
                queue.retain(|Reverse(candidate)| {
                    self.edges
                        .get(&Edge::new(candidate.keep, candidate.remove))
                        .is_some_and(|sides| sides.generation == candidate.generation)
                });
            }
        }
        self.generation = generation;
        Ok(())
    }

    fn candidates(
        &self,
        edge: Edge,
        sides: Sides,
        options: &SimplifyMesh,
    ) -> [Option<Reverse<Candidate>>; 2] {
        let [a, b] = edge.0;
        let [left, right] = [&self.vertices[a], &self.vertices[b]];
        if left.border && right.border && !sides.boundary() {
            return [None, None];
        }
        let mut metrics = None;
        [(a, b, left, right), (b, a, right, left)].map(|(keep, remove, to, from)| {
            if from.feature
                || (from.border && (options.lock_borders || !to.border))
                || self.last_extremum(remove)
            {
                return None;
            }
            let (quadric, length_squared, distance) = *metrics.get_or_insert_with(|| {
                let (mut quadric, added) = match &self.unlocked_quadrics {
                    Some(quadrics) if !options.lock_borders => (quadrics[a], quadrics[b]),
                    _ => (left.quadric, right.quadric),
                };
                quadric.add(added);
                let length_squared = qem::distance_squared(left.point, right.point);
                let distance = self.geometric_error.map_or(0.0, |_| {
                    qem::distance_bound(self.positions.get_f64(a), self.positions.get_f64(b))
                });
                (quadric, length_squared, distance)
            });
            // Each cluster already has a radius around its representative. The triangle
            // inequality bounds how far any member can be from the receiving endpoint.
            let radius = to.radius.max(qem::add_bound(from.radius, distance));
            if options
                .max_error
                .is_some_and(|limit| radius > f64::from(limit))
            {
                return None;
            }
            Some(Reverse(Candidate {
                keep,
                remove,
                radius,
                length_squared,
                generation: sides.generation,
                cost: quadric.cost(to.point),
            }))
        })
    }

    fn last_extremum(&self, vertex: usize) -> bool {
        let mask = self.vertices[vertex].extrema;
        self.extrema
            .iter()
            .enumerate()
            .any(|(lane, &count)| mask & (1 << lane) != 0 && count == 1)
    }

    fn refresh(
        &mut self,
        vertex: usize,
        generation: usize,
        options: &SimplifyMesh,
        queue: &mut Queue,
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        for (index, &face) in self.vertices[vertex].incident.iter().enumerate() {
            checkpoint(Some(context), index)?;
            for neighbor in self
                .face(face)
                .vertices
                .into_iter()
                .filter(|&neighbor| neighbor != vertex)
            {
                let edge = Edge::new(vertex, neighbor);
                let sides = self.edges.get_mut(&edge).expect("face edge in adjacency");
                if sides.generation != generation {
                    sides.generation = generation;
                    let sides = *sides;
                    let batch = self.candidates(edge, sides, options);
                    queue.try_reserve(batch.iter().flatten().count())?;
                    queue.extend(batch.into_iter().flatten());
                }
            }
        }
        Ok(())
    }
}
