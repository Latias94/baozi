use crate::math::two_sum;

const MIN_PIVOT: f64 = 1e-9;
const PERMUTATIONS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

pub(super) fn positive_definite(inertia: [f64; 6]) -> bool {
    let [xx, yy, zz, xy, xz, yz] = inertia;
    if !inertia.into_iter().all(f64::is_finite) || xx <= 0.0 || yy <= 0.0 || zz <= 0.0 {
        return false;
    }
    let scale = xx.max(yy).max(zz);
    if [xy, xz, yz].into_iter().any(|value| value.abs() > scale) {
        return false;
    }

    let matrix = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
    // Order by descending diagonals, then by descending edge magnitudes. Signed
    // permutations preserve this key and the sign of the product of all three edges.
    let key = |[i, j, k]: [usize; 3]| {
        [
            matrix[i][i],
            matrix[j][j],
            matrix[k][k],
            matrix[i][j].abs(),
            matrix[i][k].abs(),
            matrix[j][k].abs(),
        ]
    };
    let mut tensor = PERMUTATIONS
        .map(key)
        .into_iter()
        .max_by(|a, b| a.partial_cmp(b).expect("finite inertia entries"))
        .expect("six axis permutations");
    if [xy, xz, yz].into_iter().all(|value| value != 0.0)
        && (xy.is_sign_negative() ^ xz.is_sign_negative() ^ yz.is_sign_negative())
    {
        tensor[5] = -tensor[5];
    }

    // For leading minors m1, m2, m3, the normalized pivots are m1, m2/m1,
    // and m3/m2. The first is one. Cross-multiply the remaining strict
    // inequalities so the decisions do not depend on rounded division or square roots.
    positive_minor(tensor, scale, |[a, b, _, u, _, _], s| {
        [[a, b, 1.0, 1.0], [-u, u, 1.0, 1.0], [-MIN_PIVOT, s, a, 1.0]]
    }) && positive_minor(tensor, scale, |[a, b, c, u, v, w], s| {
        [
            [a, b, c, 1.0],
            [2.0, u, v, w],
            [-a, w, w, 1.0],
            [-b, v, v, 1.0],
            [-c, u, u, 1.0],
            [-MIN_PIVOT, s, a, b],
            [MIN_PIVOT, s, u, u],
        ]
    })
}

fn positive_minor<const N: usize>(
    tensor: [f64; 6],
    scale: f64,
    terms: impl Fn([f64; 6], f64) -> [[f64; 4]; N],
) -> bool {
    let products = terms(tensor.map(|value| value / scale), 1.0)
        .map(|factors| factors.into_iter().product::<f64>());
    let estimate: f64 = products.iter().sum();
    let magnitude: f64 = products.into_iter().map(f64::abs).sum();
    // Includes error from normalizing each entry, multiplying up to four factors,
    // and summing up to seven terms. Allow for underflow in the approximate path.
    if estimate.abs() > 64.0 * f64::EPSILON * magnitude + f64::MIN_POSITIVE {
        return estimate > 0.0;
    }

    // Binary scaling retains the original significands. Include the original
    // largest diagonal in the exact inequalities instead of rounding entry/scale.
    let binary_scale =
        f64::from_bits(scale.to_bits() & f64::INFINITY.to_bits()).max(f64::MIN_POSITIVE);
    let scaled = tensor.map(|value| value / binary_scale);
    if tensor
        .into_iter()
        .zip(scaled)
        .all(|(original, value)| original == 0.0 || value.abs() >= 1e-40)
    {
        expansion_positive(terms(scaled, scale / binary_scale))
    } else {
        // Very widely separated exponents can underflow even the residuals of
        // expansion products. Compare their exact dyadic significands instead.
        dyadic_positive(terms(tensor, scale))
    }
}

fn expansion_positive<const N: usize>(terms: [[f64; 4]; N]) -> bool {
    // Each product has up to eight components; there are at most seven products.
    // The binary-scaled factors are bounded above by two and below by 1e-40
    // when nonzero, so products and their exact residuals are in range.
    let mut expansion = [0.0; 56];
    let mut count = 0;
    for [a, b, c, d] in terms {
        let mut product = [0.0; 8];
        product[0] = a;
        let mut len = 1;
        for factor in [b, c, d] {
            for index in (0..len).rev() {
                let term = product[index];
                let high = term * factor;
                product[2 * index] = term.mul_add(factor, -high);
                product[2 * index + 1] = high;
            }
            len *= 2;
        }
        for mut carry in product.into_iter().filter(|value| *value != 0.0) {
            // Grow a nonoverlapping expansion, keeping each nonzero addition residual.
            let mut kept = 0;
            for index in 0..count {
                let (sum, residual) = two_sum(carry, expansion[index]);
                if residual != 0.0 {
                    expansion[kept] = residual;
                    kept += 1;
                }
                carry = sum;
            }
            if carry != 0.0 {
                expansion[kept] = carry;
                kept += 1;
            }
            count = kept;
        }
    }
    count != 0 && expansion[count - 1] > 0.0
}

// A product of four finite binary64 values has at most 212 significand bits
// and an exponent in -4296..=3884. 132 limbs cover the full exponent range
// including carries from the sum of seven products.
const MIN_EXPONENT: i32 = -4296;
const LIMBS: usize = 132;

fn dyadic_positive<const N: usize>(terms: [[f64; 4]; N]) -> bool {
    let mut sums = [[0_u64; LIMBS]; 2];
    for factors in terms {
        if factors.contains(&0.0) {
            continue;
        }
        let mut negative = false;
        let mut exponent = 0;
        let mut words = [1_u64, 0, 0, 0];
        for value in factors {
            let bits = value.to_bits();
            let encoded = ((bits >> 52) & 0x7ff) as i32;
            let mantissa = (bits & ((1 << 52) - 1)) | (u64::from(encoded != 0) << 52);
            exponent += encoded.max(1) - 1075;
            negative ^= value.is_sign_negative();
            let mut carry = 0;
            for word in &mut words {
                let product = u128::from(*word) * u128::from(mantissa) + carry;
                *word = product as u64;
                carry = product >> 64;
            }
        }
        let sum = &mut sums[usize::from(negative)];
        let shift = (exponent - MIN_EXPONENT) as usize;
        let offset = shift % 64;
        for (index, word) in words.into_iter().enumerate() {
            let limb = shift / 64 + index;
            add_word(sum, limb, word << offset);
            if offset != 0 {
                add_word(sum, limb + 1, word >> (64 - offset));
            }
        }
    }
    sums[0].iter().rev().gt(sums[1].iter().rev())
}

fn add_word(sum: &mut [u64; LIMBS], mut index: usize, mut word: u64) {
    while word != 0 {
        let (value, carry) = sum[index].overflowing_add(word);
        sum[index] = value;
        word = u64::from(carry);
        index += 1;
    }
}
