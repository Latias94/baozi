//! Face metadata, semantic tags, material definitions, and planar texture projection.

use std::collections::BTreeMap;

use baozi_core::{
    AlphaMode, BlendMode, ClearcoatFactors, Material, PbrMetallicRoughness, PhysicsMaterial,
    ShadingModel, TextureId, TextureRole, TransmissionFactors,
};
use serde::{Deserialize, Serialize};

use crate::error::{ModelError, ModelErrorKind};
use crate::math::{
    IDENTITY, Mat4D, Vec3D, dot, is_finite, length, sub, transform_point, transform_vec,
};
use crate::texture::TextureSlotDef;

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
#[non_exhaustive]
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
        self.project_with_tangents(point, local_to_world, [self.u_axis, self.v_axis])
    }

    fn project_with_tangents(&self, point: Vec3D, mat: &Mat4D, tangents: [Vec3D; 2]) -> [f32; 2] {
        let offset = sub(point, self.origin);
        let axes = [self.u_axis, self.v_axis];
        std::array::from_fn(|i| {
            let scale = stretch(tangents[i], transform_vec(mat, tangents[i]));
            (dot(offset, axes[i]) * scale * self.texels_per_meter) as f32
        })
    }
}

fn stretch(tangent: Vec3D, placed: Vec3D) -> f64 {
    let magnitude = length(tangent);
    if magnitude == 0.0 {
        1.0
    } else {
        length(placed) / magnitude
    }
}

/// Part provenance in the owning mesh's origin namespace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum OriginSet {
    /// A source face which can inherit the name of its definition.
    #[default]
    Unassigned,
    /// Explicit origins. An empty list denotes intentionally originless geometry.
    Assigned(Vec<TagId>),
}

impl OriginSet {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Unassigned => 0,
            Self::Assigned(ids) => ids.len(),
        }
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
    /// Part provenance, independent of user-authored tags.
    pub origins: OriginSet,
    /// Optional planar texture projection in the source's coordinates.
    pub uv_basis: Option<PlanarUvBasis>,
    /// Texture density policy for planar projections.
    pub uv_scale_mode: UvScaleMode,
    /// Metric tangents of a placed world-density basis. A newly authored basis
    /// uses its projection axes as tangents until an affine placement separates them.
    pub uv_metric_tangents: Option<[Vec3D; 2]>,
}

impl FaceMeta {
    pub(crate) fn metric_uv(&self, point: Vec3D, mat: &Mat4D) -> Option<[f32; 2]> {
        let basis = self.uv_basis?;
        (self.uv_scale_mode == UvScaleMode::WorldTexelDensity).then(|| {
            basis.project_with_tangents(
                point,
                mat,
                self.uv_metric_tangents
                    .unwrap_or([basis.u_axis, basis.v_axis]),
            )
        })
    }

    pub(crate) fn place_uv_basis(
        &mut self,
        mat: &Mat4D,
        inverse: &Mat4D,
    ) -> Result<(), ModelError> {
        let Some(basis) = self.uv_basis else {
            return Ok(());
        };
        if *mat == IDENTITY {
            return Ok(());
        }
        let tangents = self
            .uv_metric_tangents
            .unwrap_or([basis.u_axis, basis.v_axis]);
        let placed = if self.uv_scale_mode == UvScaleMode::WorldTexelDensity {
            Some(tangents.map(|axis| transform_vec(mat, axis)))
        } else {
            None
        };
        let axes = [basis.u_axis, basis.v_axis];
        let [u_axis, v_axis] = std::array::from_fn(|i| {
            let scale = placed.map_or(1.0, |placed| stretch(tangents[i], placed[i]));
            std::array::from_fn(|j| {
                dot(axes[i], [inverse[0][j], inverse[1][j], inverse[2][j]]) * scale
            })
        });
        let origin = transform_point(mat, basis.origin);
        if ![origin, u_axis, v_axis].into_iter().all(is_finite)
            || !basis.texels_per_meter.is_finite()
            || placed.is_some_and(|axes| !axes.into_iter().all(is_finite))
        {
            return Err(ModelError::singular_transform(
                "transform produced a non-finite UV basis",
            ));
        }
        self.uv_basis = Some(PlanarUvBasis {
            origin,
            u_axis,
            v_axis,
            ..basis
        });
        self.uv_metric_tangents = placed;
        Ok(())
    }
}

