//! Continuous contact checks for the triangles an operation will deliver.

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, is_finite};
use crate::mesh::VertId;
use crate::socket::Aabb64;

use super::invalid;

mod contact;
mod exact;
mod integer;
mod polynomial;

use contact::Contact;

#[cfg(test)]
#[path = "../../tests/m9_motion_swept/cases.rs"]
mod tests;

/// The linear path of one corner of a delivered triangle.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Trajectory {
    /// Position on the source surface at `t = 0`.
    pub(crate) start: Vec3D,
    /// Delivered position at `t = 1`.
    pub(crate) end: Vec3D,
    /// Delivered topological vertex, including distinct IDs for displaced copies.
    pub(crate) vertex: VertId,
}

/// Rejects contact between delivered triangles at a shared time in `(0, 1]`,
/// except along their common trajectory vertex or edge. The source geometry at
/// `t = 0` can include collapsed birth triangles and coinciding copies.
///
/// The caller validates the source surface and supplies the final triangulation,
/// including the diagonals of born quads. The gate bills scratch and work before
/// use and polls `control`.
pub(crate) fn check(
    triangles: &[[Trajectory; 3]],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    control.check()?;
    let mut work = Work {
        ledger,
        control,
        until_poll: 0,
        integer_words: 0,
    };
    let count = triangles.len();
    work.ledger.charge_buffer(count, size_of::<Entry>())?;
    let mut entries = Vec::new();
    entries.try_reserve_exact(count).map_err(|_| overflow())?;
    for (index, triangle) in triangles.iter().enumerate() {
        work.step(1)?;
        let mut bounds = Aabb64::from_point(triangle[0].start);
        for trajectory in triangle {
            if !is_finite(trajectory.start) || !is_finite(trajectory.end) {
                return Err(invalid("swept triangle has a non-finite trajectory"));
            }
            bounds.expand(trajectory.start);
            bounds.expand(trajectory.end);
        }
        entries.push(Entry { bounds, index });
    }
    if let Some(first) = entries.first() {
        work.step(count)?;
        let overall = entries
            .iter()
            .fold(first.bounds, |bounds, entry| bounds.union(&entry.bounds));
        let axis = (0..3)
            .max_by(|&a, &b| {
                (overall.max[a] - overall.min[a]).total_cmp(&(overall.max[b] - overall.min[b]))
            })
            .expect("three coordinate axes");
        work.step(product(count, count.ilog2() as usize + 1)?)?;
        entries.sort_unstable_by(|a, b| {
            a.bounds.min[axis]
                .total_cmp(&b.bounds.min[axis])
                .then(a.index.cmp(&b.index))
        });
        control.check()?;
        let mut scratch = exact::Scratch::default();
        for (i, a) in entries.iter().enumerate() {
            work.step(1)?;
            for b in &entries[i + 1..] {
                work.step(1)?;
                if b.bounds.min[axis] > a.bounds.max[axis] {
                    break;
                }
                if (0..3).all(|k| {
                    a.bounds.max[k] >= b.bounds.min[k] && b.bounds.max[k] >= a.bounds.min[k]
                }) {
                    work.step(1)?;
                    if intersects(
                        triangles[a.index],
                        triangles[b.index],
                        &mut scratch,
                        &mut work,
                    )? {
                        return Err(invalid(format!(
                            "swept collision between triangles {} and {}",
                            a.index, b.index
                        )));
                    }
                }
            }
        }
    }
    control.check()
}

struct Entry {
    bounds: Aabb64,
    index: usize,
}

fn intersects(
    a: [Trajectory; 3],
    b: [Trajectory; 3],
    scratch: &mut exact::Scratch,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    // A weak separation at the source and a strict separation at delivery
    // imply a strict separation throughout (0, 1] by affine interpolation.
    if (0..3).any(|axis| separated(&a, &b, axis)) {
        return Ok(false);
    }
    let [a0, a1, a2] = a;
    let [b0, b1, b2] = b;
    let vertices = [a0, a1, a2, b0, b1, b2];
    let contact = Contact::new(&vertices);
    let end = vertices.map(|p| p.end);
    if contact.intersects(&mut |predicate| {
        work.step(1)?;
        Ok(predicate.at_end(&end))
    })? {
        return Ok(true);
    }
    if vertices.iter().all(|p| p.start == p.end) {
        return Ok(false);
    }
    scratch.intersects(&vertices, &contact, work)
}

fn separated(a: &[Trajectory; 3], b: &[Trajectory; 3], axis: usize) -> bool {
    let range = |[x, y, z]: [f64; 3]| [x.min(y).min(z), x.max(y).max(z)];
    let ranges = |triangle: &[Trajectory; 3]| {
        [
            range(triangle.map(|p| p.start[axis])),
            range(triangle.map(|p| p.end[axis])),
        ]
    };
    let [[a0, a1], [b0, b1]] = [a, b].map(ranges);
    a0[1] <= b0[0] && a1[1] < b1[0] || b0[1] <= a0[0] && b1[1] < a1[0]
}

struct Work<'a> {
    ledger: &'a mut ModelLedger,
    control: CsgControl<'a>,
    until_poll: usize,
    integer_words: usize,
}

impl Work<'_> {
    fn step(&mut self, count: usize) -> Result<(), ModelError> {
        if count >= self.until_poll {
            self.control.check()?;
            self.until_poll = 128;
        } else {
            self.until_poll -= count;
        }
        self.ledger.charge_work(count)
    }

    fn integer_words(&mut self, words: usize) -> Result<(), ModelError> {
        self.step(words.div_ceil(32))?;
        if words > self.integer_words {
            // At most six coefficients per cached predicate. The remaining
            // slots bound the live coordinates, interval and remainder scratch.
            let live = 6 * exact::PREDICATE_COUNT + 256;
            self.ledger
                .charge_buffer(words - self.integer_words, live * size_of::<u64>())?;
            self.integer_words = words;
        }
        Ok(())
    }
}
