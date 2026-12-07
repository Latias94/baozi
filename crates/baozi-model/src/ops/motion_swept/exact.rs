use std::cmp::Ordering;

use crate::budget::overflow;
use crate::error::ModelError;

use super::contact::{Contact, Predicate};
use super::integer::Integer;
use super::polynomial::{Polynomial, Sample};
use super::{Trajectory, Work};

// Choose four, three, or two of six vertices. Areas and differences each
// have three coordinate variants.
pub(super) const PREDICATE_COUNT: usize = 15 + 3 * (20 + 15);

#[derive(Default)]
pub(super) struct Scratch {
    predicates: Vec<Cached>,
}

impl Scratch {
    pub(super) fn intersects(
        &mut self,
        vertices: &[Trajectory; 6],
        contact: &Contact,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        self.predicates.clear();
        if self.predicates.capacity() == 0 {
            work.ledger
                .charge_buffer(PREDICATE_COUNT, size_of::<Cached>())?;
            self.predicates
                .try_reserve_exact(PREDICATE_COUNT)
                .map_err(|_| overflow())?;
        }
        let mut motion = Motion {
            coordinates: Coordinates::new(vertices, work)?,
            predicates: &mut self.predicates,
        };

        if motion.at(Sample::Start, contact, work)? {
            return Ok(true);
        }
        // The contact decision depends only on predicate signs. Visiting a root
        // can expose new predicates through a different branch of that decision.
        // Close over the predicates actually queried, sampling every interior
        // root and the open interval immediately to its right. Each resulting
        // sign cell has the same decision as its sample.
        let mut index = 0;
        while let Some(cached) = motion.predicates.get(index) {
            if cached.interior.is_none() {
                let polynomial = cached.polynomial.clone();
                if polynomial.visit_roots(work, |sample, work| motion.at(sample, contact, work))? {
                    return Ok(true);
                }
            }
            index += 1;
        }
        Ok(false)
    }
}

struct Cached {
    key: Predicate,
    polynomial: Polynomial,
    interior: Option<Ordering>,
}

struct Motion<'a> {
    coordinates: Coordinates,
    predicates: &'a mut Vec<Cached>,
}

impl Motion<'_> {
    fn at(
        &mut self,
        sample: Sample<'_>,
        contact: &Contact,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        contact.intersects(&mut |predicate| {
            work.step(1)?;
            let (key, reversed) = canonical(predicate);
            let cached = self.cached(key, work)?;
            let sign = match cached.interior {
                Some(sign) => sign,
                None => sample.sign(&cached.polynomial, work)?,
            };
            Ok(if reversed { sign.reverse() } else { sign })
        })
    }

    fn cached(&mut self, key: Predicate, work: &mut Work<'_>) -> Result<&Cached, ModelError> {
        if let Some(i) = self.predicates.iter().position(|cached| cached.key == key) {
            return Ok(&self.predicates[i]);
        }
        let mut polynomial = self.coordinates.predicate(key, work)?;
        polynomial.remove_common_twos();
        let interior = polynomial.interior_sign(work)?;
        self.predicates.push(Cached {
            key,
            polynomial,
            interior,
        });
        Ok(self.predicates.last().expect("inserted predicate"))
    }
}

fn canonical(predicate: Predicate) -> (Predicate, bool) {
    match predicate {
        Predicate::Volume(ids) => {
            let (ids, reversed) = ordered(ids);
            (Predicate::Volume(ids), reversed)
        }
        Predicate::Area(ids, axis) => {
            let (ids, reversed) = ordered(ids);
            (Predicate::Area(ids, axis), reversed)
        }
        Predicate::Difference(ids, axis) => {
            let (ids, reversed) = ordered(ids);
            (Predicate::Difference(ids, axis), reversed)
        }
    }
}

fn ordered<const N: usize>(mut ids: [usize; N]) -> ([usize; N], bool) {
    let mut reversed = false;
    for i in 1..N {
        let mut j = i;
        while j != 0 && ids[j] < ids[j - 1] {
            ids.swap(j, j - 1);
            reversed = !reversed;
            j -= 1;
        }
    }
    (ids, reversed)
}

