//! Surface area and signed volume over face cycles indexed by exact position weld keys.
//!
//! The parent uses the same weld IDs for edge incidence and non-manifold vertex-link checks.
//! Watertightness does not imply consistent winding or a meaningful signed volume.

use baozi_core::{CancellationToken, Mat4};

use crate::{EvalError, checkpoint};

pub(super) type Point = [f64; 3];

#[derive(Default)]
pub(super) struct Sum {
    total: f64,
    correction: f64,
}

impl Sum {
    pub(super) fn add(&mut self, value: f64) -> Result<(), EvalError> {
        // Compensate for rounding loss when small contributions follow a large running sum.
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

    pub(super) fn triangle(
        &mut self,
        b: Point,
        c: Point,
        transform: Mat4,
    ) -> Result<(), EvalError> {
        // Form local edges first so a large placement translation cannot erase small faces.
        let ab = transform.transform_vector3_f64(subtract(b, self.origin));
        let ac = transform.transform_vector3_f64(subtract(c, self.origin));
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
    components: Vec<(usize, u8)>,
    face_volume: Vec<(usize, Point)>,
}

impl Measurements {
    pub(super) fn push_vertex(&mut self) -> Result<(), EvalError> {
        self.components.try_reserve(1)?;
        self.components.push((self.components.len(), 0));
        Ok(())
    }

    pub(super) fn add_face(
        &mut self,
        face: Face,
        vertices: &[usize],
        cancellation: Option<&CancellationToken>,
    ) -> Result<bool, EvalError> {
        let normal = face.vector_area.map(|sum| sum.total());
        // Signed fan contributions cancel overlap on concave planar cycles. For a
        // nonplanar face, measure the area of its first-corner fan triangles.
        let double_area = if face.planar {
            length(normal)
        } else {
            face.fan_area.total()
        };
        self.double_area.add(double_area)?;
        if double_area == 0.0 {
            return Ok(false);
        }
        let vertex = vertices[0];
        for (index, &other) in vertices[1..].iter().enumerate() {
            checkpoint(cancellation, index)?;
            self.join(vertex, other);
        }
        self.face_volume.try_reserve(1)?;
        self.face_volume.push((vertex, normal));
        Ok(true)
    }

    fn root(&mut self, mut vertex: usize) -> usize {
        while self.components[vertex].0 != vertex {
            let parent = self.components[vertex].0;
            self.components[vertex].0 = self.components[parent].0;
            vertex = self.components[vertex].0;
        }
        vertex
    }

    fn join(&mut self, left: usize, right: usize) {
        let mut left = self.root(left);
        let mut right = self.root(right);
        if left == right {
            return;
        }
        if self.components[left].1 < self.components[right].1 {
            std::mem::swap(&mut left, &mut right);
        }
        self.components[right].0 = left;
        self.components[left].1 += u8::from(self.components[left].1 == self.components[right].1);
    }

    pub(super) fn finish(
        mut self,
        points: &[Point],
        transform: Mat4,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(f64, f64), EvalError> {
        let mut sixfold_volume = Sum::default();
        for (index, (vertex, normal)) in std::mem::take(&mut self.face_volume)
            .into_iter()
            .enumerate()
        {
            checkpoint(cancellation, index)?;
            // A common local origin per welded component reduces cancellation in the
            // signed tetrahedral sum. The origin is arbitrary on a closed, oriented shell.
            let reference = self.root(vertex);
            let relative =
                transform.transform_vector3_f64(subtract(points[vertex], points[reference]));
            sixfold_volume.add(dot(relative, normal))?;
        }
        Ok((self.double_area.total() * 0.5, sixfold_volume.total() / 6.0))
    }
}

fn subtract(left: Point, right: Point) -> Point {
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
