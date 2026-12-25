use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    mem::discriminant,
};

use baozi_core::*;

use super::{
    float_scale::{canonical_f32_bits as f32_bits, canonical_f64_bits as f64_bits},
    scene_references::{animation_pointers, has_opaque_pointer_animation, is_pinned},
    topology::checkpoint,
    vertex_map::{filled, reserved},
};
use crate::{PassContext, PostProcessError, PostProcessPass, context::ArenaEdit};

/// Deduplicates structurally identical materials and optionally compacts unused appearance resources.
/// Names, authored metadata, binding order, and independent VRM expression and animation targets
/// are preserved. A merged material keeps its source index only when the inputs share that index.
/// Animated and pinned materials survive pruning and keep distinct IDs. Pinned images and
/// VRM thumbnails survive pruning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct RemoveRedundantMaterials {
    /// Whether to remove unused materials and the appearance resources they reference.
    pub prune_unused: bool,
}

impl RemoveRedundantMaterials {
    /// Sets `prune_unused`.
    #[must_use]
    pub const fn with_prune_unused(mut self, value: bool) -> Self {
        self.prune_unused = value;
        self
    }
}

impl Default for RemoveRedundantMaterials {
    fn default() -> Self {
        Self { prune_unused: true }
    }
}

impl PostProcessPass for RemoveRedundantMaterials {
    fn name(&self) -> &'static str {
        "remove_redundant_materials"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        if has_opaque_pointer_animation(scene, context)? {
            context.warn(
                self.name(),
                "preserved appearance IDs targeted by opaque animation pointers",
            );
            return Ok(());
        }
        let protected = protected_materials(scene, context)?;
        let mut live = reserved(protected.len())?;
        live.extend(protected.iter().map(|keep| *keep || !self.prune_unused));
        for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            context.check_cancelled()?;
            for id in primitive
                .material
                .iter()
                .chain(primitive.material_variants.iter().map(|(_, id)| id))
            {
                mark(&mut live, id.index(), "material")?;
            }
        }

        let mut materials = filled(live.len(), None)?;
        let mut keys = HashMap::new();
        keys.try_reserve(live.iter().filter(|&&used| used).count())?;
        let mut provenance = reserved(live.len())?;
        let mut retained = 0;
        for (index, (material, used)) in scene.materials.iter().zip(&mut live).enumerate() {
            checkpoint(Some(context), index)?;
            if !*used {
                continue;
            }
            let next = MaterialId(appearance_id(retained)?);
            let id = if protected[index] {
                next
            } else {
                *keys.entry(MaterialKey(material)).or_insert(next)
            };
            *used = next == id;
            if *used {
                provenance.push(material.source_index);
                retained += 1;
            } else if provenance[id.index()] != material.source_index {
                provenance[id.index()] = None;
            }
            materials[index] = Some(id);
        }

        let resources = self
            .prune_unused
            .then(|| ResourceEdits::new(scene, &live, false, context))
            .transpose()?;
        AppearanceEdits {
            live,
            materials,
            resources,
        }
        .apply(scene, context, |_, _, _| false)?;
        for (material, source_index) in scene.materials.iter_mut().zip(provenance) {
            material.source_index = source_index;
        }
        Ok(())
    }
}