struct Coordinates([[Polynomial; 3]; 6]);

impl Coordinates {
    fn new(vertices: &[Trajectory; 6], work: &mut Work<'_>) -> Result<Self, ModelError> {
        let mut coordinates = Self(std::array::from_fn(|_| {
            std::array::from_fn(|_| Polynomial::default())
        }));
        for axis in 0..3 {
            let values = vertices.map(|p| [p.start[axis], p.end[axis]].map(Binary64::new));
            let exponent = values
                .iter()
                .flatten()
                .filter(|p| p.significand != 0)
                .map(|p| p.exponent)
                .min()
                .unwrap_or(0);
            // Each axis has one scale, so orientations and comparisons retain
            // their signs. A common scale keeps the computation integral.
            for (i, [start, end]) in values.into_iter().enumerate() {
                let start = start.scaled(exponent, work)?;
                let end = end.scaled(exponent, work)?;
                coordinates.0[i][axis] = Polynomial::linear(start.clone(), end.sub(&start, work)?);
            }
        }
        Ok(coordinates)
    }

    fn difference(
        &self,
        a: usize,
        b: usize,
        axis: usize,
        work: &mut Work<'_>,
    ) -> Result<Polynomial, ModelError> {
        self.0[a][axis].sub(&self.0[b][axis], work)
    }

    fn displacement(
        &self,
        a: usize,
        b: usize,
        work: &mut Work<'_>,
    ) -> Result<[Polynomial; 3], ModelError> {
        Ok([
            self.difference(a, b, 0, work)?,
            self.difference(a, b, 1, work)?,
            self.difference(a, b, 2, work)?,
        ])
    }

    fn predicate(
        &self,
        predicate: Predicate,
        work: &mut Work<'_>,
    ) -> Result<Polynomial, ModelError> {
        work.step(1)?;
        match predicate {
            Predicate::Difference([a, b], axis) => self.difference(a, b, axis, work),
            Predicate::Area([a, b, c], axis) => {
                let [i, j] = [(axis + 1) % 3, (axis + 2) % 3];
                let left = self
                    .difference(b, a, i, work)?
                    .mul(&self.difference(c, a, j, work)?, work)?;
                let right = self
                    .difference(b, a, j, work)?
                    .mul(&self.difference(c, a, i, work)?, work)?;
                left.sub(&right, work)
            }
            Predicate::Volume([a, b, c, d]) => {
                let u = self.displacement(b, a, work)?;
                let v = self.displacement(c, a, work)?;
                let w = self.displacement(d, a, work)?;
                let mut sum = Polynomial::default();
                for (axis, value) in w.iter().enumerate() {
                    let [i, j] = [(axis + 1) % 3, (axis + 2) % 3];
                    let left = u[i].mul(&v[j], work)?;
                    let right = u[j].mul(&v[i], work)?;
                    let term = left.sub(&right, work)?.mul(value, work)?;
                    sum = sum.add(&term, work)?;
                }
                Ok(sum)
            }
        }
    }
}

struct Binary64 {
    significand: u64,
    exponent: i32,
    negative: bool,
}

impl Binary64 {
    fn new(value: f64) -> Self {
        let bits = value.to_bits();
        let encoded = ((bits >> 52) & 0x7ff) as i32;
        let significand = (bits & ((1 << 52) - 1)) | (u64::from(encoded != 0) << 52);
        let shift = significand.trailing_zeros().min(63);
        Self {
            significand: significand >> shift,
            exponent: encoded.max(1) - 1075 + shift as i32,
            negative: value.is_sign_negative(),
        }
    }

    fn scaled(&self, exponent: i32, work: &mut Work<'_>) -> Result<Integer, ModelError> {
        if self.significand == 0 {
            return Ok(Integer::default());
        }
        let mut value =
            Integer::word(self.significand).shl((self.exponent - exponent) as usize, work)?;
        if self.negative {
            value.negate();
        }
        Ok(value)
    }
}
