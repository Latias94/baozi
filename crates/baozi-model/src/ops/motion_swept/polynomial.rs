//! Exact signs on the roots and open time intervals of trajectory predicates.

use std::cmp::Ordering::{self, Equal, Greater, Less};

use crate::budget::product;
use crate::error::ModelError;

use super::{Work, integer::Integer};

// Geometry predicates have degree at most three. A Sturm–Tarski query also
// uses the degree-five product of a defining derivative with a predicate.
#[derive(Clone, Default)]
pub(super) struct Polynomial([Integer; 6]);

impl Polynomial {
    pub(super) fn linear(start: Integer, slope: Integer) -> Self {
        let mut result = Self::default();
        result.0[0] = start;
        result.0[1] = slope;
        result
    }

    fn degree(&self) -> Option<usize> {
        self.0
            .iter()
            .rposition(|coefficient| !coefficient.is_zero())
    }

    pub(super) fn add(&self, rhs: &Self, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let mut result = Self::default();
        for (out, (a, b)) in result.0.iter_mut().zip(self.0.iter().zip(&rhs.0)) {
            *out = a.add(b, work)?;
        }
        Ok(result)
    }

    pub(super) fn sub(&self, rhs: &Self, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let mut result = Self::default();
        for (out, (a, b)) in result.0.iter_mut().zip(self.0.iter().zip(&rhs.0)) {
            *out = a.sub(b, work)?;
        }
        Ok(result)
    }

    pub(super) fn mul(&self, rhs: &Self, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let mut result = Self::default();
        let (Some(left), Some(right)) = (self.degree(), rhs.degree()) else {
            return Ok(result);
        };
        for (i, a) in self.0[..=left].iter().enumerate() {
            for (j, b) in rhs.0[..=right].iter().enumerate() {
                let term = a.mul(b, work)?;
                result.0[i + j] = result.0[i + j].add(&term, work)?;
            }
        }
        Ok(result)
    }

    // A weak sign across all Bernstein coefficients gives a strict sign
    // inside the interval unless the polynomial is identically zero.
    pub(super) fn interior_sign(
        &self,
        work: &mut Work<'_>,
    ) -> Result<Option<Ordering>, ModelError> {
        debug_assert!(self.degree().is_none_or(|degree| degree <= 3));
        let [a, b, c, d, ..] = &self.0;
        if let Some(sign) = uniform([a.sign(), b.sign(), c.sign(), d.sign()]) {
            return Ok(Some(sign));
        }
        let three_a = a.mul(&Integer::word(3), work)?;
        let two_b = b.shl(1, work)?;
        let first = three_a.add(b, work)?;
        let second = three_a.add(&two_b, work)?.add(c, work)?;
        let end = a.add(b, work)?.add(c, work)?.add(d, work)?;
        Ok(uniform([a.sign(), first.sign(), second.sign(), end.sign()]))
    }

    fn derivative(&self, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let mut result = Self::default();
        for (i, coefficient) in self.0.iter().enumerate().skip(1) {
            result.0[i - 1] = coefficient.mul(&Integer::word(i as u64), work)?;
        }
        Ok(result)
    }

    fn negate(&mut self) {
        for coefficient in &mut self.0 {
            coefficient.negate();
        }
    }

    pub(super) fn remove_common_twos(&mut self) {
        if let Some(shift) = self.0.iter().filter_map(Integer::trailing_zeros).min() {
            for coefficient in &mut self.0 {
                coefficient.shr(shift);
            }
        }
    }