pub(super) fn protected_materials(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Vec<bool>, PostProcessError> {
    let mut protected = filled(scene.materials.len(), false)?;
    if let Some(vrm) = &scene.vrm {
        for (index, id) in vrm.referenced_materials().enumerate() {
            checkpoint(Some(context), index)?;
            if let Some(keep) = protected.get_mut(id.index()) {
                *keep = true;
            }
        }
    }
    for (index, pointer) in animation_pointers(scene).enumerate() {
        checkpoint(Some(context), index)?;
        if let Some(GltfPointerHost::Material(id)) =
            GltfAnimationPointer::parse(pointer).map(GltfAnimationPointer::host)
        {
            mark(&mut protected, id.index(), "animated material")?;
        }
    }
    for (index, material) in scene.materials.iter().enumerate() {
        checkpoint(Some(context), index)?;
        protected[index] |= is_pinned(&material.metadata);
    }
    Ok(protected)
}

pub(super) struct AppearanceEdits {
    live: Vec<bool>,
    materials: Vec<Option<MaterialId>>,
    resources: Option<ResourceEdits>,
}

impl AppearanceEdits {
    pub(super) fn prune_replaced(
        scene: &Scene,
        live: Vec<bool>,
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
        let materials = compact_ids(&live)?;
        let resources = Some(ResourceEdits::new(scene, &live, true, context)?);
        Ok(Self {
            live,
            materials,
            resources,
        })
    }

    pub(super) fn next_material(&self) -> Result<MaterialId, PostProcessError> {
        appearance_id(self.live.iter().filter(|&&used| used).count()).map(MaterialId)
    }

    pub(super) fn apply(
        self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
        mut replace_draw_material: impl FnMut(usize, usize, &mut Primitive) -> bool,
    ) -> Result<(), PostProcessError> {
        let Self {
            live,
            materials,
            resources,
        } = self;
        context.check_cancelled()?;
        if let Some(vrm) = &mut scene.vrm {
            vrm.remap_references(
                Some,
                |id| materials.get(id.index()).copied().flatten(),
                |id| {
                    resources.as_ref().map_or(Some(id), |resources| {
                        resources.images.get(id.index()).copied().flatten()
                    })
                },
            )?;
        }
        for (mesh, logical_mesh) in scene.meshes.iter_mut().enumerate() {
            for (draw, primitive) in logical_mesh.primitives.iter_mut().enumerate() {
                if !replace_draw_material(mesh, draw, primitive)
                    && let Some(id) = &mut primitive.material
                {
                    *id = materials[id.index()].expect("referenced material is retained");
                }
                for (_, id) in &mut primitive.material_variants {
                    *id = materials[id.index()].expect("referenced material is retained");
                }
            }
        }
        retain(&mut scene.materials, live);
        if scene.materials.len() != materials.len() {
            for channel in scene
                .animations
                .iter_mut()
                .flat_map(|clip| &mut clip.channels)
            {
                let AnimationTarget::Pointer(text) = &mut channel.target else {
                    continue;
                };
                let Some(pointer) = GltfAnimationPointer::parse(text) else {
                    continue;
                };
                if let GltfPointerHost::Material(id) = pointer.host() {
                    let mapped = materials[id.index()].expect("animated material is retained");
                    if mapped != id
                        && let Some(pointer) = pointer.with_host(GltfPointerHost::Material(mapped))
                    {
                        *text = pointer.to_string();
                    }
                }
            }
            context.record_arena_edit(ArenaEdit::Materials(materials));
        }
        if let Some(resources) = resources {
            let image_count = scene.images.len();
            let images = resources.apply(scene);
            if scene.images.len() != image_count {
                context.record_arena_edit(ArenaEdit::Images(images));
            }
        }
        Ok(())
    }
}

struct ResourceEdits {
    textures: Vec<Option<u32>>,
    samplers: Vec<Option<u32>>,
    images: Vec<Option<ImageId>>,
}

impl ResourceEdits {
    fn new(
        scene: &Scene,
        materials: &[bool],
        keep_unrelated: bool,
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
        let mut textures = filled(scene.textures.len(), keep_unrelated)?;
        let mut samplers = filled(scene.samplers.len(), keep_unrelated)?;
        let mut images = filled(scene.images.len(), keep_unrelated)?;
        if keep_unrelated {
            // Only the resources of replaced materials can become newly unused.
            for (material, &keep) in scene.materials.iter().zip(materials) {
                context.check_cancelled()?;
                if !keep {
                    for binding in &material.bindings {
                        textures[binding.texture.index()] = false;
                    }
                }
            }
            for (texture, &keep) in scene.textures.iter().zip(&textures) {
                context.check_cancelled()?;
                if !keep {
                    images[texture.image.index()] = false;
                    if let Some(sampler) = texture.sampler {
                        samplers[sampler.index()] = false;
                    }
                }
            }
        }
        if let Some(vrm) = &scene.vrm {
            for (index, id) in vrm.referenced_images().enumerate() {
                checkpoint(Some(context), index)?;
                if let Some(keep) = images.get_mut(id.index()) {
                    *keep = true;
                }
            }
        }
        for (index, (keep, image)) in images.iter_mut().zip(&scene.images).enumerate() {
            checkpoint(Some(context), index)?;
            *keep |= is_pinned(&image.metadata);
        }
        for (material, &keep) in scene.materials.iter().zip(materials) {
            context.check_cancelled()?;
            if keep {
                for binding in &material.bindings {
                    mark(&mut textures, binding.texture.index(), "texture")?;
                }
            }
        }
        for (texture, &keep) in scene.textures.iter().zip(&textures) {
            context.check_cancelled()?;
            if keep {
                mark(&mut images, texture.image.index(), "image")?;
                if let Some(sampler) = texture.sampler {
                    mark(&mut samplers, sampler.index(), "sampler")?;
                }
            }
        }
        Ok(Self {
            textures: compact_ids(&textures)?,
            samplers: compact_ids(&samplers)?,
            images: compact_ids(&images)?,
        })
    }

    fn apply(self, scene: &mut Scene) -> Vec<Option<ImageId>> {
        for binding in scene
            .materials
            .iter_mut()
            .flat_map(|material| &mut material.bindings)
        {
            binding.texture =
                TextureId(self.textures[binding.texture.index()].expect("used texture"));
        }
        retain(
            &mut scene.textures,
            self.textures.into_iter().map(|id| id.is_some()),
        );
        for texture in &mut scene.textures {
            texture.image = self.images[texture.image.index()].expect("used image");
            texture.sampler = texture
                .sampler
                .map(|id| SamplerId(self.samplers[id.index()].expect("used sampler")));
        }
        retain(
            &mut scene.samplers,
            self.samplers.into_iter().map(|id| id.is_some()),
        );
        retain(&mut scene.images, self.images.iter().map(Option::is_some));
        self.images
    }
}

fn mark(used: &mut [bool], index: usize, arena: &str) -> Result<(), PostProcessError> {
    *used
        .get_mut(index)
        .ok_or_else(|| PostProcessError::invalid(format!("invalid {arena} ID {index}")))? = true;
    Ok(())
}

pub(super) fn appearance_id(index: usize) -> Result<u32, PostProcessError> {
    u32::try_from(index).map_err(|_| PostProcessError::invalid("appearance arena exceeds u32 IDs"))
}

fn compact_ids<Id: From<u32>>(keep: &[bool]) -> Result<Vec<Option<Id>>, PostProcessError> {
    let mut output = reserved(keep.len())?;
    let mut next = 0;
    for &keep in keep {
        output.push(
            keep.then(|| appearance_id(next).map(Id::from))
                .transpose()?,
        );
        next += usize::from(keep);
    }
    Ok(output)
}

fn retain<T>(values: &mut Vec<T>, keep: impl IntoIterator<Item = bool>) {
    let mut keep = keep.into_iter();
    values.retain(|_| keep.next().expect("one entry per arena ID"));
}

pub(super) struct MaterialKey<'a>(pub(super) &'a Material);

