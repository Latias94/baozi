//! Scene coordinate and rendering conventions.

use crate::math::Vec3;

/// A signed coordinate axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Axis {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl Axis {
    pub const fn components(self) -> [i8; 3] {
        match self {
            Self::PosX => [1, 0, 0],
            Self::NegX => [-1, 0, 0],
            Self::PosY => [0, 1, 0],
            Self::NegY => [0, -1, 0],
            Self::PosZ => [0, 0, 1],
            Self::NegZ => [0, 0, -1],
        }
    }

    pub const fn as_vec3(self) -> Vec3 {
        let [x, y, z] = self.components();
        Vec3::new(x as f32, y as f32, z as f32)
    }

    pub fn is_orthogonal_to(self, other: Axis) -> bool {
        self.components()
            .into_iter()
            .zip(other.components())
            .all(|(a, b)| a == 0 || b == 0)
    }
}

/// The directions a camera or light uses in its placing node's local frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LocalAxes {
    pub right: Axis,
    pub up: Axis,
    pub forward: Axis,
}

impl LocalAxes {
    pub fn is_valid(self) -> bool {
        self.right.is_orthogonal_to(self.up)
            && self.right.is_orthogonal_to(self.forward)
            && self.up.is_orthogonal_to(self.forward)
    }
}

impl Default for LocalAxes {
    fn default() -> Self {
        Self {
            right: Axis::PosX,
            up: Axis::PosY,
            forward: Axis::NegZ,
        }
    }
}

/// Orientation of the scene coordinate basis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Handedness {
    LeftHanded,
    RightHanded,
}

/// Vertex winding that identifies the front side of a face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FrontFaceWinding {
    Clockwise,
    CounterClockwise,
}

/// Origin of authored texture coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum UvOrigin {
    TopLeft,
    BottomLeft,
}

/// Coordinate, unit, and rendering conventions. Unknown conventions use `None`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SceneSpace {
    pub handedness: Option<Handedness>,
    pub up_axis: Option<Axis>,
    /// The direction toward the front of an asset in scene coordinates.
    pub front_axis: Option<Axis>,
    pub unit_scale_to_meters: Option<f64>,
    pub front_face_winding: Option<FrontFaceWinding>,
    pub uv_origin: Option<UvOrigin>,
}

impl SceneSpace {
    pub const UNKNOWN: Self = Self {
        handedness: None,
        up_axis: None,
        front_axis: None,
        unit_scale_to_meters: None,
        front_face_winding: None,
        uv_origin: None,
    };

    pub const GLTF: Self = Self {
        handedness: Some(Handedness::RightHanded),
        up_axis: Some(Axis::PosY),
        front_axis: Some(Axis::PosZ),
        unit_scale_to_meters: Some(1.0),
        front_face_winding: Some(FrontFaceWinding::CounterClockwise),
        uv_origin: Some(UvOrigin::TopLeft),
    };

    /// Baozi's right-handed, negative-Z-front scene target for OpenGL.
    pub const OPENGL: Self = Self {
        front_axis: Some(Axis::NegZ),
        uv_origin: Some(UvOrigin::BottomLeft),
        ..Self::GLTF
    };

    /// Baozi's scene target for wgpu, with top-left texture coordinates.
    pub const WGPU: Self = Self {
        uv_origin: Some(UvOrigin::TopLeft),
        ..Self::OPENGL
    };

    /// Baozi's scene target for Vulkan, using the same asset conventions as wgpu.
    pub const VULKAN: Self = Self::WGPU;

    /// Baozi's left-handed, positive-Z-front scene target for DirectX.
    pub const DIRECTX: Self = Self {
        handedness: Some(Handedness::LeftHanded),
        front_axis: Some(Axis::PosZ),
        front_face_winding: Some(FrontFaceWinding::Clockwise),
        ..Self::WGPU
    };

    pub const UNITY: Self = Self {
        uv_origin: Some(UvOrigin::BottomLeft),
        ..Self::DIRECTX
    };

    pub const UNREAL: Self = Self {
        up_axis: Some(Axis::PosZ),
        front_axis: Some(Axis::PosX),
        unit_scale_to_meters: Some(0.01),
        ..Self::DIRECTX
    };

    pub const BLENDER: Self = Self {
        up_axis: Some(Axis::PosZ),
        front_axis: Some(Axis::NegY),
        ..Self::OPENGL
    };
}

impl Default for SceneSpace {
    fn default() -> Self {
        Self::UNKNOWN
    }
}
