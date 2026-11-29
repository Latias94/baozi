pub(super) type Point = [f64; 3];

/// Translates and uniformly scales the box before constructing plane quadrics.
pub(super) struct Frame {
    origin: Point,
    scale: f64,
    extent: f64,
}

impl Frame {
    pub(super) fn new(min: Point, max: Point) -> Self {
        let scale = if difference(max, min).into_iter().all(f64::is_finite) {
            1.0
        } else {
            0.5
        };
        let origin = min.map(|value| value * scale);
        let extent = max_component(difference(max.map(|value| value * scale), origin));
        Self {
            origin,
            scale,
            extent: if extent == 0.0 { 1.0 } else { extent },
        }
    }

    pub(super) fn point(&self, point: Point) -> Point {
        difference(point.map(|value| value * self.scale), self.origin)
            .map(|value| value / self.extent)
    }
}

/// The ten upper-triangular coefficients of a symmetric homogeneous plane quadric.
#[derive(Clone, Copy, Default)]
pub(super) struct Quadric([f64; 10]);

impl Quadric {
    pub(super) fn plane(normal: Point, point: Point, weight: f64) -> Self {
        let [a, b, c] = normal;
        let d = -dot(normal, point);
        Self(
            [
                a * a,
                a * b,
                a * c,
                a * d,
                b * b,
                b * c,
                b * d,
                c * c,
                c * d,
                d * d,
            ]
            .map(|coefficient| coefficient * weight),
        )
    }

    pub(super) fn add(&mut self, other: Self) {
        for (out, value) in self.0.iter_mut().zip(other.0) {
            *out += value;
        }
    }

    pub(super) fn cost(self, [x, y, z]: Point) -> f64 {
        let [xx, xy, xz, xw, yy, yz, yw, zz, zw, ww] = self.0;
        (xx * x * x
            + yy * y * y
            + zz * z * z
            + ww
            + 2.0 * (xy * x * y + xz * x * z + xw * x + yz * y * z + yw * y + zw * z))
            .max(0.0)
    }
}

pub(super) fn triangle_normal(points: [Point; 3]) -> Option<Point> {
    // A different origin can recover an edge lost to rounding at a distant vertex.
    for origin in 0..3 {
        let a = points[origin];
        let b = points[(origin + 1) % 3];
        let c = points[(origin + 2) % 3];
        let normal = cross(scaled_difference(b, a)?, scaled_difference(c, a)?);
        let length_squared = dot(normal, normal);
        if length_squared > (16.0 * f64::EPSILON).powi(2) {
            return Some(normal.map(|value| value / length_squared.sqrt()));
        }
    }
    None
}

pub(super) fn boundary_normal(a: Point, b: Point, face_normal: Point) -> Option<Point> {
    let normal = cross(scaled_difference(b, a)?, face_normal);
    let length = dot(normal, normal).sqrt();
    (length > 0.0).then(|| normal.map(|value| value / length))
}

pub(super) fn distance_bound(a: Point, b: Point) -> f64 {
    let delta: Point =
        std::array::from_fn(|axis| add_bound(a[axis].max(b[axis]), -a[axis].min(b[axis])));
    if delta.iter().filter(|&&value| value != 0.0).count() <= 1 {
        return max_component(delta);
    }
    let squared = delta.into_iter().map(square_bound).fold(0.0, add_bound);
    let length = squared.sqrt();
    if squared < PRODUCT_RESIDUAL_FLOOR || length.mul_add(length, -squared) < 0.0 {
        length.next_up()
    } else {
        length
    }
}

pub(super) fn add_bound(a: f64, b: f64) -> f64 {
    let sum = a + b;
    let (large, small) = if a.abs() >= b.abs() { (a, b) } else { (b, a) };
    // FastTwoSum recovers the rounding direction, including for coordinate differences.
    if small > sum - large {
        sum.next_up()
    } else {
        sum
    }
}

// Below this magnitude a fused product residual can underflow. Round outwards there.
const PRODUCT_RESIDUAL_FLOOR: f64 = f64::MIN_POSITIVE / f64::EPSILON / f64::EPSILON;

fn square_bound(value: f64) -> f64 {
    let squared = value * value;
    if value != 0.0 && (squared < PRODUCT_RESIDUAL_FLOOR || value.mul_add(value, -squared) > 0.0) {
        squared.next_up()
    } else {
        squared
    }
}

pub(super) fn distance_squared(a: Point, b: Point) -> f64 {
    let delta = difference(a, b);
    dot(delta, delta)
}

pub(super) fn dot([ax, ay, az]: Point, [bx, by, bz]: Point) -> f64 {
    ax * bx + ay * by + az * bz
}

fn cross([ax, ay, az]: Point, [bx, by, bz]: Point) -> Point {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn difference([ax, ay, az]: Point, [bx, by, bz]: Point) -> Point {
    [ax - bx, ay - by, az - bz]
}

fn scaled_difference(a: Point, b: Point) -> Option<Point> {
    let mut delta = difference(a, b);
    if !delta.into_iter().all(f64::is_finite) {
        delta = difference(a.map(|value| value * 0.5), b.map(|value| value * 0.5));
    }
    let magnitude = max_component(delta);
    (magnitude > 0.0).then(|| delta.map(|value| value / magnitude))
}

fn max_component(vector: Point) -> f64 {
    vector.into_iter().map(f64::abs).fold(0.0, f64::max)
}
