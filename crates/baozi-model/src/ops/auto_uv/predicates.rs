/// Signed double area for projected geometry and f32 UVs promoted to pixels.
pub(crate) fn orient_robust(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    if a == b || b == c || c == a {
        return 0.0;
    }
    let [x, y] = delta(a, b);
    let [u, v] = delta(a, c);
    let left = x * v;
    let right = y * u;
    let det = left - right;
    let permanent = left.abs() + right.abs();
    if det.abs() > permanent * (8.0 * f64::EPSILON)
        || !left.is_finite()
        || !right.is_finite()
        || (x == 0.0 || v == 0.0) && (y == 0.0 || u == 0.0)
    {
        return det;
    }
    exact_orientation(a, b, c).value()
}

pub(super) fn delta(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [b[0] - a[0], b[1] - a[1]]
}

pub(super) fn exact_orientation(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Expansion<16> {
    let [x, y] = std::array::from_fn(|i| two_sum(b[i], -a[i]));
    let [u, v] = std::array::from_fn(|i| two_sum(c[i], -a[i]));
    let mut det = Expansion::new();
    for (lhs, rhs, sign) in [(x, v, 1.0), (y, u, -1.0)] {
        for l in lhs {
            for r in rhs {
                det.add_product(sign * l, r);
            }
        }
    }
    det
}

fn two_sum(lhs: f64, rhs: f64) -> [f64; 2] {
    let sum = lhs + rhs;
    let rounded_rhs = sum - lhs;
    [(lhs - (sum - rounded_rhs)) + (rhs - rounded_rhs), sum]
}

/// A sum stored as nonoverlapping components, smallest first.
pub(super) struct Expansion<const N: usize> {
    components: [f64; N],
    len: usize,
}

impl<const N: usize> Expansion<N> {
    pub(super) fn new() -> Self {
        Self {
            components: [0.0; N],
            len: 0,
        }
    }

    pub(super) fn add(&mut self, mut carry: f64) {
        if carry == 0.0 {
            return;
        }
        let mut len = 0;
        for i in 0..self.len {
            let [tail, sum] = two_sum(carry, self.components[i]);
            carry = sum;
            if tail != 0.0 {
                self.components[len] = tail;
                len += 1;
            }
        }
        if carry != 0.0 {
            self.components[len] = carry;
            len += 1;
        }
        self.len = len;
    }

    pub(super) fn add_product(&mut self, a: f64, b: f64) {
        if a != 0.0 && b != 0.0 {
            let product = a * b;
            self.add(a.mul_add(b, -product));
            self.add(product);
        }
    }

    pub(super) fn components(&self) -> &[f64] {
        &self.components[..self.len]
    }

    pub(super) fn value(&self) -> f64 {
        self.components().iter().sum()
    }

    pub(super) fn sign(&self) -> f64 {
        self.components().last().copied().unwrap_or(0.0)
    }
}
