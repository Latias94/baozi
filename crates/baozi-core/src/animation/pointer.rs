mod material;

use std::{f32::consts, fmt};

use crate::{
    Axis, Camera, CameraId, CameraProjection, Handedness, Light, LightId, LightKind, MaterialId,
    NodeId, Scene, SceneSpace,
};

/// A scene arena entry addressed by a supported glTF animation pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GltfPointerHost {
    /// A material, including texture properties local to one of its bindings.
    Material(MaterialId),
    /// A camera definition shared by any nodes which instantiate it.
    Camera(CameraId),
    /// A punctual light definition shared by any nodes which instantiate it.
    Light(LightId),
    /// A node with a pointer-addressable visibility property.
    Node(NodeId),
}

/// A boolean, scalar, or whole-vector value for a glTF animation pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum AnimationPointerValue {
    /// One floating-point component.
    Scalar(f32),
    /// Two components in glTF property order.
    Vec2([f32; 2]),
    /// Three components in glTF property order.
    Vec3([f32; 3]),
    /// Four components in glTF property order.
    Vec4([f32; 4]),
    /// One boolean value.
    Bool(bool),
}

impl AnimationPointerValue {
    /// Borrows the value's components in glTF property order. Booleans use `0.0` or `1.0`.
    pub fn as_slice(&self) -> &[f32] {
        match self {
            Self::Scalar(value) => std::slice::from_ref(value),
            Self::Vec2(value) => value,
            Self::Vec3(value) => value,
            Self::Vec4(value) => value,
            Self::Bool(false) => &[0.0],
            Self::Bool(true) => &[1.0],
        }
    }

    /// Returns the value if the pointer addresses a boolean property.
    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(value) => Some(value),
            _ => None,
        }
    }
}

/// A parsed `KHR_animation_pointer` path for a supported property.
///
/// The profile covers material factors, material texture slots, punctual lights, camera
/// projections, and node visibility. Parsing recognizes the path and index syntax.
/// [`Self::base_value`] resolves the property against scene data. Node transforms and morph
/// weights use native animation targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GltfAnimationPointer {
    host: GltfPointerHost,
    property: Property,
}

impl GltfAnimationPointer {
    /// Parses a supported RFC 6901 path containing a canonical decimal `u32` arena index.
    /// None of the supported field names contain `/` or `~`, so escaped tokens never match.
    pub fn parse(pointer: &str) -> Option<Self> {
        if pointer.len() > 256 || pointer.contains('~') {
            return None;
        }
        let (arena, rest) = pointer.strip_prefix('/')?.split_once('/')?;
        let (arena, rest) = if arena == "extensions" {
            ("lights", rest.strip_prefix("KHR_lights_punctual/lights/")?)
        } else if matches!(arena, "materials" | "cameras" | "nodes") {
            (arena, rest)
        } else {
            return None;
        };
        let (index, _) = rest.split_once('/')?;
        let field = &rest[index.len()..];
        if index.is_empty()
            || (index.len() > 1 && index.starts_with('0'))
            || !index.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let index = index.parse().ok()?;
        let (host, property) = match arena {
            "materials" => (
                GltfPointerHost::Material(MaterialId(index)),
                Property::Material(material::Property::parse(field)?),
            ),
            "cameras" => (
                GltfPointerHost::Camera(CameraId(index)),
                Property::Camera(CameraField::parse(field)?),
            ),
            "lights" => (
                GltfPointerHost::Light(LightId(index)),
                Property::Light(LightField::parse(field)?),
            ),
            "nodes" if field == "/extensions/KHR_node_visibility/visible" => (
                GltfPointerHost::Node(NodeId(index)),
                Property::NodeVisibility,
            ),
            _ => return None,
        };
        Some(Self { host, property })
    }

    /// Returns the typed ID of the addressed object.
    pub fn host(self) -> GltfPointerHost {
        self.host
    }

    /// Replaces the host ID when the new ID belongs to the same arena.
    pub fn with_host(self, host: GltfPointerHost) -> Option<Self> {
        (std::mem::discriminant(&self.host) == std::mem::discriminant(&host))
            .then_some(Self { host, ..self })
    }

