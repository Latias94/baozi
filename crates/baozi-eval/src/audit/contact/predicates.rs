//! Filtered orientation for binary64 inputs.
//!
//! The filters use Shewchuk's first-stage error bounds. The exact stage expands coordinate
//! differences and accumulates their products with error-free sums and fused multiplication.
//! Bounding the exponents of the difference terms prevents intermediate over- and underflow.

const EPSILON: f64 = f64::EPSILON / 2.0;
const ORIENT_2D_ERROR: f64 = (3.0 + 16.0 * EPSILON) * EPSILON;
const ORIENT_3D_ERROR: f64 = (7.0 + 56.0 * EPSILON) * EPSILON;
const MIN: f64 = f64::from_bits(((1023 - 280) as u64) << 52);
const MAX: f64 = f64::from_bits(((1023 + 280) as u64) << 52);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Indeterminate;

fn in_range(value: f64) -> bool {
    value == 0.0 || (MIN..=MAX).contains(&value.abs())
}

pub(super) fn orient2d(
    first: [f64; 2],
    second: [f64; 2],
    origin: [f64; 2],
) -> Result<f64, Indeterminate> {
    let [ax, ay] = std::array::from_fn(|axis| first[axis] - origin[axis]);
    let [bx, by] = std::array::from_fn(|axis| second[axis] - origin[axis]);
    let left = ax * by;
    let right = ay * bx;
    let determinant = left - right;
    let permanent = left.abs() + right.abs();
    if ![ax, ay, bx, by].into_iter().all(in_range) {
        return Err(Indeterminate);
    }
    if permanent == 0.0 || determinant.abs() > ORIENT_2D_ERROR * permanent {
        return Ok(determinant);
    }
    let [ax, ay] = differences(first, origin)?;
    let [bx, by] = differences(second, origin)?;
    let mut expansion = Expansion::<16>::new();
    for (lhs, rhs, sign) in [(ax, by, 1.0), (ay, bx, -1.0)] {
        for x_term in lhs {
            for y_term in rhs {
                expansion.add_product(sign * x_term, y_term);
            }
        }
    }
    Ok(expansion.value())
}

pub(super) fn orient3d(
    first: [f64; 3],
    second: [f64; 3],
    third: [f64; 3],
    origin: [f64; 3],
) -> Result<f64, Indeterminate> {
    let lhs: [f64; 3] = std::array::from_fn(|axis| first[axis] - origin[axis]);
    let rhs: [f64; 3] = std::array::from_fn(|axis| second[axis] - origin[axis]);
    let depth: [f64; 3] = std::array::from_fn(|axis| third[axis] - origin[axis]);
    if !lhs.into_iter().chain(rhs).chain(depth).all(in_range) {
        return Err(Indeterminate);
    }
    let mut determinant = 0.0;
    let mut permanent = 0.0;
    for [xx, yy, zz] in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        let left = lhs[yy] * rhs[zz];
        let right = lhs[zz] * rhs[yy];
        determinant += (left - right) * depth[xx];
        permanent += (left.abs() + right.abs()) * depth[xx].abs();
    }
    if permanent == 0.0 || determinant.abs() > ORIENT_3D_ERROR * permanent {
        return Ok(determinant);
    }
    let mut expansion = Expansion::<192>::new();
    accumulate_determinant(first, second, third, origin, &mut expansion)?;
    Ok(expansion.value())
}

/// The supported difference exponents bound the least product bit to -996. Even a
/// usize-sized number of terms cannot raise the largest bit above 910. An expansion
/// has non-overlapping components, so one slot per bit is sufficient for the full sum.
pub(super) struct ExactVolume(Expansion<2048>);

impl ExactVolume {
    pub(super) fn new() -> Self {
        Self(Expansion::new())
    }

    pub(super) fn add(
        &mut self,
        [a, b, c]: [[f64; 3]; 3],
        origin: [f64; 3],
    ) -> Result<(), Indeterminate> {
        accumulate_determinant(a, b, c, origin, &mut self.0)
    }

    pub(super) fn sign(&self) -> f64 {
        self.0.terms[..self.0.len]
            .last()
            .map_or(0.0, |last| last.signum())
    }
}

