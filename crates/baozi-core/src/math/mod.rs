//! Layout-stable math types for authored scene data.

mod aabb;
mod mat;
mod quat;
mod trs;
mod vec;

pub use aabb::Aabb;
pub(crate) use mat::two_sum;
pub use mat::{Mat4, NormalTransform};
pub use quat::Quat;
pub(crate) use trs::{decompose_affine_f64, decompose_mat4};
pub use vec::{Vec2, Vec3, Vec4};

#[cfg(feature = "mint")]
mod mint_conversions {
    use super::{Mat4, Quat, Vec2, Vec3, Vec4};

    macro_rules! via_array {
        ($baozi:ty, $mint:ty, $array:ty) => {
            impl From<$mint> for $baozi {
                fn from(value: $mint) -> Self {
                    Self::from(<$array>::from(value))
                }
            }

            impl From<$baozi> for $mint {
                fn from(value: $baozi) -> Self {
                    Self::from(<$array>::from(value))
                }
            }

            impl mint::IntoMint for $baozi {
                type MintType = $mint;
            }
        };
    }

    via_array!(Vec2, mint::Vector2<f32>, [f32; 2]);
    via_array!(Vec3, mint::Vector3<f32>, [f32; 3]);
    via_array!(Vec4, mint::Vector4<f32>, [f32; 4]);
    via_array!(Quat, mint::Quaternion<f32>, [f32; 4]);
    via_array!(Mat4, mint::ColumnMatrix4<f32>, [[f32; 4]; 4]);
}

#[cfg(feature = "glam")]
mod glam_conversions {
    use super::{Mat4, Quat, Vec2, Vec3, Vec4};

    macro_rules! via_array {
        ($name:ident) => {
            impl From<glam::$name> for $name {
                fn from(value: glam::$name) -> Self {
                    Self::from_array(value.to_array())
                }
            }

            impl From<$name> for glam::$name {
                fn from(value: $name) -> Self {
                    Self::from_array(value.to_array())
                }
            }
        };
    }

    via_array!(Vec2);
    via_array!(Vec3);
    via_array!(Vec4);
    via_array!(Quat);

    impl From<glam::Mat4> for Mat4 {
        fn from(value: glam::Mat4) -> Self {
            Self::from_cols_array_2d(value.to_cols_array_2d())
        }
    }

    impl From<Mat4> for glam::Mat4 {
        fn from(value: Mat4) -> Self {
            Self::from_cols_array_2d(&value.to_cols_array_2d())
        }
    }
}
