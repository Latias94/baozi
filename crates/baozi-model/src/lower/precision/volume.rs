use std::collections::{HashMap, hash_map::Entry};

use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, cross, dot, sub};

use super::{Triangle, allocation_error, checkpoint, reserve};

#[derive(Clone, Copy)]
enum Incidence {
    Single { forward: bool },
    OpposingPair,
    Invalid,
}

struct HalfEdges {
    first_triangle: usize,
    incidence: Incidence,
}

pub(super) struct ClosedShells {
    // A closed shell is named by its representative triangle.
    triangle_shells: Vec<Option<usize>>,
}

impl ClosedShells {
    pub(super) fn new(triangles: &[Triangle], control: CsgControl<'_>) -> Result<Self, ModelError> {
        let mut components = Components::new(triangles.len())?;
        let mut edges = HashMap::<[usize; 2], HalfEdges>::new();
        for (index, triangle) in triangles.iter().enumerate() {
            checkpoint(control, index)?;
            let [a, b, c] = triangle.vertices;
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let forward = from < to;
                let key = [from.min(to), from.max(to)];
                edges.try_reserve(1).map_err(allocation_error)?;
                match edges.entry(key) {
                    Entry::Occupied(mut entry) => {
                        let edge = entry.get_mut();
                        components.join(index, edge.first_triangle);
                        edge.incidence = match edge.incidence {
                            Incidence::Single { forward: first } if first != forward => {
                                Incidence::OpposingPair
                            }
                            _ => Incidence::Invalid,
                        };
                    }
                    Entry::Vacant(entry) => {
                        entry.insert(HalfEdges {
                            first_triangle: index,
                            incidence: Incidence::Single { forward },
                        });
                    }
                }
            }
        }

        let mut open = Vec::new();
        reserve(&mut open, triangles.len())?;
        open.resize(triangles.len(), false);
        for (index, edge) in edges.into_values().enumerate() {
            checkpoint(control, index)?;
            if !matches!(edge.incidence, Incidence::OpposingPair) {
                open[components.root(edge.first_triangle)] = true;
            }
        }

        let mut triangle_shells = Vec::new();
        reserve(&mut triangle_shells, triangles.len())?;
        let mut has_closed_shell = false;
        for index in 0..triangles.len() {
            checkpoint(control, index)?;
            let root = components.root(index);
            let shell = (!open[root]).then_some(root);
            has_closed_shell |= shell.is_some();
            triangle_shells.push(shell);
        }
        if !has_closed_shell {
            triangle_shells = Vec::new();
        }
        Ok(Self { triangle_shells })
    }

    pub(super) fn check(
        &self,
        triangles: &[Triangle],
        positions: &[[Vec3D; 2]],
        meters_per_unit: f64,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        if self.triangle_shells.is_empty() {
            return Ok(());
        }
        let mut volumes = HashMap::<usize, [Sum; 2]>::new();
        for (index, &shell) in self.triangle_shells.iter().enumerate() {
            checkpoint(control, index)?;
            let Some(shell) = shell else { continue };
            // Subtract a vertex of this shell to keep the sum independent of translation.
            let origin = positions[triangles[shell].vertices[0]];
            let [a, b, c] = triangles[index].vertices.map(|vertex| positions[vertex]);
            volumes.try_reserve(1).map_err(allocation_error)?;
            for (phase, volume) in volumes.entry(shell).or_default().iter_mut().enumerate() {
                let [a, b, c] = [a, b, c].map(|point| sub(point[phase], origin[phase]));
                volume.add(dot(a, cross(b, c)));
            }
        }
        for (shell, &owner) in self.triangle_shells.iter().enumerate() {
            checkpoint(control, shell)?;
            if owner != Some(shell) {
                continue;
            }
            // The sums are six times the signed volumes. Either orientation is valid.
            let [before, after] = volumes[&shell].each_ref().map(|sum| sum.value);
            let reason = if !before.is_finite() || !after.is_finite() {
                "closed shell signed volume exceeds representable range"
            } else if before == 0.0 {
                "closed shell signed volume is zero before f32 quantization"
            } else if after == 0.0 {
                "closed shell signed volume collapses to zero after f32 quantization"
            } else if before.is_sign_positive() != after.is_sign_positive() {
                "closed shell signed volume changed sign (inverted shell after f32 quantization)"
            } else {
                continue;
            };
            let triangle = &triangles[shell];
            let points = triangle.vertices.map(|vertex| positions[vertex][0]);
            return Err(triangle.face.collapse_at(reason, points, meters_per_unit));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Sum {
    value: f64,
    correction: f64,
}

impl Sum {
    fn add(&mut self, value: f64) {
        let corrected = value - self.correction;
        let next = self.value + corrected;
        self.correction = (next - self.value) - corrected;
        self.value = next;
    }
}

struct Components {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl Components {
    fn new(count: usize) -> Result<Self, ModelError> {
        let mut parent = Vec::new();
        reserve(&mut parent, count)?;
        parent.extend(0..count);
        let mut rank = Vec::new();
        reserve(&mut rank, count)?;
        rank.resize(count, 0);
        Ok(Self { parent, rank })
    }

    fn root(&mut self, mut index: usize) -> usize {
        while self.parent[index] != index {
            self.parent[index] = self.parent[self.parent[index]];
            index = self.parent[index];
        }
        index
    }

    fn join(&mut self, left: usize, right: usize) {
        let mut left = self.root(left);
        let mut right = self.root(right);
        if left == right {
            return;
        }
        if self.rank[left] < self.rank[right] {
            std::mem::swap(&mut left, &mut right);
        }
        self.parent[right] = left;
        if self.rank[left] == self.rank[right] {
            self.rank[left] += 1;
        }
    }
}
