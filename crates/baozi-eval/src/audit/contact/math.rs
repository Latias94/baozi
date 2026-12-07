pub(super) type Point = [f64; 3];

pub(super) fn sub(lhs: Point, rhs: Point) -> Point {
    std::array::from_fn(|axis| lhs[axis] - rhs[axis])
}

pub(super) fn scale(vector: Point, factor: f64) -> Point {
    vector.map(|value| value * factor)
}

pub(super) fn add_scaled(start: Point, direction: Point, time: f64) -> Point {
    std::array::from_fn(|axis| direction[axis].mul_add(time, start[axis]))
}

pub(super) fn midpoint(lhs: Point, rhs: Point) -> Point {
    std::array::from_fn(|axis| lhs[axis].midpoint(rhs[axis]))
}

pub(super) fn dot(lhs: Point, rhs: Point) -> f64 {
    lhs[0].mul_add(rhs[0], lhs[1].mul_add(rhs[1], lhs[2] * rhs[2]))
}

pub(super) fn cross(lhs: Point, rhs: Point) -> Point {
    let difference = |a: f64, b: f64, c: f64, d: f64| {
        let rounded = c * d;
        a.mul_add(b, -rounded) - c.mul_add(d, -rounded)
    };
    [
        difference(lhs[1], rhs[2], lhs[2], rhs[1]),
        difference(lhs[2], rhs[0], lhs[0], rhs[2]),
        difference(lhs[0], rhs[1], lhs[1], rhs[0]),
    ]
}

pub(super) fn norm(point: Point) -> f64 {
    point[0].hypot(point[1]).hypot(point[2])
}

pub(super) fn max_abs(point: Point) -> f64 {
    point.into_iter().map(f64::abs).fold(0.0, f64::max)
}

pub(super) fn normalize(vector: Point) -> Option<Point> {
    let largest = max_abs(vector);
    if largest == 0.0 || !largest.is_finite() {
        return None;
    }
    let scaled = vector.map(|value| value / largest);
    Some(scale(scaled, norm(scaled).recip()))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Bounds {
    pub(super) min: Point,
    pub(super) max: Point,
}

impl Bounds {
    pub(super) fn of(points: impl IntoIterator<Item = Point>) -> Self {
        let mut bounds = Self {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        };
        for point in points {
            bounds = bounds.union(Self {
                min: point,
                max: point,
            });
        }
        bounds
    }

    pub(super) fn union(self, rhs: Self) -> Self {
        Self {
            min: std::array::from_fn(|axis| self.min[axis].min(rhs.min[axis])),
            max: std::array::from_fn(|axis| self.max[axis].max(rhs.max[axis])),
        }
    }

    pub(super) fn overlaps(self, rhs: Self) -> bool {
        (0..3).all(|axis| self.min[axis] <= rhs.max[axis] && rhs.min[axis] <= self.max[axis])
    }

    pub(super) fn contains(self, rhs: Self) -> bool {
        (0..3).all(|axis| self.min[axis] <= rhs.min[axis] && rhs.max[axis] <= self.max[axis])
    }

    pub(super) fn contains_point(self, point: Point) -> bool {
        self.contains(Self {
            min: point,
            max: point,
        })
    }

    pub(super) fn has_volume(self) -> bool {
        (0..3).all(|axis| self.min[axis] < self.max[axis])
    }

    pub(super) fn distance_lower(self, rhs: Self) -> f64 {
        let [dx, dy, dz] = std::array::from_fn(|axis| {
            (self.min[axis] - rhs.max[axis])
                .max(rhs.min[axis] - self.max[axis])
                .next_down()
                .max(0.0)
        });
        dx.hypot(dy)
            .next_down()
            .max(0.0)
            .hypot(dz)
            .next_down()
            .max(0.0)
    }

    pub(super) fn separation_depth(self, rhs: Self) -> f64 {
        (0..3)
            .map(|axis| (self.max[axis] - rhs.min[axis]).min(rhs.max[axis] - self.min[axis]))
            .fold(f64::INFINITY, f64::min)
    }

    pub(super) fn center(self) -> Point {
        midpoint(self.min, self.max)
    }

    pub(super) fn error_bound(self) -> f64 {
        32.0 * f64::EPSILON * self.max_abs_coord()
    }

    pub(super) fn max_abs_coord(self) -> f64 {
        max_abs(self.min).max(max_abs(self.max))
    }
}
