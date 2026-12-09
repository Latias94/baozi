use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, ModelErrorKind};
use crate::texture::TextureDef as ProceduralTexture;

/// A procedural or local external image used by an authored material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum TextureDef {
    /// A PNG at its native resolution.
    ExternalImage {
        /// Resolver-owned reference to a local PNG.
        logical_ref: String,
    },
    /// A local SVG rasterized to exact, authored dimensions.
    ExternalSvg {
        /// Resolver-owned reference to a local UTF-8 SVG.
        logical_ref: String,
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear RGBA composited under the entire SVG.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        background: Option<[f32; 4]>,
    },
    /// A texture generated in memory, with the original procedural texture wire format.
    #[serde(untagged)]
    Procedural(ProceduralTexture),
}

impl TextureDef {
    /// Returns the logical image reference for resolver-backed definitions.
    pub fn image_ref(&self) -> Option<&str> {
        match self {
            Self::ExternalImage { logical_ref } | Self::ExternalSvg { logical_ref, .. } => {
                Some(logical_ref)
            }
            Self::Procedural(_) => None,
        }
    }

    /// Validates the definition without resolving any external assets.
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.image_ref().is_some_and(str::is_empty) {
            return Err(invalid("external texture requires a nonempty logical_ref"));
        }
        match self {
            Self::ExternalImage { .. } => Ok(()),
            Self::ExternalSvg {
                width,
                height,
                background,
                ..
            } => {
                if *width == 0 || *height == 0 {
                    return Err(invalid("texture dimensions must be nonzero"));
                }
                if background
                    .iter()
                    .flatten()
                    .any(|value| !(0.0..=1.0).contains(value))
                {
                    return Err(invalid(
                        "SVG texture background must be linear RGBA in [0, 1]",
                    ));
                }
                Ok(())
            }
            Self::Procedural(texture) => texture.validate(),
        }
    }
}

impl From<ProceduralTexture> for TextureDef {
    fn from(texture: ProceduralTexture) -> Self {
        Self::Procedural(texture)
    }
}

/// Named recipe textures, serialized as a single ordered map.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TextureDefinitions(BTreeMap<String, TextureDef>);

impl TextureDefinitions {
    /// Inserts a procedural or external definition, returning the previous definition.
    pub fn insert(&mut self, name: String, texture: impl Into<TextureDef>) -> Option<TextureDef> {
        self.0.insert(name, texture.into())
    }

    /// Mutably visits procedural textures for procedural-only adjustments.
    /// To visit every definition, use [`BTreeMap::iter_mut`] through this collection's map view.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut ProceduralTexture> {
        self.0.values_mut().filter_map(|texture| match texture {
            TextureDef::Procedural(texture) => Some(texture),
            _ => None,
        })
    }
}

impl Deref for TextureDefinitions {
    type Target = BTreeMap<String, TextureDef>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for TextureDefinitions {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