/// Metallic-roughness material used by a recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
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
    /// Nonnegative emission multiplier. The default is `1`.
    #[serde(skip_serializing_if = "default_one")]
    pub emissive_strength: Option<f32>,
    /// Index of refraction, at least `1` or the glTF sentinel `0`. The default is `1.5`.
    #[serde(skip_serializing_if = "default_ior")]
    pub ior: Option<f32>,
    /// Fraction of light transmitted through the material, in `[0, 1]`.
    #[serde(skip_serializing_if = "default_zero")]
    pub transmission: Option<f32>,
    /// Clearcoat weight in `[0, 1]`.
    #[serde(skip_serializing_if = "default_zero")]
    pub clearcoat: Option<f32>,
    /// Clearcoat roughness in `[0, 1]`.
    #[serde(skip_serializing_if = "default_zero")]
    pub clearcoat_roughness: Option<f32>,
    /// Uses base color without scene lighting when true.
    #[serde(skip_serializing_if = "default_lit")]
    pub unlit: Option<bool>,
    /// Alpha coverage and blending. The default is opaque.
    #[serde(skip_serializing_if = "default_alpha")]
    pub alpha_mode: Option<AlphaModeDef>,
    /// sRGB base-color texture with linear alpha.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_color_texture: Option<TextureSlotDef>,
    /// Packed texture with metallic in blue and roughness in green.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metallic_roughness_texture: Option<TextureSlotDef>,
    /// RGB tangent-space normal texture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_texture: Option<TextureSlotDef>,
    /// Finite multiplier for the normal texture's tangent-plane components.
    #[serde(skip_serializing_if = "default_one")]
    pub normal_scale: Option<f32>,
    /// sRGB emissive texture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emissive_texture: Option<TextureSlotDef>,
    /// Linear ambient occlusion texture read from red.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occlusion_texture: Option<TextureSlotDef>,
    /// Occlusion texture strength in `[0, 1]`. The default is `1`.
    #[serde(skip_serializing_if = "default_one")]
    pub occlusion_strength: Option<f32>,
    /// Homogeneous density in kilograms per cubic meter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density_kg_m3: Option<f64>,
    /// Finite nonnegative static friction coefficient.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub static_friction: Option<f64>,
    /// Finite nonnegative dynamic friction coefficient.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic_friction: Option<f64>,
    /// Finite nonnegative resistance to twisting about the contact normal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torsional_friction: Option<f64>,
    /// Finite nonnegative resistance to rolling about the contact tangent axes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolling_friction: Option<f64>,
    /// Coefficient of restitution in `[0, 1]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restitution: Option<f64>,
}

impl Default for MaterialDef {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            metallic: 0.0,
            roughness: 1.0,
            emissive: [0.0; 3],
            double_sided: false,
            emissive_strength: None,
            ior: None,
            transmission: None,
            clearcoat: None,
            clearcoat_roughness: None,
            unlit: None,
            alpha_mode: None,
            base_color_texture: None,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: None,
            emissive_texture: None,
            occlusion_texture: None,
            occlusion_strength: None,
            density_kg_m3: None,
            static_friction: None,
            dynamic_friction: None,
            torsional_friction: None,
            rolling_friction: None,
            restitution: None,
        }
    }
}