impl PartialEq for MaterialKey<'_> {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0, other.0);
        // Keep a key with NaN metadata reflexive.
        std::ptr::eq(a, b)
            || (a.name == b.name
                && a.shading_model == b.shading_model
                && a.alpha_mode == b.alpha_mode
                && a.double_sided == b.double_sided
                && a.pbr_metallic_roughness == b.pbr_metallic_roughness
                && a.pbr_specular_glossiness == b.pbr_specular_glossiness
                && a.legacy == b.legacy
                && a.emissive == b.emissive
                && a.emissive_strength == b.emissive_strength
                && a.ior == b.ior
                && a.dispersion == b.dispersion
                && a.specular == b.specular
                && a.clearcoat == b.clearcoat
                && a.transmission == b.transmission
                && a.diffuse_transmission == b.diffuse_transmission
                && a.volume == b.volume
                && a.sheen == b.sheen
                && a.anisotropy == b.anisotropy
                && a.iridescence == b.iridescence
                && a.toon == b.toon
                && a.physics.map(physics_bits) == b.physics.map(physics_bits)
                && a.bindings == b.bindings
                && a.metadata == b.metadata)
    }
}

impl Eq for MaterialKey<'_> {}

pub(super) fn physics_bits(physics: PhysicsMaterial) -> [Option<u64>; 4] {
    [
        physics.density_kg_m3,
        physics.static_friction,
        physics.dynamic_friction,
        physics.restitution,
    ]
    .map(|value| value.map(f64_bits))
}