    // Each division step multiplies by |leading(divisor)| before canceling
    // the leading term. The result has the sign of the rational remainder.
    fn remainder(mut self, divisor: &Self, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let by = divisor.degree().expect("nonzero divisor");
        if by == 0 {
            return Ok(Self::default());
        }
        let mut scale = divisor.0[by].clone();
        let reverse = scale.sign() == Less;
        if reverse {
            scale.negate();
        }
        while let Some(degree) = self.degree().filter(|&degree| degree >= by) {
            work.step(1)?;
            let mut lead = std::mem::take(&mut self.0[degree]);
            if reverse {
                lead.negate();
            }
            let shift = degree - by;
            for (i, coefficient) in self.0[..degree].iter_mut().enumerate() {
                let scaled = coefficient.mul(&scale, work)?;
                *coefficient = if let Some(j) = i.checked_sub(shift) {
                    let cancel = divisor.0[j].mul(&lead, work)?;
                    scaled.sub(&cancel, work)?
                } else {
                    scaled
                };
            }
            self.remove_common_twos();
        }
        Ok(self)
    }

    fn at(&self, time: &Time, work: &mut Work<'_>) -> Result<Ordering, ModelError> {
        if time.numerator.is_zero() {
            return Ok(self.0[0].sign());
        }
        let Some(degree) = self.degree() else {
            return Ok(Equal);
        };
        let mut value = self.0[degree].clone();
        for i in (0..degree).rev() {
            let scaled = self.0[i].shl(product(time.exponent, degree - i)?, work)?;
            value = value.mul(&time.numerator, work)?.add(&scaled, work)?;
        }
        Ok(value.sign())
    }

    fn at_side(
        &self,
        time: &Time,
        side: Side,
        work: &mut Work<'_>,
    ) -> Result<Ordering, ModelError> {
        let sign = self.at(time, work)?;
        if sign != Equal || side == Side::Point {
            return Ok(sign);
        }
        first_derivative_sign(self, side, work, |p, work| p.at(time, work))
    }

    fn at_root(
        &self,
        root: &Polynomial,
        interval: &Interval,
        work: &mut Work<'_>,
    ) -> Result<Ordering, ModelError> {
        if self.degree().is_none_or(|degree| degree == 0) {
            return Ok(self.0[0].sign());
        }
        // The Cauchy index of root' * self / root sums sign(self(r)) over
        // distinct roots r in the open interval. Here exactly one r lies
        // inside, so this determines the sign even at a multiple root.
        let numerator = root.derivative(work)?.mul(self, work)?;
        let second = numerator.remainder(root, work)?;
        let chain = Chain::new(root, second, work)?;
        let left = chain.variations(&interval.start, Side::Right, work)?;
        let right = chain.variations(&interval.end, Side::Left, work)?;
        Ok(left.cmp(&right))
    }

    pub(super) fn visit_roots(
        &self,
        work: &mut Work<'_>,
        mut visit: impl FnMut(Sample<'_>, &mut Work<'_>) -> Result<bool, ModelError>,
    ) -> Result<bool, ModelError> {
        let derivative = self.derivative(work)?;
        let chain = Chain::new(self, derivative, work)?;
        let interval = Interval::unit();
        let mut pending = [const { None }; 3];
        let mut len = 0;
        chain.push(interval, &mut pending, &mut len, work)?;
        while len != 0 {
            work.step(1)?;
            len -= 1;
            let (interval, count) = pending[len].take().expect("pending root interval");
            if count == 1 {
                if visit(Sample::Root(self, &interval, Side::Point), work)?
                    || visit(Sample::Root(self, &interval, Side::Right), work)?
                {
                    return Ok(true);
                }
            } else {
                let (left, mid, right) = interval.split(work)?;
                if self.at(&mid, work)? == Equal
                    && (visit(Sample::Dyadic(&mid, Side::Point), work)?
                        || visit(Sample::Dyadic(&mid, Side::Right), work)?)
                {
                    return Ok(true);
                }
                chain.push(right, &mut pending, &mut len, work)?;
                chain.push(left, &mut pending, &mut len, work)?;
            }
        }
        Ok(false)
    }
}

fn uniform(signs: [Ordering; 4]) -> Option<Ordering> {
    if signs.contains(&Greater) && signs.contains(&Less) {
        None
    } else {
        Some(
            signs
                .into_iter()
                .find(|&sign| sign != Equal)
                .unwrap_or(Equal),
        )
    }
}