impl MaterialDef {
    /// Checks that all material parameters are finite and physically within range.
    pub fn validate(&self) -> Result<(), ModelError> {
        let factors_valid = self
            .base_color
            .into_iter()
            .chain([self.metallic, self.roughness])
            .chain(
                [
                    self.transmission,
                    self.clearcoat,
                    self.clearcoat_roughness,
                    self.occlusion_strength,
                ]
                .into_iter()
                .flatten(),
            )
            .all(unit)
            && self
                .emissive
                .into_iter()
                .chain(self.emissive_strength)
                .all(nonnegative)
            && self
                .ior
                .is_none_or(|value| value.is_finite() && (value == 0.0 || value >= 1.0))
            && self.normal_scale.is_none_or(f32::is_finite)
            && self.alpha_mode.is_none_or(|mode| match mode {
                AlphaModeDef::Mask { cutoff } => nonnegative(cutoff),
                _ => true,
            });
        if !factors_valid {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                "material factors must be finite and within their allowed ranges",
            ));
        }
        if !self.physics().is_valid() {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                "material physics requires positive density, nonnegative friction, and restitution in [0, 1]",
            ));
        }
        for (_, slot) in self.texture_slots() {
            slot.validate()?;
        }
        Ok(())
    }

    fn physics(&self) -> PhysicsMaterial {
        let mut physics = PhysicsMaterial::default();
        physics.density_kg_m3 = self.density_kg_m3;
        physics.static_friction = self.static_friction;
        physics.dynamic_friction = self.dynamic_friction;
        physics.torsional_friction = self.torsional_friction;
        physics.rolling_friction = self.rolling_friction;
        physics.restitution = self.restitution;
        physics
    }

    /// Resolves textures and lowers PBR and physical properties to a scene material.
    pub fn lower(
        &self,
        name: &str,
        textures: &BTreeMap<String, TextureId>,
    ) -> Result<Material, ModelError> {
        self.validate().map_err(|error| error.at_material(name))?;
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
            base_color: self.base_color,
            metallic: self.metallic,
            roughness: self.roughness,
        });
        material.name = Some(name.to_owned());
        let physics = self.physics();
        material.physics = (!physics.is_empty()).then_some(physics);
        material.double_sided = self.double_sided;
        material.emissive = self.emissive;
        material.emissive_strength = self.emissive_strength.unwrap_or(1.0);
        material.ior = self.ior.filter(|&value| value != 1.5);
        material.alpha_mode = self.alpha_mode.unwrap_or_default().lower();
        if self.unlit == Some(true) {
            material.shading_model = ShadingModel::Unlit;
        }
        if !default_zero(&self.transmission) {
            material.transmission = self
                .transmission
                .map(|factor| TransmissionFactors { factor });
        }
        if !default_zero(&self.clearcoat) || !default_zero(&self.clearcoat_roughness) {
            material.clearcoat = Some(ClearcoatFactors {
                factor: self.clearcoat.unwrap_or_default(),
                roughness: self.clearcoat_roughness.unwrap_or_default(),
            });
        }
        material.bindings = Vec::with_capacity(self.binding_count());
        for (role, slot) in self.texture_slots() {
            let mut binding = slot
                .lower(role, textures)
                .map_err(|error| error.at_material(name))?;
            binding.strength = match role {
                TextureRole::Normal => self.normal_scale.unwrap_or(1.0),
                TextureRole::Occlusion => self.occlusion_strength.unwrap_or(1.0),
                _ => 1.0,
            };
            material.bindings.push(binding);
        }
        Ok(material)
    }

    pub(crate) fn binding_count(&self) -> usize {
        self.texture_slots().count()
    }

    fn texture_slots(&self) -> impl Iterator<Item = (TextureRole, &TextureSlotDef)> {
        [
            (TextureRole::BaseColor, &self.base_color_texture),
            (
                TextureRole::MetallicRoughness,
                &self.metallic_roughness_texture,
            ),
            (TextureRole::Normal, &self.normal_texture),
            (TextureRole::Emissive, &self.emissive_texture),
            (TextureRole::Occlusion, &self.occlusion_texture),
        ]
        .into_iter()
        .filter_map(|(role, slot)| slot.as_ref().map(|slot| (role, slot)))
    }
}

/// Alpha coverage and straight-alpha blending for a recipe material.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum AlphaModeDef {
    /// Ignore the sampled alpha.
    #[default]
    Opaque,
    /// Discard samples whose alpha is below the cutoff.
    Mask {
        /// Finite nonnegative cutoff, defaulting to `0.5`.
        #[serde(default = "mask_cutoff", skip_serializing_if = "default_cutoff")]
        cutoff: f32,
    },
    /// Composite with straight alpha.
    Blend,
}

impl AlphaModeDef {
    fn lower(self) -> AlphaMode {
        match self {
            Self::Opaque => AlphaMode::Opaque,
            Self::Mask { cutoff } => AlphaMode::Mask { cutoff },
            Self::Blend => AlphaMode::Blend(BlendMode::Alpha),
        }
    }
}

fn unit(value: f32) -> bool {
    (0.0..=1.0).contains(&value)
}

fn nonnegative(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}

fn default_zero(value: &Option<f32>) -> bool {
    value.unwrap_or_default() == 0.0
}

fn default_one(value: &Option<f32>) -> bool {
    value.unwrap_or(1.0) == 1.0
}

fn default_ior(value: &Option<f32>) -> bool {
    value.unwrap_or(1.5) == 1.5
}

fn default_lit(value: &Option<bool>) -> bool {
    !value.unwrap_or_default()
}

fn default_alpha(value: &Option<AlphaModeDef>) -> bool {
    value.unwrap_or_default() == AlphaModeDef::Opaque
}

fn mask_cutoff() -> f32 {
    0.5
}

fn default_cutoff(value: &f32) -> bool {
    *value == mask_cutoff()
}