impl Hash for MaterialKey<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let Material {
            name,
            shading_model,
            alpha_mode,
            double_sided,
            pbr_metallic_roughness,
            pbr_specular_glossiness,
            legacy,
            emissive,
            emissive_strength,
            ior,
            dispersion,
            specular,
            clearcoat,
            transmission,
            diffuse_transmission,
            volume,
            sheen,
            anisotropy,
            iridescence,
            toon,
            physics,
            bindings,
            metadata,
            ..
        } = self.0;
        name.hash(state);
        shading_model.hash(state);
        discriminant(alpha_mode).hash(state);
        match *alpha_mode {
            AlphaMode::Mask { cutoff } => f32_bits(cutoff).hash(state),
            AlphaMode::Blend(mode) => mode.hash(state),
            _ => (),
        }
        double_sided.hash(state);
        pbr_metallic_roughness
            .map(|f| {
                (
                    f.base_color.map(f32_bits),
                    f32_bits(f.metallic),
                    f32_bits(f.roughness),
                )
            })
            .hash(state);
        pbr_specular_glossiness
            .map(|f| {
                (
                    f.diffuse.map(f32_bits),
                    f.specular.map(f32_bits),
                    f32_bits(f.glossiness),
                )
            })
            .hash(state);
        legacy
            .map(|f| {
                (
                    f.ambient.map(f32_bits),
                    f.diffuse.map(f32_bits),
                    f.specular.map(f32_bits),
                    f.emissive.map(f32_bits),
                    f32_bits(f.shininess),
                    f32_bits(f.opacity),
                    f.optical_density.map(f32_bits),
                )
            })
            .hash(state);
        emissive.map(f32_bits).hash(state);
        f32_bits(*emissive_strength).hash(state);
        ior.map(f32_bits).hash(state);
        dispersion.map(f32_bits).hash(state);
        specular
            .map(|f| (f32_bits(f.factor), f.color.map(f32_bits)))
            .hash(state);
        clearcoat
            .map(|f| (f32_bits(f.factor), f32_bits(f.roughness)))
            .hash(state);
        transmission.map(|f| f32_bits(f.factor)).hash(state);
        diffuse_transmission
            .map(|f| (f32_bits(f.factor), f.color.map(f32_bits)))
            .hash(state);
        volume
            .map(|f| {
                (
                    f32_bits(f.thickness),
                    f.attenuation_distance.map(f32_bits),
                    f.attenuation_color.map(f32_bits),
                )
            })
            .hash(state);
        sheen
            .map(|f| (f.color.map(f32_bits), f32_bits(f.roughness)))
            .hash(state);
        anisotropy
            .map(|f| (f32_bits(f.strength), f32_bits(f.rotation)))
            .hash(state);
        iridescence
            .map(|f| {
                (
                    f32_bits(f.factor),
                    f32_bits(f.ior),
                    f32_bits(f.thickness_min),
                    f32_bits(f.thickness_max),
                )
            })
            .hash(state);
        toon.map(|f| {
            (
                (
                    f.shade_color.map(f32_bits),
                    f32_bits(f.shading_shift),
                    f32_bits(f.shading_toony),
                    f32_bits(f.gi_equalization),
                    f.matcap_color.map(f32_bits),
                    f.rim_color.map(f32_bits),
                    f32_bits(f.rim_fresnel_power),
                    f32_bits(f.rim_lift),
                    f32_bits(f.rim_lighting_mix),
                ),
                (
                    f.outline_width_mode,
                    f32_bits(f.outline_width),
                    f.outline_color.map(f32_bits),
                    f32_bits(f.outline_lighting_mix),
                    f.transparent_with_z_write,
                    f.render_queue_offset,
                    f32_bits(f.uv_animation_scroll_x),
                    f32_bits(f.uv_animation_scroll_y),
                    f32_bits(f.uv_animation_rotation),
                ),
            )
        })
        .hash(state);
        physics.map(physics_bits).hash(state);
        bindings.len().hash(state);
        for binding in bindings {
            let TextureBinding {
                texture,
                role,
                blend_op,
                transform,
                uv_set,
                swizzle,
                color_interpretation,
                strength,
                ..
            } = binding;
            let TextureTransform {
                offset,
                rotation,
                scale,
                pivot,
            } = transform;
            (
                texture,
                role,
                blend_op,
                uv_set,
                swizzle,
                color_interpretation,
            )
                .hash(state);
            (
                offset.to_array().map(f32_bits),
                f32_bits(*rotation),
                scale.to_array().map(f32_bits),
                pivot.to_array().map(f32_bits),
                f32_bits(*strength),
            )
                .hash(state);
        }
        for (name, value) in metadata.iter() {
            name.hash(state);
            hash_metadata(value, state);
        }
    }
}

fn hash_metadata_map(metadata: &MetadataMap, state: &mut impl Hasher) {
    metadata.len().hash(state);
    for (name, value) in metadata {
        name.hash(state);
        hash_metadata(value, state);
    }
}

fn hash_metadata(value: &MetadataValue, state: &mut impl Hasher) {
    use MetadataValue::*;
    discriminant(value).hash(state);
    match value {
        Bool(v) => v.hash(state),
        Int(v) => v.hash(state),
        Uint(v) => v.hash(state),
        Float(v) => f64_bits(*v).hash(state),
        String(v) => v.hash(state),
        Bytes(v) => v.hash(state),
        Vec2(v) => v.map(f32_bits).hash(state),
        Vec3(v) => v.map(f32_bits).hash(state),
        Vec4(v) => v.map(f32_bits).hash(state),
        Mat4(v) => v.map(|row| row.map(f32_bits)).hash(state),
        Array(v) => {
            v.len().hash(state);
            for value in v {
                hash_metadata(value, state);
            }
        }
        Map(v) => hash_metadata_map(v, state),
        _ => (),
    }
}
