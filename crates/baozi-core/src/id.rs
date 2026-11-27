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
            #[inline]
            pub const fn new(index: u32) -> Self {
                Self(index)
            }

            #[inline]
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

define_id!(NodeId);
define_id!(MeshId);
define_id!(MeshInstanceId);
define_id!(MaterialId);
define_id!(
    /// An index into the scene's material variant arena.
    MaterialVariantId
);
define_id!(ImageId);
define_id!(SamplerId);
define_id!(TextureId);
define_id!(SkinId);
define_id!(CameraId);
define_id!(LightId);
define_id!(AnimationClipId);
