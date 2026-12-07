use baozi_core::Vec3;

use super::{PreviewClipPlane, PreviewError};

#[derive(Clone, Copy)]
pub(super) struct ClipPlane {
    normal: [f64; 3],
    offset_m: f64,
    units: f64,
}

impl ClipPlane {
    pub(super) fn new(plane: PreviewClipPlane, units: f64) -> Result<Self, PreviewError> {
        if !units.is_finite() || units <= 0.0 {
            return Err(PreviewError::InvalidConfig(
                "clip plane requires a finite positive scene unit scale".into(),
            ));
        }
        Ok(Self {
            normal: plane.unit_normal()?,
            offset_m: plane.offset_m,
            units,
        })
    }

    fn distances(self, points: [[f64; 3]; 3]) -> [f64; 3] {
        let offset = self.offset_m / self.units;
        let dot = |point: [f64; 3]| {
            let [x, y, z] = self.normal;
            x * point[0] + y * point[1] + z * point[2]
        };
        let distances = points.map(|point| dot(point) - offset);
        if distances.into_iter().all(f64::is_finite) {
            return distances;
        }
        // A common positive divisor preserves the intersection ratios if the
        // ordinary dot product, offset conversion, or subtraction overflows.
        let scale = points
            .into_iter()
            .flatten()
            .map(f64::abs)
            .fold(1.0, f64::max);
        let offset = if offset.is_finite() {
            offset / scale
        } else {
            self.offset_m / (scale * self.units)
        };
        points.map(|point| dot(point.map(|value| value / scale)) - offset)
    }

    pub(super) fn triangles(self, points: [[f64; 3]; 3]) -> impl Iterator<Item = [Corner; 3]> {
        let distances = self.distances(points);
        let corners: [Corner; 3] = std::array::from_fn(|index| {
            let mut weights = [0.0; 3];
            weights[index] = 1.0;
            Corner {
                point: points[index],
                weights,
            }
        });
        let mut polygon = [corners[0]; 4];
        let mut count = 0_usize;
        for here in 0..3 {
            let next = (here + 1) % 3;
            let (a, b) = (distances[here], distances[next]);
            if a <= 0.0 {
                polygon[count] = corners[here];
                count += 1;
            }
            let crossing = if a < 0.0 && b > 0.0 {
                Some([here, next])
            } else if b < 0.0 && a > 0.0 {
                Some([next, here])
            } else {
                None
            };
            if let Some([inside, outside]) = crossing {
                // The same inside-to-outside direction computes shared edges identically.
                let (low, high) = (-distances[inside], distances[outside]);
                let scale = low.max(high);
                let (low, high) = (low / scale, high / scale);
                let sum = low + high;
                let mut weights = [0.0; 3];
                weights[inside] = high / sum;
                weights[outside] = low / sum;
                let [start, end] = if low <= high {
                    [inside, outside]
                } else {
                    [outside, inside]
                };
                polygon[count] = Corner {
                    point: std::array::from_fn(|axis| {
                        lerp(points[start][axis], points[end][axis], weights[end])
                    }),
                    weights,
                };
                count += 1;
            }
        }
        (2..count).map(move |index| [polygon[0], polygon[index - 1], polygon[index]])
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    let change = b - a;
    if change.is_finite() {
        change.mul_add(t, a)
    } else {
        a * (1.0 - t) + b * t
    }
}

#[derive(Clone, Copy)]
pub(super) struct Corner {
    pub(super) point: [f64; 3],
    weights: [f64; 3],
}

#[derive(Clone, Copy)]
pub(super) struct Barycentric([[f64; 3]; 3]);

impl Barycentric {
    pub(super) fn new(corners: [Corner; 3]) -> Self {
        Self(corners.map(|corner| corner.weights))
    }

    pub(super) fn wide<const N: usize>(self, rows: [[f64; N]; 3]) -> [[f64; N]; 3] {
        self.0.map(|[a, b, c]| {
            std::array::from_fn(|i| a * rows[0][i] + b * rows[1][i] + c * rows[2][i])
        })
    }

    pub(super) fn narrow<const N: usize>(self, rows: [[f32; N]; 3]) -> [[f32; N]; 3] {
        self.wide(rows.map(|row| row.map(f64::from)))
            .map(|row| row.map(|value| value as f32))
    }

    pub(super) fn directions(self, rows: [Vec3; 3]) -> [Vec3; 3] {
        self.narrow(rows.map(Vec3::to_array)).map(Vec3::from_array)
    }
}
