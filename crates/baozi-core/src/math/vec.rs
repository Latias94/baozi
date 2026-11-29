use std::ops::{Add, Mul, Neg, Sub};

macro_rules! define_vector {
    ($name:ident, $len:literal, $($field:ident),+) => {
        #[doc = concat!("A ", stringify!($len), "-component `f32` vector in axis order.")]
        #[repr(C)]
        #[derive(Debug, Default, Clone, Copy, PartialEq)]
        #[cfg_attr(feature = "bytemuck", derive(bytemuck::Pod, bytemuck::Zeroable))]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        pub struct $name {
            $(
                #[doc = concat!("The `", stringify!($field), "` component.")]
                pub $field: f32
            ),+
        }

        impl $name {
            /// The vector with all components set to zero.
            pub const ZERO: Self = Self::from_array([0.0; $len]);
            /// The vector with all components set to one.
            pub const ONE: Self = Self::from_array([1.0; $len]);

            /// Constructs a vector from its components in axis order.
            pub const fn new($($field: f32),+) -> Self {
                Self { $($field),+ }
            }

            /// Constructs a vector from an array of components in axis order.
            pub const fn from_array([$($field),+]: [f32; $len]) -> Self {
                Self::new($($field),+)
            }

            /// Returns the components in axis order.
            pub const fn to_array(self) -> [f32; $len] {
                [$(self.$field),+]
            }

            /// Returns whether every component is finite.
            pub fn is_finite(self) -> bool {
                self.to_array().into_iter().all(f32::is_finite)
            }

            /// Returns the sum of corresponding component products.
            pub fn dot(self, rhs: Self) -> f32 {
                [$(self.$field * rhs.$field),+].into_iter().sum()
            }

            /// Returns the Euclidean length, computed in `f64` and rounded to `f32`.
            pub fn length(self) -> f32 {
                self.length_f64() as f32
            }

            /// Returns a unit vector, or zero for a zero or non-finite input.
            pub fn normalize_or_zero(self) -> Self {
                let length = self.length_f64();
                if length > 0.0 && length.is_finite() {
                    Self::new($((f64::from(self.$field) / length) as f32),+)
                } else {
                    Self::ZERO
                }
            }

            fn length_f64(self) -> f64 {
                self.to_array()
                    .into_iter()
                    .map(f64::from)
                    .map(|value| value * value)
                    .sum::<f64>()
                    .sqrt()
            }
        }

        impl From<[f32; $len]> for $name {
            fn from(values: [f32; $len]) -> Self {
                Self::from_array(values)
            }
        }

        impl From<$name> for [f32; $len] {
            fn from(vector: $name) -> Self {
                vector.to_array()
            }
        }

        impl Add for $name {
            type Output = Self;

            fn add(self, rhs: Self) -> Self {
                Self::new($(self.$field + rhs.$field),+)
            }
        }

        impl Sub for $name {
            type Output = Self;

            fn sub(self, rhs: Self) -> Self {
                Self::new($(self.$field - rhs.$field),+)
            }
        }

        impl Mul for $name {
            type Output = Self;

            fn mul(self, rhs: Self) -> Self {
                Self::new($(self.$field * rhs.$field),+)
            }
        }

        impl Mul<f32> for $name {
            type Output = Self;

            fn mul(self, rhs: f32) -> Self {
                Self::new($(self.$field * rhs),+)
            }
        }

        impl Mul<$name> for f32 {
            type Output = $name;

            fn mul(self, rhs: $name) -> $name {
                rhs * self
            }
        }

        impl Neg for $name {
            type Output = Self;

            fn neg(self) -> Self {
                Self::new($(-self.$field),+)
            }
        }
    };
}

define_vector!(Vec2, 2, x, y);
define_vector!(Vec3, 3, x, y, z);
define_vector!(Vec4, 4, x, y, z, w);

impl Vec3 {
    /// Returns the right-handed cross product `self × rhs`.
    pub fn cross(self, rhs: Self) -> Self {
        Self::new(
            self.y * rhs.z - self.z * rhs.y,
            self.z * rhs.x - self.x * rhs.z,
            self.x * rhs.y - self.y * rhs.x,
        )
    }
}