    /// Returns the pointer to the enclosing object, relative to the host object.
    /// An empty string denotes the host itself.
    pub fn parent_path(self) -> &'static str {
        self.property.descriptor().parent
    }

    /// Returns the property key in the enclosing object.
    pub fn property_name(self) -> &'static str {
        self.property.descriptor().name
    }

    /// Returns the number of components in the property. A boolean has one component.
    pub fn components(self) -> usize {
        self.property.descriptor().components
    }

    /// Returns whether this property takes boolean values and requires step interpolation.
    pub fn is_bool(self) -> bool {
        self.property == Property::NodeVisibility
    }

    /// Checks the shape, finiteness and component range of a static property value.
    /// Material IOR accepts zero for specular-glossiness compatibility.
    pub fn accepts_value(self, components: &[f32]) -> bool {
        self.property.descriptor().accepts(components)
    }

    /// Checks the shape, finiteness and component range of an animated key value.
    /// Material IOR must be at least one. Spline derivatives may lie outside the key value range.
    pub fn accepts_animated_value(self, components: &[f32]) -> bool {
        let mut field = self.property.descriptor();
        if matches!(field.limits, Limits::Ior) {
            field.limits = Limits::AtLeastOne;
        }
        field.accepts(components)
    }

    /// Resolves the current authored value, or returns `None` for an unavailable property.
    /// The value uses glTF property order, including the sign of orthographic magnification.
    /// Texture transform targets require an unambiguous zero-pivot binding. Alpha cutoff targets
    /// require a mask material.
    pub fn base_value(self, scene: &Scene) -> Option<AnimationPointerValue> {
        match (self.host, self.property) {
            (GltfPointerHost::Material(id), Property::Material(field)) => {
                field.get(scene.materials.get(id.index())?)
            }
            (GltfPointerHost::Camera(id), Property::Camera(field)) => field
                .get(scene.cameras.get(id.index())?, scene.space)
                .map(AnimationPointerValue::Scalar),
            (GltfPointerHost::Light(id), Property::Light(field)) => {
                field.get(scene.lights.get(id.index())?)
            }
            (GltfPointerHost::Node(id), Property::NodeVisibility) => {
                Some(AnimationPointerValue::Bool(scene.node(id)?.visible))
            }
            _ => None,
        }
    }
}

