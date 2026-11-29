use crate::EvalError;

pub(super) type Point = [f64; 3];

#[derive(Default)]
pub(super) struct Sum {
    total: f64,
    correction: f64,
}

impl Sum {
    pub(super) fn add(&mut self, value: f64) -> Result<(), EvalError> {
        let corrected = value - self.correction;
        let total = self.total + corrected;
        if !total.is_finite() {
            return Err(EvalError::NonFinite("mesh quality measurement"));
        }
        self.correction = (total - self.total) - corrected;
        self.total = total;
        Ok(())
    }

    pub(super) fn total(&self) -> f64 {
        self.total
    }
}

pub(super) struct Face {
    origin: Point,
    normal: Option<Point>,
    vector_area: [Sum; 3],
    fan_area: Sum,
    planar: bool,
}

impl Face {
    pub(super) fn new(origin: Point) -> Self {
        Self {
            origin,
            normal: None,
            vector_area: Default::default(),
            fan_area: Sum::default(),
            planar: true,
        }
    }

    pub(super) fn triangle(&mut self, b: Point, c: Point) -> Result<(), EvalError> {
        let ab = subtract(b, self.origin);
        let ac = subtract(c, self.origin);
        let cross = cross(ab, ac);
        let double_area = length(cross);
        if double_area == 0.0 {
            return Ok(());
        }
        self.fan_area.add(double_area)?;
        if let Some(normal) = self.normal {
            self.planar &= in_plane(normal, ab) && in_plane(normal, ac);
        } else {
            self.normal = Some(cross.map(|component| component / double_area));
        }
        for (sum, component) in self.vector_area.iter_mut().zip(cross) {
            sum.add(component)?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Measurements {
    double_area: Sum,
    sixfold_volume: Sum,
}

impl Measurements {
    pub(super) fn add_face(&mut self, face: Face) -> Result<bool, EvalError> {
        let normal = face.vector_area.map(|sum| sum.total());
        let double_area = if face.planar {
            length(normal)
        } else {
            face.fan_area.total()
        };
        self.double_area.add(double_area)?;
        self.sixfold_volume.add(dot(face.origin, normal))?;
        Ok(double_area > 0.0)
    }

    pub(super) fn finish(self) -> (f64, f64) {
        (
            self.double_area.total() * 0.5,
            self.sixfold_volume.total() / 6.0,
        )
    }
}

pub(super) fn subtract(left: Point, right: Point) -> Point {
    [left[0] - right[0], left[1] - right[1], left[2] - right[2]]
}

fn cross([ax, ay, az]: Point, [bx, by, bz]: Point) -> Point {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn dot([ax, ay, az]: Point, [bx, by, bz]: Point) -> f64 {
    ax * bx + ay * by + az * bz
}

fn length([x, y, z]: Point) -> f64 {
    x.hypot(y).hypot(z)
}

fn in_plane(normal: Point, edge: Point) -> bool {
    dot(normal, edge).abs() <= length(edge) * (64.0 * f64::EPSILON)
}
