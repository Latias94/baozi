//! Appearance rows and immutable byte/text payloads with independent retained ownership.
//!
//! Indices are generation-independent logical rows, never record-store references.
//! Shared public behavior values are stored directly after their domain shrink.

use baozi_operation::__retained_store_integration::authority::SharedRetainedStorage;

use crate::appearance::{
    AlphaMode, ColorInterpretation, MaterialFactors, MaterialSemantics, ShadingModel,
    TextureBindingSemantics, TextureBlendOperation, TextureChannelSwizzle, TextureRole,
    TextureSourceKey, TextureStrength, TextureTransform,
};
use crate::image::SamplerState;

use super::{TableRange, TextRange};

pub(in crate::canonical_scene::store) mod build;
pub(in crate::canonical_scene::store) mod construction;
pub(in crate::canonical_scene::store) mod error;
pub(in crate::canonical_scene::store) mod relations;

pub(in crate::canonical_scene::store) use error::{
    AppearanceAuthoringFailure, AppearanceAuthoringLimit, AppearanceAuthoringSemanticError,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct StoredSampler {
    pub(in crate::canonical_scene::store) state: SamplerState,
    pub(in crate::canonical_scene::store) implicit_default: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::canonical_scene::store) struct StoredImageIndex(
    pub(in crate::canonical_scene::store) u32,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::canonical_scene::store) struct StoredSamplerIndex(
    pub(in crate::canonical_scene::store) u32,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::canonical_scene::store) struct StoredTextureIndex(
    pub(in crate::canonical_scene::store) u32,
);

/// Session-resource and directly encoded inputs both retain their exact resolved
/// encoded bytes. Source-resource identity remains in source profile ownership.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredImage {
    pub(in crate::canonical_scene::store) payload: TableRange<u8>,
    pub(in crate::canonical_scene::store) media_type: Option<TextRange>,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredTexture {
    pub(in crate::canonical_scene::store) image: StoredImageIndex,
    pub(in crate::canonical_scene::store) sampler: StoredSamplerIndex,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredBinding {
    pub(in crate::canonical_scene::store) texture: StoredTextureIndex,
    pub(in crate::canonical_scene::store) role: TextureRole,
    pub(in crate::canonical_scene::store) uv_set: u16,
    pub(in crate::canonical_scene::store) channels: TextureChannelSwizzle,
    pub(in crate::canonical_scene::store) color: ColorInterpretation,
    pub(in crate::canonical_scene::store) transform: TextureTransform,
    pub(in crate::canonical_scene::store) strength: TextureStrength,
    pub(in crate::canonical_scene::store) blend: TextureBlendOperation,
    pub(in crate::canonical_scene::store) source_key: Option<TextRange>,
}

impl StoredBinding {
    /// Borrows the row's behavior values and an optional descriptive source key.
    /// Actual writes check key text without copying its bounded buffer into every
    /// row. Descriptive source keys never grant material-local binding authority.
    pub(in crate::canonical_scene::store) const fn semantics<'view>(
        &self,
        source_key: Option<&'view TextureSourceKey>,
    ) -> TextureBindingSemantics<'view> {
        TextureBindingSemantics::new(
            self.role,
            self.uv_set,
            self.channels,
            self.color,
            self.transform,
            self.strength,
            self.blend,
            source_key,
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredMaterial {
    pub(in crate::canonical_scene::store) bindings: TableRange<StoredBinding>,
    pub(in crate::canonical_scene::store) shading: ShadingModel,
    pub(in crate::canonical_scene::store) alpha: AlphaMode,
    pub(in crate::canonical_scene::store) double_sided: bool,
    pub(in crate::canonical_scene::store) factors: MaterialFactors,
    pub(in crate::canonical_scene::store) name: Option<TextRange>,
}

impl StoredMaterial {
    pub(in crate::canonical_scene::store) const fn semantics(&self) -> MaterialSemantics {
        MaterialSemantics::new(self.shading, self.alpha, self.double_sided, self.factors)
    }
}

/// Exactly five row tables and two pools, without nested allocations.
///
/// Row order is source order. image_bytes concatenates every resolved image payload
/// in image-row order. text concatenates all image media types, then all binding
/// source keys, then all material names, preserving row order within each section.
/// Text is not interned or deduplicated. Option<TextRange> preserves absence and an
/// explicitly authored empty name; media types and source keys retain their own
/// public construction constraints. Inline factors/behavior values are counted once.
pub(in crate::canonical_scene::store) struct AppearanceStorage {
    pub(in crate::canonical_scene::store) rows: SharedRetainedStorage<AppearanceRows>,
    pub(in crate::canonical_scene::store) payloads: SharedRetainedStorage<AppearancePayloads>,
}

pub(in crate::canonical_scene::store) struct AppearanceRows {
    pub(in crate::canonical_scene::store) images: Vec<StoredImage>,
    pub(in crate::canonical_scene::store) samplers: Vec<StoredSampler>,
    pub(in crate::canonical_scene::store) textures: Vec<StoredTexture>,
    pub(in crate::canonical_scene::store) bindings: Vec<StoredBinding>,
    pub(in crate::canonical_scene::store) materials: Vec<StoredMaterial>,
}

pub(in crate::canonical_scene::store) struct AppearancePayloads {
    pub(in crate::canonical_scene::store) image_bytes: Vec<u8>,
    pub(in crate::canonical_scene::store) text: Vec<u8>,
}