impl fmt::Display for GltfAnimationPointer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.host {
            GltfPointerHost::Material(id) => write!(f, "/materials/{}", id.0)?,
            GltfPointerHost::Camera(id) => write!(f, "/cameras/{}", id.0)?,
            GltfPointerHost::Light(id) => {
                write!(f, "/extensions/KHR_lights_punctual/lights/{}", id.0)?
            }
            GltfPointerHost::Node(id) => write!(f, "/nodes/{}", id.0)?,
        }
        write!(f, "{}/{}", self.parent_path(), self.property_name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Property {
    Material(material::Property),
    Camera(CameraField),
    Light(LightField),
    NodeVisibility,
}

impl Property {
    fn descriptor(self) -> Field {
        match self {
            Self::Material(field) => field.descriptor(),
            Self::Camera(field) => field.descriptor(),
            Self::Light(field) => field.descriptor(),
            Self::NodeVisibility => Field {
                parent: "/extensions/KHR_node_visibility",
                name: "visible",
                components: 1,
                limits: Limits::Boolean,
            },
        }
    }
}

#[derive(Clone, Copy)]
enum Limits {
    Any,
    Boolean,
    Unit,
    NonNegative,
    Positive,
    NonZero,
    Fov,
    SpotInner,
    SpotOuter,
    Ior,
    AtLeastOne,
}

impl Limits {
    fn accepts(self, value: f32) -> bool {
        value.is_finite()
            && match self {
                Self::Any => true,
                Self::Boolean => matches!(value, 0.0 | 1.0),
                Self::Unit => (0.0..=1.0).contains(&value),
                Self::NonNegative => value >= 0.0,
                Self::Positive => value > 0.0,
                Self::NonZero => value != 0.0,
                Self::Fov => value > 0.0 && value < consts::PI,
                Self::SpotInner => (0.0..consts::FRAC_PI_2).contains(&value),
                Self::SpotOuter => value > 0.0 && value <= consts::FRAC_PI_2,
                Self::Ior => value == 0.0 || value >= 1.0,
                Self::AtLeastOne => value >= 1.0,
            }
    }
}

struct Field {
    parent: &'static str,
    name: &'static str,
    components: usize,
    limits: Limits,
}

impl Field {
    fn accepts(&self, components: &[f32]) -> bool {
        components.len() == self.components && components.iter().all(|&v| self.limits.accepts(v))
    }
}

macro_rules! fields {
    ($name:ident { $($variant:ident = ($parent:literal, $key:literal, $components:literal, $limits:ident)),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        enum $name { $($variant),+ }

        impl $name {
            fn parse(path: &str) -> Option<Self> {
                match path {
                    $(concat!($parent, "/", $key) => Some(Self::$variant),)+
                    _ => None,
                }
            }

            fn descriptor(self) -> Field {
                match self {
                    $(Self::$variant => Field { parent: $parent, name: $key, components: $components, limits: Limits::$limits },)+
                }
            }
        }
    };
}

use fields;

fields!(CameraField {
    Aspect = ("/perspective", "aspectRatio", 1, Positive),
    Fov = ("/perspective", "yfov", 1, Fov),
    PerspectiveNear = ("/perspective", "znear", 1, Positive),
    PerspectiveFar = ("/perspective", "zfar", 1, Positive),
    XMag = ("/orthographic", "xmag", 1, NonZero),
    YMag = ("/orthographic", "ymag", 1, NonZero),
    OrthographicNear = ("/orthographic", "znear", 1, NonNegative),
    OrthographicFar = ("/orthographic", "zfar", 1, Positive),
});

impl CameraField {
    fn get(self, camera: &Camera, space: SceneSpace) -> Option<f32> {
        use CameraProjection::{Orthographic, Perspective};
        Some(match (self, camera.projection) {
            (Self::Aspect, Perspective { aspect_ratio, .. }) => aspect_ratio?,
            (Self::Fov, Perspective { yfov, .. }) => yfov,
            (Self::PerspectiveNear, Perspective { znear, .. }) => znear,
            (Self::PerspectiveFar, Perspective { zfar, .. }) => zfar?,
            (Self::XMag, Orthographic { xmag, .. }) => {
                let up = space.up_axis.unwrap_or(Axis::PosY).as_vec3();
                let front = space.front_axis.unwrap_or(Axis::PosZ).as_vec3();
                let handedness = if space.handedness == Some(Handedness::LeftHanded) {
                    -1.0
                } else {
                    1.0
                };
                let expected_right = up.cross(front) * handedness;
                if camera.local_axes.right.as_vec3().dot(expected_right) < 0.0 {
                    -xmag
                } else {
                    xmag
                }
            }
            (Self::YMag, Orthographic { ymag, .. }) => {
                let expected_up = space.up_axis.unwrap_or(Axis::PosY).as_vec3();
                if camera.local_axes.up.as_vec3().dot(expected_up) < 0.0 {
                    -ymag
                } else {
                    ymag
                }
            }
            (Self::OrthographicNear, Orthographic { znear, .. }) => znear,
            (Self::OrthographicFar, Orthographic { zfar, .. }) => zfar,
            _ => return None,
        })
    }
}

fields!(LightField {
    Color = ("", "color", 3, Unit),
    Intensity = ("", "intensity", 1, NonNegative),
    Range = ("", "range", 1, Positive),
    Inner = ("/spot", "innerConeAngle", 1, SpotInner),
    Outer = ("/spot", "outerConeAngle", 1, SpotOuter),
});

impl LightField {
    fn get(self, light: &Light) -> Option<AnimationPointerValue> {
        use LightKind::{Directional, Point, Spot};
        Some(match (self, light.kind) {
            (Self::Color, Directional | Point { .. } | Spot { .. }) => {
                AnimationPointerValue::Vec3(light.color)
            }
            (Self::Intensity, Directional | Point { .. } | Spot { .. }) => {
                AnimationPointerValue::Scalar(light.intensity)
            }
            (Self::Range, Point { range } | Spot { range, .. }) => {
                AnimationPointerValue::Scalar(range?)
            }
            (
                Self::Inner,
                Spot {
                    inner_cone_angle, ..
                },
            ) => AnimationPointerValue::Scalar(inner_cone_angle),
            (
                Self::Outer,
                Spot {
                    outer_cone_angle, ..
                },
            ) => AnimationPointerValue::Scalar(outer_cone_angle),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Axis, Camera, CameraProjection, LocalAxes, Scene, SceneSpace};

    use super::{AnimationPointerValue, GltfAnimationPointer};

    #[test]
    fn orthographic_pointer_base_signs_follow_the_scene_basis() {
        let mut scene = Scene::new();
        let camera = scene.add_camera(Camera::new(CameraProjection::Orthographic {
            xmag: 2.0,
            ymag: 3.0,
            znear: 0.1,
            zfar: 10.0,
        }));
        let pointers = [
            "/cameras/0/orthographic/xmag",
            "/cameras/0/orthographic/ymag",
        ]
        .map(|path| GltfAnimationPointer::parse(path).unwrap());
        for (space, forward, [positive_right, negative_right]) in [
            (SceneSpace::GLTF, Axis::NegZ, [Axis::PosX, Axis::NegX]),
            (SceneSpace::WGPU, Axis::PosZ, [Axis::NegX, Axis::PosX]),
        ] {
            scene.space = space;
            for (right, up, expected) in [
                (positive_right, Axis::NegY, [2.0, -3.0]),
                (negative_right, Axis::PosY, [-2.0, 3.0]),
            ] {
                scene[camera].local_axes = LocalAxes { right, up, forward };
                assert_eq!(
                    pointers.map(|pointer| pointer.base_value(&scene)),
                    expected.map(|value| Some(AnimationPointerValue::Scalar(value)))
                );
            }
        }
    }

    #[test]
    fn material_ior_accepts_the_zero_sentinel_only_as_a_static_value() {
        let pointer =
            GltfAnimationPointer::parse("/materials/0/extensions/KHR_materials_ior/ior").unwrap();
        for (value, base, animated) in [
            (0.0, true, false),
            (0.5, false, false),
            (1.0, true, true),
            (1.5, true, true),
            (f32::INFINITY, false, false),
        ] {
            assert_eq!(pointer.accepts_value(&[value]), base);
            assert_eq!(pointer.accepts_animated_value(&[value]), animated);
        }
        assert!(!pointer.accepts_animated_value(&[1.0; 2]));

        let cutoff = GltfAnimationPointer::parse("/materials/0/alphaCutoff").unwrap();
        assert!(cutoff.accepts_animated_value(&[0.0]));
    }
}