fn accumulate_determinant<const N: usize>(
    first: [f64; 3],
    second: [f64; 3],
    third: [f64; 3],
    origin: [f64; 3],
    expansion: &mut Expansion<N>,
) -> Result<(), Indeterminate> {
    let lhs = differences(first, origin)?;
    let rhs = differences(second, origin)?;
    let depth = differences(third, origin)?;
    for [xx, yy, zz] in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        for (lhs, rhs, sign) in [(lhs[yy], rhs[zz], 1.0), (lhs[zz], rhs[yy], -1.0)] {
            for x_term in lhs {
                for y_term in rhs {
                    let [lo, hi] = product(sign * x_term, y_term);
                    for z_term in depth[xx] {
                        expansion.add_product(lo, z_term);
                        expansion.add_product(hi, z_term);
                    }
                }
            }
        }
    }
    Ok(())
}

fn differences<const N: usize>(
    first: [f64; N],
    second: [f64; N],
) -> Result<[[f64; 2]; N], Indeterminate> {
    let terms = std::array::from_fn(|axis| sum(first[axis], -second[axis]));
    if terms.into_iter().flatten().all(in_range) {
        Ok(terms)
    } else {
        Err(Indeterminate)
    }
}

pub(super) fn sum(lhs: f64, rhs: f64) -> [f64; 2] {
    let rounded = lhs + rhs;
    let virtual_rhs = rounded - lhs;
    [
        (lhs - (rounded - virtual_rhs)) + (rhs - virtual_rhs),
        rounded,
    ]
}

fn product(lhs: f64, rhs: f64) -> [f64; 2] {
    let rounded = lhs * rhs;
    [lhs.mul_add(rhs, -rounded), rounded]
}

struct Expansion<const N: usize> {
    terms: [f64; N],
    len: usize,
}

impl<const N: usize> Expansion<N> {
    fn new() -> Self {
        Self {
            terms: [0.0; N],
            len: 0,
        }
    }

    fn add(&mut self, mut carry: f64) {
        if carry == 0.0 {
            return;
        }
        let mut output = 0;
        for index in 0..self.len {
            let [tail, rounded] = sum(carry, self.terms[index]);
            carry = rounded;
            if tail != 0.0 {
                self.terms[output] = tail;
                output += 1;
            }
        }
        if carry != 0.0 {
            self.terms[output] = carry;
            output += 1;
        }
        self.len = output;
    }

    fn add_product(&mut self, lhs: f64, rhs: f64) {
        let [lo, hi] = product(lhs, rhs);
        self.add(lo);
        self.add(hi);
    }

    fn value(&self) -> f64 {
        self.terms[..self.len].iter().sum()
    }
}

#[cfg(test)]
mod tests {
    use super::{Indeterminate, orient2d, orient3d};

    #[test]
    fn nearly_parallel_integer_edges_have_an_exact_nonzero_sign() {
        let step = (1_u64 << 16) as f64;
        let n = (1_u64 << 27) as f64;
        let first = [step * n, step * (n + 1.0)];
        let second = [step * (n + 1.0), step * (n + 2.0)];
        assert_eq!(first[0] * second[1] - first[1] * second[0], 0.0);
        let expected = -(1_i64 << 32) as f64;
        assert_eq!(orient2d(first, second, [0.0; 2]), Ok(expected));
        assert_eq!(orient2d(second, first, [0.0; 2]), Ok(-expected));
        assert_eq!(
            orient3d(
                [first[0], first[1], 0.0],
                [second[0], second[1], 0.0],
                [0.0, 0.0, 1.0],
                [0.0; 3],
            ),
            Ok(expected)
        );
    }

    #[test]
    fn tails_of_coordinate_subtractions_recover_information() {
        let scale = (1_u64 << 54) as f64;
        let origin = [-scale, -scale];
        let right = [1.0, 0.0];
        let left = [0.0, 1.0];
        assert_eq!(right[0] - origin[0], left[0] - origin[0]);
        assert_eq!(orient2d(right, left, origin), Ok(2.0 * scale));
        assert_eq!(
            orient3d(
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 2.0],
                [-scale, -scale, 0.0]
            ),
            Ok(4.0 * scale)
        );
        assert_eq!(
            orient2d([f64::MAX, 0.0], [0.0, 1.0], [-f64::MAX, 0.0]),
            Err(Indeterminate)
        );
        assert_eq!(orient2d(left, left, origin), Ok(0.0));
    }
}
