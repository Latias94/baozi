//! Typed indices into the scene arenas.

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[cfg_attr(feature = "bytemuck", derive(bytemuck::Pod, bytemuck::Zeroable))]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        #[repr(transparent)]
        pub struct $name(pub u32);

        impl $name {
            /// Wraps a zero-based arena index. Use a scene lookup to check whether it exists.
            #[inline]
            pub const fn new(index: u32) -> Self {
                Self(index)
            }

            /// Returns the index for use with slices.
            #[inline]
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(formatter)
            }
        }

        impl From<u32> for $name {
            fn from(index: u32) -> Self {
                Self(index)
            }
        }

        impl From<$name> for u32 {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl TryFrom<usize> for $name {
            type Error = std::num::TryFromIntError;

            fn try_from(index: usize) -> Result<Self, Self::Error> {
                u32::try_from(index).map(Self)
            }
        }
    };
}

define_id!(
    /// A zero-based index into [`Scene::nodes`](crate::Scene::nodes).
    NodeId
);
define_id!(
    /// A zero-based index into [`Scene::meshes`](crate::Scene::meshes).
    MeshId
);
define_id!(
    /// A zero-based index into [`Scene::mesh_instances`](crate::Scene::mesh_instances).
    MeshInstanceId
);
define_id!(
    /// A zero-based index into [`Scene::materials`](crate::Scene::materials).
    MaterialId
);
define_id!(
    /// A zero-based index into [`Scene::material_variants`](crate::Scene::material_variants).
    MaterialVariantId
);
define_id!(
    /// A zero-based index into [`Scene::images`](crate::Scene::images).
    ImageId
);
define_id!(
    /// A zero-based index into [`Scene::samplers`](crate::Scene::samplers).
    SamplerId
);
define_id!(
    /// A zero-based index into [`Scene::textures`](crate::Scene::textures).
    TextureId
);
define_id!(
    /// A zero-based index into [`Scene::skins`](crate::Scene::skins).
    SkinId
);
define_id!(
    /// A zero-based index into [`Scene::cameras`](crate::Scene::cameras).
    CameraId
);
define_id!(
    /// A zero-based index into [`Scene::lights`](crate::Scene::lights).
    LightId
);
define_id!(
    /// A zero-based index into [`Scene::animations`](crate::Scene::animations).
    AnimationClipId
);