fn first_derivative_sign(
    polynomial: &Polynomial,
    side: Side,
    work: &mut Work<'_>,
    mut sign_at: impl FnMut(&Polynomial, &mut Work<'_>) -> Result<Ordering, ModelError>,
) -> Result<Ordering, ModelError> {
    let mut derivative = polynomial.clone();
    for order in 1..=polynomial.degree().unwrap_or(0) {
        derivative = derivative.derivative(work)?;
        let sign = sign_at(&derivative, work)?;
        if sign != Equal {
            return Ok(if side == Side::Left && order % 2 == 1 {
                sign.reverse()
            } else {
                sign
            });
        }
    }
    Ok(Equal)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Point,
    Right,
}

#[derive(Clone)]
pub(super) struct Time {
    numerator: Integer,
    exponent: usize,
}

pub(super) struct Interval {
    start: Time,
    end: Time,
}

impl Interval {
    fn unit() -> Self {
        let endpoint = |n| Time {
            numerator: Integer::word(n),
            exponent: 0,
        };
        Self {
            start: endpoint(0),
            end: endpoint(1),
        }
    }

    fn split(self, work: &mut Work<'_>) -> Result<(Self, Time, Self), ModelError> {
        let exponent = self.start.exponent + 1;
        let low = self.start.numerator.shl(1, work)?;
        let mid = low.add(&Integer::word(1), work)?;
        let high = self.end.numerator.shl(1, work)?;
        let midpoint = Time {
            numerator: mid,
            exponent,
        };
        let left = Self {
            start: Time {
                numerator: low,
                exponent,
            },
            end: midpoint.clone(),
        };
        let right = Self {
            start: midpoint.clone(),
            end: Time {
                numerator: high,
                exponent,
            },
        };
        Ok((left, midpoint, right))
    }
}

struct Chain<'a> {
    first: &'a Polynomial,
    tail: [Polynomial; 3],
}

impl<'a> Chain<'a> {
    fn new(
        first: &'a Polynomial,
        second: Polynomial,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let mut tail = [second, Polynomial::default(), Polynomial::default()];
        for i in 0..2 {
            if tail[i].degree().is_none_or(|degree| degree == 0) {
                break;
            }
            let dividend = if i == 0 { first } else { &tail[i - 1] };
            let mut next = dividend.clone().remainder(&tail[i], work)?;
            next.negate();
            tail[i + 1] = next;
        }
        Ok(Self { first, tail })
    }

    fn variations(
        &self,
        time: &Time,
        side: Side,
        work: &mut Work<'_>,
    ) -> Result<usize, ModelError> {
        let mut previous = Equal;
        let mut changes = 0;
        for polynomial in std::iter::once(self.first).chain(&self.tail) {
            let sign = polynomial.at_side(time, side, work)?;
            if sign != Equal {
                changes += usize::from(previous != Equal && previous != sign);
                previous = sign;
            }
        }
        Ok(changes)
    }

    fn push(
        &self,
        interval: Interval,
        pending: &mut [Option<(Interval, usize)>; 3],
        len: &mut usize,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let left = self.variations(&interval.start, Side::Right, work)?;
        let right = self.variations(&interval.end, Side::Left, work)?;
        let count = left - right;
        if count != 0 {
            pending[*len] = Some((interval, count));
            *len += 1;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Sample<'a> {
    Start,
    Dyadic(&'a Time, Side),
    Root(&'a Polynomial, &'a Interval, Side),
}

impl Sample<'_> {
    pub(super) fn sign(self, p: &Polynomial, work: &mut Work<'_>) -> Result<Ordering, ModelError> {
        match self {
            Self::Start => Ok(p
                .0
                .iter()
                .map(Integer::sign)
                .find(|&sign| sign != Equal)
                .unwrap_or(Equal)),
            Self::Dyadic(time, side) => p.at_side(time, side, work),
            Self::Root(root, interval, side) => {
                let sign = p.at_root(root, interval, work)?;
                if sign != Equal || side == Side::Point {
                    Ok(sign)
                } else {
                    first_derivative_sign(p, side, work, |p, work| p.at_root(root, interval, work))
                }
            }
        }
    }
}
