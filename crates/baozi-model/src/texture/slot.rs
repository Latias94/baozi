use std::collections::BTreeMap;

use baozi_core::{TextureBinding, TextureId, TextureRole, TextureTransform, Vec2};
use serde::{Deserialize, Serialize};

use crate::error::{ModelError, ModelErrorKind};

use super::invalid;

/// A named recipe texture sampled on UV0 with an optional affine UV transform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureSlotDef {
    /// Key in the recipe's named texture table.
    pub texture: String,
    /// Zero-based UV set. Procedural meshes provide UV0 only.
    #[serde(default, skip_serializing_if = "zero_uv_set")]
    pub uv_set: u32,
    /// UV offset applied after the rotation and scaling.
    #[serde(default, skip_serializing_if = "zero_vector")]
    pub offset: [f32; 2],
    /// Counterclockwise rotation in degrees in the UV coordinate plane.
    #[serde(default, skip_serializing_if = "zero_angle")]
    pub rotation_deg: f32,
    /// Scale applied along each UV axis before rotation.
    #[serde(default = "unit_scale", skip_serializing_if = "identity_scale")]
    pub scale: [f32; 2],
}

impl TextureSlotDef {
    /// Creates a slot on UV0 with an identity transform.
    pub fn new(texture: impl Into<String>) -> Self {
        Self {
            texture: texture.into(),
            uv_set: 0,
            offset: [0.0; 2],
            rotation_deg: 0.0,
            scale: unit_scale(),
        }
    }

    pub(crate) fn validate(&self) -> Result<(), ModelError> {
        if self.texture.is_empty() {
            return Err(invalid("texture slot name must be nonempty"));
        }
        if self.uv_set != 0 {
            return Err(invalid("procedural texture slots require UV set 0"));
        }
        if !self.transform().is_valid() {
            return Err(invalid("texture transform must be finite"));
        }
        Ok(())
    }

    pub(crate) fn lower(
        &self,
        role: TextureRole,
        textures: &BTreeMap<String, TextureId>,
    ) -> Result<TextureBinding, ModelError> {
        let id = textures.get(&self.texture).copied().ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::UnknownReference,
                format!("unknown texture {:?}", self.texture),
            )
        })?;
        let mut binding = TextureBinding::new(role, id);
        binding.uv_set = self.uv_set;
        binding.transform = self.transform();
        Ok(binding)
    }

    fn transform(&self) -> TextureTransform {
        TextureTransform {
            offset: Vec2::new(self.offset[0], self.offset[1]),
            rotation: self.rotation_deg.to_radians(),
            scale: Vec2::new(self.scale[0], self.scale[1]),
            ..TextureTransform::IDENTITY
        }
    }
}

fn zero_uv_set(value: &u32) -> bool {
    *value == 0
}

fn zero_vector(value: &[f32; 2]) -> bool {
    *value == [0.0; 2]
}

fn zero_angle(value: &f32) -> bool {
    *value == 0.0
}

fn unit_scale() -> [f32; 2] {
    [1.0; 2]
}

fn identity_scale(value: &[f32; 2]) -> bool {
    *value == unit_scale()
}
