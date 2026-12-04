//! Face metadata, semantic tags, material definitions, and planar texture projection.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Mat4D, Vec3D, dot, length, sub, transform_vec};

/// Index into a model's material table.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct MaterialSlotId(pub u32);

/// Interned semantic tag local to a polygon mesh or source leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TagId(pub u32);

/// Assigns stable IDs in insertion order and supports lookup by name or ID.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagInterner {
    ids: BTreeMap<String, TagId>,
    names: Vec<String>,
}

impl TagInterner {
    /// Returns the existing ID or allocates the next ID.
    pub fn intern(&mut self, name: impl AsRef<str>) -> TagId {
        let name = name.as_ref();
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = TagId(u32::try_from(self.names.len()).expect("tag IDs exhausted"));
        self.names.push(name.to_owned());
        self.ids.insert(name.to_owned(), id);
        id
    }

    /// Looks up an already interned name.
    pub fn get(&self, name: &str) -> Option<TagId> {
        self.ids.get(name).copied()
    }

    /// Returns the name for an interned ID.
    pub fn resolve(&self, id: TagId) -> Option<&str> {
        self.names.get(id.0 as usize).map(String::as_str)
    }

    /// Iterates over names in their stable ID order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }
}

/// How planar UVs respond to scaling.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UvScaleMode {
    /// Keep the texture attached to the source geometry.
    #[default]
    AttachedToLocal,
    /// Preserve metric density under scaling of the source axes.
    WorldTexelDensity,
}

/// Planar UV projection covectors in source leaf local space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanarUvBasis {
    /// Source-space origin of the projection.
    pub origin: Vec3D,
    /// Source-space U projection axis.
    pub u_axis: Vec3D,
    /// Source-space V projection axis.
    pub v_axis: Vec3D,
    /// UV units per meter along unit projection axes.
    pub texels_per_meter: f64,
}

impl PlanarUvBasis {
    /// Projects a position from the same space as the basis.
    pub fn project(&self, point: Vec3D) -> [f32; 2] {
        let offset = sub(point, self.origin);
        [self.u_axis, self.v_axis].map(|axis| (dot(offset, axis) * self.texels_per_meter) as f32)
    }

    /// Projects a source-local position with world-space distance along each source axis.
    pub fn project_transformed(&self, point: Vec3D, local_to_world: &Mat4D) -> [f32; 2] {
        let offset = sub(point, self.origin);
        [self.u_axis, self.v_axis].map(|axis| {
            let magnitude = length(axis);
            let scale = if magnitude == 0.0 {
                0.0
            } else {
                length(transform_vec(local_to_world, axis)) / magnitude
            };
            (dot(offset, axis) * scale * self.texels_per_meter) as f32
        })
    }
}

/// Logical polygon material, shading and semantic data.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FaceMeta {
    /// Resolved material slot.
    pub material: MaterialSlotId,
    /// Zero for flat shading, otherwise an identifier for connected smooth faces.
    pub smoothing_group: u32,
    /// Semantic tags interned in the owning mesh.
    pub tags: Vec<TagId>,
    /// Optional planar texture projection in the source's coordinates.
    pub uv_basis: Option<PlanarUvBasis>,
    /// Texture density policy for planar projections.
    pub uv_scale_mode: UvScaleMode,
}

/// Metallic-roughness material used by a recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaterialDef {
    /// Linear RGBA base color in `[0, 1]`.
    pub base_color: [f32; 4],
    /// Metallic factor in `[0, 1]`.
    pub metallic: f32,
    /// Roughness factor in `[0, 1]`.
    pub roughness: f32,
    /// Nonnegative linear emitted RGB.
    pub emissive: [f32; 3],
    /// Draws front and back sides when true.
    pub double_sided: bool,
}

impl Default for MaterialDef {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            metallic: 0.0,
            roughness: 1.0,
            emissive: [0.0; 3],
            double_sided: false,
        }
    }
}

impl MaterialDef {
    /// Checks that all material parameters are finite and physically within range.
    pub fn validate(&self) -> Result<(), ModelError> {
        if self
            .base_color
            .into_iter()
            .chain([self.metallic, self.roughness])
            .all(|value| (0.0..=1.0).contains(&value))
            && self
                .emissive
                .into_iter()
                .all(|value| value.is_finite() && value >= 0.0)
        {
            Ok(())
        } else {
            Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                "material factors must be finite and within their allowed ranges",
            ))
        }
    }
}
