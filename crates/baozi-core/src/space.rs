//! Scene coordinate and rendering conventions.

use crate::math::Vec3;

/// A signed coordinate axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Axis {
    /// Positive X.
    PosX,
    /// Negative X.
    NegX,
    /// Positive Y.
    PosY,
    /// Negative Y.
    NegY,
    /// Positive Z.
    PosZ,
    /// Negative Z.
    NegZ,
}

impl Axis {
    /// Returns the signed unit direction as integer `[x, y, z]` components.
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

    /// Returns the signed unit direction as a floating-point vector.
    pub const fn as_vec3(self) -> Vec3 {
        let [x, y, z] = self.components();
        Vec3::new(x as f32, y as f32, z as f32)
    }

    /// Returns whether the axes lie along different coordinate directions, regardless of sign.
    pub fn is_orthogonal_to(self, other: Axis) -> bool {
        self.components()
            .into_iter()
            .zip(other.components())
            .all(|(a, b)| a == 0 || b == 0)
    }
}

/// The directions a camera or light uses in its placing node's local frame.
/// The default maps right to `+X`, up to `+Y`, and forward to `-Z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LocalAxes {
    /// Local direction toward the right of the camera or light.
    pub right: Axis,
    /// Local direction toward the top of the camera or light.
    pub up: Axis,
    /// Local viewing or emission direction.
    pub forward: Axis,
}

impl LocalAxes {
    /// Checks that the three directions are pairwise orthogonal. Either handedness is allowed.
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
    /// The positive basis axes follow the left-hand rule.
    LeftHanded,
    /// The positive basis axes follow the right-hand rule.
    RightHanded,
}

/// Vertex winding that identifies the front side of a face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FrontFaceWinding {
    /// Corners appear clockwise when viewed from the front of a face.
    Clockwise,
    /// Corners appear counterclockwise when viewed from the front of a face.
    CounterClockwise,
}

/// Origin of authored texture coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum UvOrigin {
    /// The origin is at the top-left, with V increasing downward.
    TopLeft,
    /// The origin is at the bottom-left, with V increasing upward.
    BottomLeft,
}

/// Coordinate, unit, and rendering conventions. Unknown conventions use `None`.
///
/// Setting [`Scene::space`](crate::Scene::space) declares how to interpret its existing data.
/// Converting a scene between spaces requires transforming the affected payloads.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SceneSpace {
    /// Orientation of the scene coordinate basis.
    pub handedness: Option<Handedness>,
    /// Direction toward the top of an asset. Must be orthogonal to the front axis when both are known.
    pub up_axis: Option<Axis>,
    /// Direction toward the front of an asset. Cameras and lights use their own [`LocalAxes`].
    pub front_axis: Option<Axis>,
    /// Positive, finite meters per scene length unit. For example, `0.01` denotes centimeters.
    pub unit_scale_to_meters: Option<f64>,
    /// Authored corner order that identifies front-facing geometry.
    pub front_face_winding: Option<FrontFaceWinding>,
    /// Origin of the scene's authored texture coordinates.
    pub uv_origin: Option<UvOrigin>,
}

impl SceneSpace {
    /// All conventions are unspecified. This is the default scene space.
    pub const UNKNOWN: Self = Self {
        handedness: None,
        up_axis: None,
        front_axis: None,
        unit_scale_to_meters: None,
        front_face_winding: None,
        uv_origin: None,
    };

    /// glTF asset conventions with a right-handed basis, `+Y` up, `+Z` front, meters,
    /// counterclockwise front faces, and a top-left UV origin.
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

    /// Baozi's scene target for Unity with a left-handed basis, `+Y` up, `+Z` front, meters,
    /// clockwise front faces, and a bottom-left UV origin.
    pub const UNITY: Self = Self {
        uv_origin: Some(UvOrigin::BottomLeft),
        ..Self::DIRECTX
    };

    /// Baozi's scene target for Unreal with a left-handed basis, `+Z` up, `+X` front, centimeters,
    /// clockwise front faces, and a top-left UV origin.
    pub const UNREAL: Self = Self {
        up_axis: Some(Axis::PosZ),
        front_axis: Some(Axis::PosX),
        unit_scale_to_meters: Some(0.01),
        ..Self::DIRECTX
    };

    /// Baozi's scene target for Blender with a right-handed basis, `+Z` up, `-Y` front, meters,
    /// counterclockwise front faces, and a bottom-left UV origin.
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
