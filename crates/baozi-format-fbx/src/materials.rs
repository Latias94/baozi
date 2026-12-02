//! Route FBX materials to their shader profile or the legacy surface model.
//! Texture connections identify slots by property. Named UV sets can only be
//! resolved after the meshes that use each material have been projected.

use std::collections::HashMap;

use baozi_core::{Material, MaterialId, Scene};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::document::{Document, Object};
use crate::properties::PropertySet;
use crate::scene::reserve_map;
use crate::tree::reserve_one;
use crate::{copy_string, invalid};

mod inputs;
mod legacy;
mod profiles;
mod shader;
mod slots;
mod textures;
mod uv_sets;

use shader::{Classifier, Profile};
use textures::MaterialTextures;
use uv_sets::NamedUvSets;

#[derive(Default)]
pub(crate) struct Materials<'tree> {
    pub(crate) ids: HashMap<i64, MaterialId>,
    named_uv_sets: HashMap<MaterialId, (i64, NamedUvSets<'tree>)>,
}

impl Materials<'_> {
    pub(crate) fn resolve_uv_sets(
        mut self,
        scene: &mut Scene,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if self.named_uv_sets.is_empty() {
            return Ok(());
        }
        // A shared material stores one numeric UV slot per binding, so its
        // named channel must resolve to the same index on every user primitive.
        for (mesh_index, mesh) in scene.meshes.iter().enumerate() {
            context.check_cancelled()?;
            for primitive in &mesh.primitives {
                context.check_cancelled()?;
                let Some((source, sets)) = primitive
                    .material
                    .and_then(|id| self.named_uv_sets.get_mut(&id))
                else {
                    continue;
                };
                sets.observe(primitive, *source, mesh_index, context)?;
            }
        }
        for (id, (_, sets)) in self.named_uv_sets {
            sets.apply(&mut scene[id], context)?;
        }
        Ok(())
    }
}

pub(crate) fn read<'tree>(
    doc: &Document<'tree, '_>,
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Materials<'tree>, ImportError> {
    let mut materials = Materials::default();
    let mut textures = textures::Textures::default();
    let mut classifier = Classifier::default();
    for object in doc.objects("Material") {
        context.check_cancelled()?;
        let (material, uv_sets) = read_material(
            doc,
            object,
            &mut classifier,
            &mut textures,
            scene,
            budget,
            context,
        )?;
        let id = MaterialId::try_from(scene.materials.len())
            .map_err(|_| invalid("material ID exceeds u32"))?;
        reserve_one(&mut scene.materials, context)?;
        reserve_map(&mut materials.ids, budget, "FBX material IDs")?;
        scene.materials.push(material);
        materials.ids.insert(object.id, id);
        if !uv_sets.is_empty() {
            reserve_map(
                &mut materials.named_uv_sets,
                budget,
                "FBX named UV materials",
            )?;
            materials.named_uv_sets.insert(id, (object.id, uv_sets));
        }
    }
    Ok(materials)
}

fn read_material<'tree>(
    doc: &Document<'tree, '_>,
    object: Object<'tree, '_>,
    classifier: &mut Classifier<'tree>,
    textures: &mut textures::Textures<'tree>,
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<(Material, NamedUvSets<'tree>), ImportError> {
    let model = object
        .element
        .child("ShadingModel")
        .and_then(|n| n.text(0))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| object.subtype());
    let shader = classifier.classify(doc, object, model, budget, context)?;
    let phong = model.eq_ignore_ascii_case("phong");
    let template_name = if phong {
        "FbxSurfacePhong"
    } else {
        "FbxSurfaceLambert"
    };
    let template = doc.template("Material", Some(template_name));
    // Template values fill shader defaults but do not become user-authored
    // metadata on every material that inherits the template.
    let authored = PropertySet::new(object.element, None);
    let props = PropertySet::new(object.element, template);
    let mut material = Material::default();
    material.name = object
        .name()
        .map(|name| copy_string(name, context))
        .transpose()?;
    material.double_sided = props
        .integer_any(&["DoubleSided", "double_sided", "main|DoubleSided"])?
        .is_some_and(|value| value != 0);
    authored.capture_user_metadata(&mut material.metadata, budget, context)?;

    let mut textures = MaterialTextures::new(doc, object, textures, scene, budget);
    if shader.profile == Profile::Generic {
        // This Blender exporter routes Principled inputs through Phong slots.
        // The creator check avoids reinterpreting unrelated Phong materials.
        let blender = phong
            && doc
                .creator()
                .is_some_and(|name| name.starts_with("Blender (stable FBX IO)"));
        legacy::read(
            model,
            blender,
            object.element,
            template,
            &mut material,
            &mut textures,
            context,
        )?;
    } else {
        let template = doc
            .template("Material", Some("FbxSurfaceMaterial"))
            .or(template);
        profiles::read(&shader, template, &mut material, &mut textures, context)?;
    }
    Ok((material, textures.into_uv_sets()))
}

fn short_name(value: &str) -> &str {
    &value[..value
        .char_indices()
        .nth(80)
        .map_or(value.len(), |(end, _)| end)]
}
