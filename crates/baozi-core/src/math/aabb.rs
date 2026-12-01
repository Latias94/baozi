use super::vec::Vec3;

/// An axis-aligned bounding box with minimum and maximum corners.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "bytemuck", derive(bytemuck::Pod, bytemuck::Zeroable))]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Aabb {
    /// Component-wise lower corner.
    pub min: Vec3,
    /// Component-wise upper corner.
    pub max: Vec3,
}

impl Aabb {
    /// Stores the corners as supplied. Use [`Self::is_valid`] to check them.
    pub const fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    /// Checks that both corners are finite and each minimum is at most its maximum.
    pub fn is_valid(self) -> bool {
        self.min.is_finite()
            && self.max.is_finite()
            && self
                .min
                .to_array()
                .into_iter()
                .zip(self.max.to_array())
                .all(|(min, max)| min <= max)
    }

    /// Returns the smallest box containing two valid boxes.
    pub fn union(self, other: Self) -> Self {
        let [min, max] = <[[f32; 3]; 2]>::from(self);
        let [other_min, other_max] = <[[f32; 3]; 2]>::from(other);
        Self::new(
            std::array::from_fn(|axis| min[axis].min(other_min[axis])).into(),
            std::array::from_fn(|axis| max[axis].max(other_max[axis])).into(),
        )
    }

    /// Extends a valid box to include one finite point.
    pub fn extend_point(self, point: Vec3) -> Self {
        self.union(Self::new(point, point))
    }

    /// Encloses the points, returning `None` for an empty input or any non-finite point.
    pub fn from_points(points: impl IntoIterator<Item = Vec3>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        if !first.is_finite() {
            return None;
        }
        points.try_fold(Self::new(first, first), |bounds, point| {
            point.is_finite().then(|| bounds.extend_point(point))
        })
    }

    /// Returns the midpoint between the corners along each axis.
    pub fn center(self) -> Vec3 {
        Vec3::new(
            self.min.x.midpoint(self.max.x),
            self.min.y.midpoint(self.max.y),
            self.min.z.midpoint(self.max.z),
        )
    }

    /// The full width along each axis.
    pub fn extents(self) -> Vec3 {
        self.max - self.min
    }

    /// Returns the longest side of a valid box. A width outside `f32` is infinite.
    pub fn max_extent(self) -> f32 {
        let Vec3 { x, y, z } = self.extents();
        x.max(y).max(z)
    }

    /// Returns a finite enclosing box when both endpoints fit in `f32`.
    pub fn try_from_f64_extrema(min: [f64; 3], max: [f64; 3]) -> Option<Self> {
        let bounds = Self::from_f64_extrema(min, max);
        (bounds.min.is_finite()
            && bounds.max.is_finite()
            && min.into_iter().zip(max).all(|(min, max)| min <= max))
        .then_some(bounds)
    }

    /// Encloses high-precision bounds by rounding each endpoint outward.
    pub fn from_f64_extrema(min: [f64; 3], max: [f64; 3]) -> Self {
        Self {
            min: min
                .map(|value| {
                    let rounded = value as f32;
                    if f64::from(rounded) > value {
                        rounded.next_down()
                    } else {
                        rounded
                    }
                })
                .into(),
            max: max
                .map(|value| {
                    let rounded = value as f32;
                    if f64::from(rounded) < value {
                        rounded.next_up()
                    } else {
                        rounded
                    }
                })
                .into(),
        }
    }
}

impl From<[[f32; 3]; 2]> for Aabb {
    fn from([min, max]: [[f32; 3]; 2]) -> Self {
        Self::new(min.into(), max.into())
    }
}

impl From<Aabb> for [[f32; 3]; 2] {
    fn from(bounds: Aabb) -> Self {
        [bounds.min.into(), bounds.max.into()]
    }
}

impl From<[f32; 6]> for Aabb {
    fn from([min_x, min_y, min_z, max_x, max_y, max_z]: [f32; 6]) -> Self {
        Self::from([[min_x, min_y, min_z], [max_x, max_y, max_z]])
    }
}

impl From<Aabb> for [f32; 6] {
    fn from(bounds: Aabb) -> Self {
        let [[min_x, min_y, min_z], [max_x, max_y, max_z]] = <[[f32; 3]; 2]>::from(bounds);
        [min_x, min_y, min_z, max_x, max_y, max_z]
    }
}
