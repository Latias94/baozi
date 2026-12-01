use baozi_import::ImportError;

use crate::invalid;

use super::Edge;

// Relative residual budget matching f32 channel storage (scaled by value magnitude).
pub(super) const MAX_ERROR: f64 = 1e-6;

pub(super) struct Bezier {
    ticks: i128,
    seconds: f64,
    values: [f64; 2],
    weights: [f64; 2],
    handles: [f64; 2],
}

#[derive(Clone, Copy)]
pub(super) struct Sample {
    // Keep both fractions for intervals close to the end of a very long segment.
    u: f64,
    v: f64,
    dx: f64,
    dy: f64,
    pub(super) value: f64,
}

impl Bezier {
    pub(super) fn new(
        ticks: i128,
        seconds: f64,
        values: [f64; 2],
        weights: [f64; 2],
        slopes: [f64; 2],
    ) -> Result<Self, ImportError> {
        let [a, b] = weights;
        // The derivative's quadratic Bernstein controls are [a, 1-a-b, b].
        // Crossed handles can still be monotone if the derivative never goes negative.
        if 1.0 - a - b < -(a * b).sqrt() - 8.0 * f64::EPSILON {
            return Err(invalid("non-monotone FBX weighted tangent time"));
        }
        let handles = [slopes[0] * (seconds * a), slopes[1] * (seconds * b)];
        if !(values[1] - values[0]).is_finite() || !handles.into_iter().all(f64::is_finite) {
            return Err(invalid("non-finite FBX weighted tangent control point"));
        }
        Ok(Self {
            ticks,
            seconds,
            values,
            weights,
            handles,
        })
    }

    pub(super) fn sample(&self, elapsed: i128) -> Sample {
        let remaining = self.ticks - elapsed;
        let [a, b] = self.weights;
        let [u, v] = if elapsed <= remaining {
            let u = parameter(elapsed as f64 / self.ticks as f64, a, b);
            [u, 1.0 - u]
        } else {
            let v = parameter(remaining as f64 / self.ticks as f64, b, a);
            [1.0 - v, v]
        };
        let [first, last] = self.values;
        let [left, right] = self.handles;
        let delta = last - first;
        let adjustment = 3.0 * u * v * (v * left - u * right);
        let value = if u <= v {
            first + (u * u * (3.0 - 2.0 * u) * delta + adjustment)
        } else {
            last + (adjustment - v * v * (3.0 - 2.0 * v) * delta)
        };
        Sample {
            u,
            v,
            dx: derivative([a, 1.0 - a - b, b], u, v),
            dy: derivative([left, delta - left - right, right], u, v),
            value,
        }
    }

    pub(super) fn fit(&self, ticks: i128, [a, b]: [Sample; 2]) -> ([Edge; 2], bool) {
        let width = ticks as f64 / self.ticks as f64;
        let seconds = self.seconds * width;
        let delta = b.value - a.value;
        let secant = delta / seconds;
        let edges = [a, b].map(|sample| {
            let slope = sample.dy / (sample.dx * self.seconds);
            let slope = if sample.dx > 0.0 && fits_f32(slope) {
                slope
            } else if fits_f32(secant) {
                secant
            } else {
                0.0
            };
            Edge {
                value: sample.value,
                slope,
            }
        });

        // Restrict the original parametric curve to [a,b]. Compare Y(u) against
        // the fitted Hermite spline H(X(u)) with X normalized to this time span.
        let du = if a.u < 0.5 { b.u - a.u } else { a.v - b.v };
        let x = [0.0, a.dx * du / width, 1.0 - b.dx * du / width, 1.0];
        let y = [0.0, a.dy * du, delta - b.dy * du, delta];
        let d0 = edges[0].slope * seconds;
        let d1 = edges[1].slope * seconds;
        let hermite = [d0, 3.0 * delta - 2.0 * d0 - d1, d0 + d1 - 2.0 * delta];
        let scale = self.value_scale([a, b]);
        (edges, residual_within_tolerance(x, y, hermite, scale))
    }

    pub(super) fn value_scale(&self, [a, b]: [Sample; 2]) -> f64 {
        self.values[0]
            .abs()
            .max(self.values[1].abs())
            .max(a.value.abs())
            .max(b.value.abs())
            .max(1.0)
    }
}

fn fits_f32(value: f64) -> bool {
    value.abs() <= f64::from(f32::MAX)
}

// Return one third of the parametric derivative.
fn derivative([a, b, c]: [f64; 3], u: f64, v: f64) -> f64 {
    a * v * v + 2.0 * b * u * v + c * u * u
}

fn parameter(time: f64, left: f64, right: f64) -> f64 {
    if time == 0.0 {
        return 0.0;
    }
    let mut lower = 0.0;
    let mut upper = 1.0;
    let mut u = time;
    // Start with bracketed Newton steps, then bisect if a handle makes time nearly stationary.
    for iteration in 0..(12 + 80) {
        let v = 1.0 - u;
        let x = u * (3.0 * v * (v * left + u * (1.0 - right)) + u * u);
        let error = x - time;
        if error == 0.0 {
            break;
        }
        if error < 0.0 {
            lower = u;
        } else {
            upper = u;
        }
        let midpoint = f64::midpoint(lower, upper);
        let dx = 3.0 * derivative([left, 1.0 - left - right, right], u, v);
        let newton = u - error / dx;
        u = if iteration < 12 && lower < newton && newton < upper {
            newton
        } else if lower < midpoint && midpoint < upper {
            midpoint
        } else {
            break;
        };
    }
    u
}

fn residual_within_tolerance(x: [f64; 4], y: [f64; 4], [a, b, c]: [f64; 3], scale: f64) -> bool {
    const CHOOSE_3: [f64; 4] = [1., 3., 3., 1.];
    const CHOOSE_6: [f64; 7] = [1., 6., 15., 20., 15., 6., 1.];
    const CHOOSE_9: [f64; 10] = [1., 9., 36., 84., 126., 126., 84., 36., 9., 1.];

    // Binomial-weighted Bernstein products are ordinary convolutions. Multiplying
    // by CHOOSE_N elevates the degree so all terms have the same basis.
    let x = [x[0], 3.0 * x[1], 3.0 * x[2], x[3]];
    let y = [y[0], 3.0 * y[1], 3.0 * y[2], y[3]];
    let x2: [f64; 7] = product(x, x);
    let x3: [f64; 10] = product(x2, x);
    let x2: [f64; 10] = product(x2, CHOOSE_3);
    let x1: [f64; 10] = product(x, CHOOSE_6);
    let y: [f64; 10] = product(y, CHOOSE_6);
    let tolerance = MAX_ERROR * scale;
    // The Bézier convex hull bounds the residual everywhere, including between probes.
    (0..10).all(|i| (y[i] - a * x1[i] - b * x2[i] - c * x3[i]).abs() <= tolerance * CHOOSE_9[i])
}

fn product<const A: usize, const B: usize, const N: usize>(a: [f64; A], b: [f64; B]) -> [f64; N] {
    let mut result = [0.0; N];
    for (i, a) in a.into_iter().enumerate() {
        for (j, b) in b.into_iter().enumerate() {
            result[i + j] += a * b;
        }
    }
    result
}
