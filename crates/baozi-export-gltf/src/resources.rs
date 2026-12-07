use baozi_core::{AnimationTarget, GltfAnimationPointer, GltfPointerHost, Mat4, Scene};
use baozi_export::{ExportContext, ExportError};

use super::geometry::MeshUsage;

#[derive(Default)]
pub(super) struct ResourceIndices {
    pub has_collision_only_instances: bool,
    pub materials: Vec<Option<usize>>,
    pub variants: Vec<Option<usize>>,
    pub textures: Vec<bool>,
    pub images: Vec<Option<usize>>,
    pub samplers: Vec<Option<usize>>,
    pub skins: Vec<Option<usize>>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Reachability {
    #[default]
    Unreferenced,
    CollisionOnly,
    Retained,
}

impl Reachability {
    fn from_visual(visual: bool) -> Self {
        if visual {
            Self::Retained
        } else {
            Self::CollisionOnly
        }
    }

    fn mark(&mut self, usage: Self) {
        *self = (*self).max(usage);
    }

    fn is_retained(self, keep_unreferenced: bool) -> bool {
        self == Self::Retained || (keep_unreferenced && self == Self::Unreferenced)
    }
}

impl ResourceIndices {
    pub(super) fn select(
        scene: &Scene,
        meshes: &[MeshUsage],
        ctx: &ExportContext<'_>,
    ) -> Result<Self, ExportError> {
        let mut materials = vec![Reachability::default(); scene.materials.len()];
        let mut variants = vec![Reachability::default(); scene.material_variants.len()];
        let mut textures = vec![Reachability::default(); scene.textures.len()];
        let mut images = vec![Reachability::default(); scene.images.len()];
        let mut samplers = vec![Reachability::default(); scene.samplers.len()];
        let mut skins = vec![Reachability::default(); scene.skins.len()];
        let mut has_collision_only_instances = false;

        for (mesh, usage) in scene.meshes.iter().zip(meshes) {
            let usage = Reachability::from_visual(usage.is_visual());
            for primitive in &mesh.primitives {
                ctx.check_cancelled()?;
                if let Some(material) = primitive.material {
                    materials[material.index()].mark(usage);
                }
                for &(variant, material) in &primitive.material_variants {
                    variants[variant.index()].mark(usage);
                    materials[material.index()].mark(usage);
                }
            }
        }
        for instance in &scene.mesh_instances {
            ctx.check_cancelled()?;
            let visual = instance.collision_role.is_visual();
            has_collision_only_instances |= !visual;
            if let Some(skin) = instance.skin {
                skins[skin.index()].mark(Reachability::from_visual(visual));
            }
        }
        // A material with its own visual animation can also be exported independently.
        for channel in scene.animations.iter().flat_map(|clip| &clip.channels) {
            ctx.check_cancelled()?;
            if let AnimationTarget::Pointer(path) = &channel.target
                && let Some(GltfPointerHost::Material(id)) =
                    GltfAnimationPointer::parse(path).map(GltfAnimationPointer::host)
                && materials[id.index()] == Reachability::Unreferenced
            {
                materials[id.index()] = Reachability::Retained;
            }
        }
        if let Some(avatar) = scene.vrm.as_ref().and_then(|vrm| vrm.avatar.as_ref()) {
            for material in avatar.referenced_materials() {
                ctx.check_cancelled()?;
                materials[material.index()] = Reachability::Retained;
            }
            for image in avatar.referenced_images() {
                images[image.index()] = Reachability::Retained;
            }
        }

        // Keep unreferenced resources intact on pure-visual scenes; when collision-only
        // proxies are filtered out, export only resources reachable from visual content.
        let keep_unreferenced = !has_collision_only_instances;
        for (material, &usage) in scene.materials.iter().zip(&materials) {
            ctx.check_cancelled()?;
            let usage = Reachability::from_visual(usage.is_retained(keep_unreferenced));
            for binding in &material.bindings {
                textures[binding.texture.index()].mark(usage);
            }
        }
        for (texture, &usage) in scene.textures.iter().zip(&textures) {
            ctx.check_cancelled()?;
            let usage = Reachability::from_visual(usage.is_retained(keep_unreferenced));
            images[texture.image.index()].mark(usage);
            if let Some(sampler) = texture.sampler {
                samplers[sampler.index()].mark(usage);
            }
        }

        Ok(Self {
            has_collision_only_instances,
            materials: compact_indices(materials, keep_unreferenced),
            variants: compact_indices(variants, keep_unreferenced),
            textures: textures
                .into_iter()
                .map(|usage| usage.is_retained(keep_unreferenced))
                .collect(),
            images: compact_indices(images, keep_unreferenced),
            samplers: compact_indices(samplers, keep_unreferenced),
            skins: compact_indices(skins, keep_unreferenced),
        })
    }

    pub(super) fn omits_material_pointer(&self, pointer: GltfAnimationPointer) -> bool {
        matches!(pointer.host(), GltfPointerHost::Material(id) if self.materials.get(id.index()) == Some(&None))
    }

    pub(super) fn clear_omitted_conversion_data(
        &self,
        scene: &mut Scene,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        // Preserve the source IDs and keep references in the working copy valid.
        for (material, index) in scene.materials.iter_mut().zip(&self.materials) {
            ctx.check_cancelled()?;
            if index.is_none() {
                *material = Default::default();
            }
        }
        for (skin, index) in scene.skins.iter_mut().zip(&self.skins) {
            ctx.check_cancelled()?;
            if index.is_none() {
                skin.joints.truncate(1);
                skin.inverse_bind_matrices.clear();
                skin.inverse_bind_matrices.push(Mat4::IDENTITY);
            }
        }
        for instance in &mut scene.mesh_instances {
            ctx.check_cancelled()?;
            if !instance.collision_role.is_visual() {
                instance.instance_transforms = None;
                instance.skin = None;
            }
        }
        Ok(())
    }
}

fn compact_indices(reachability: Vec<Reachability>, keep_unreferenced: bool) -> Vec<Option<usize>> {
    let mut next = 0;
    reachability
        .into_iter()
        .map(|usage| {
            usage.is_retained(keep_unreferenced).then(|| {
                let index = next;
                next += 1;
                index
            })
        })
        .collect()
}
