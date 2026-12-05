use std::cmp::Ordering;

use crate::math::{Vec3D, sub};

const TERMS: [([usize; 3], bool); 6] = [
    ([0, 1, 2], false),
    ([1, 2, 0], false),
    ([2, 0, 1], false),
    ([0, 2, 1], true),
    ([1, 0, 2], true),
    ([2, 1, 0], true),
];

pub(super) fn orient3([a, b, c]: [Vec3D; 3], point: Vec3D) -> Ordering {
    determinant([b, c, point], [a; 3])
}

pub(super) fn orient2([a, b, c]: [Vec3D; 3], dropped_axis: usize) -> Ordering {
    let mut axis = [0.0; 3];
    axis[dropped_axis] = 1.0;
    determinant([b, c, axis], [a, a, [0.0; 3]])
}

// Sign of the determinant of three vector differences. The filter follows the
// usual orient3d error bound with extra slack. It runs only where every nonzero
// term and intermediate product is in the normal floating-point range.
pub(super) fn determinant(end: [Vec3D; 3], start: [Vec3D; 3]) -> Ordering {
    let [a, b, c] = std::array::from_fn(|row| sub(end[row], start[row]));
    if [a, b, c]
        .into_iter()
        .flatten()
        .all(|v| v == 0.0 || (1e-90..=1e90).contains(&v.abs()))
    {
        let mut value = 0.0;
        let mut magnitude = 0.0;
        for ([i, j, k], negative) in TERMS {
            let term = a[i] * b[j] * c[k];
            value += if negative { -term } else { term };
            magnitude += term.abs();
        }
        if magnitude == 0.0 || value.abs() > 16.0 * f64::EPSILON * magnitude {
            return value
                .partial_cmp(&0.0)
                .expect("filtered determinant is finite");
        }
    }
    exact_determinant(end, start)
}

// Expand each determinant term as (a - a0)(b - b0)(c - c0). Finite binary64
// values are exact signed integers times powers of two. A product of three
// needs at most 159 mantissa bits, and has a base exponent in -3222..=2913.
// 100 limbs cover that entire range, including carry from adding 48 terms.
const MIN_EXPONENT: i32 = -3222;
const LIMBS: usize = 100;

fn exact_determinant(end: [Vec3D; 3], start: [Vec3D; 3]) -> Ordering {
    let mut positive = [0; LIMBS];
    let mut negative = [0; LIMBS];
    for (columns, subtract) in TERMS {
        let [i, j, k] = columns;
        if (0..3).any(|row| end[row][columns[row]] == start[row][columns[row]]) {
            continue;
        }
        for a in difference(end[0][i], start[0][i]) {
            for b in difference(end[1][j], start[1][j]) {
                for c in difference(end[2][k], start[2][k]) {
                    if a.mantissa == 0 || b.mantissa == 0 || c.mantissa == 0 {
                        continue;
                    }
                    let target = if a.negative ^ b.negative ^ c.negative ^ subtract {
                        &mut negative
                    } else {
                        &mut positive
                    };
                    let shift = (a.exponent + b.exponent + c.exponent - MIN_EXPONENT) as usize;
                    add_product(target, shift, a.mantissa, b.mantissa, c.mantissa);
                }
            }
        }
    }
    positive.iter().rev().cmp(negative.iter().rev())
}

#[derive(Clone, Copy)]
struct Dyadic {
    mantissa: u64,
    exponent: i32,
    negative: bool,
}

impl Dyadic {
    fn new(value: f64) -> Self {
        let bits = value.to_bits();
        let encoded_exponent = ((bits >> 52) & 0x7ff) as i32;
        let fraction = bits & ((1 << 52) - 1);
        Self {
            mantissa: fraction | (u64::from(encoded_exponent != 0) << 52),
            exponent: encoded_exponent.max(1) - 1075,
            negative: value.is_sign_negative(),
        }
    }
}

fn difference(end: f64, start: f64) -> [Dyadic; 2] {
    [Dyadic::new(end), Dyadic::new(-start)]
}

fn add_product(sum: &mut [u64; LIMBS], shift: usize, a: u64, b: u64, c: u64) {
    let ab = u128::from(a) * u128::from(b);
    let low = u128::from(ab as u64) * u128::from(c);
    let high = (ab >> 64) * u128::from(c) + (low >> 64);
    let words = [low as u64, high as u64, (high >> 64) as u64];
    let offset = shift % u64::BITS as usize;
    for (index, word) in words.into_iter().enumerate() {
        let limb = shift / u64::BITS as usize + index;
        add_word(sum, limb, word << offset);
        if offset != 0 {
            add_word(sum, limb + 1, word >> (u64::BITS as usize - offset));
        }
    }
}

fn add_word(sum: &mut [u64; LIMBS], mut index: usize, mut word: u64) {
    while word != 0 {
        let (value, carry) = sum[index].overflowing_add(word);
        sum[index] = value;
        word = u64::from(carry);
        index += 1;
    }
}
