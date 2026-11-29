use std::sync::Arc;

use baozi_core::{Primitive, Scene, TopologyKind, UvOrigin};

use crate::{ExportContext, ExportError};

use super::{layer::Layer, project::numbered_name};

mod image;
mod preview;
mod texture;

#[cfg(test)]
mod tests;

use image::Images;
use preview::Preview;
use texture::{Sources, Textures};

pub(super) struct Materials {
    pub(super) material_paths: Vec<String>,
    pub(super) images: Vec<(String, Arc<[u8]>)>,
}

pub(super) fn write(
    layer: &mut Layer,
    root: usize,
    scene: &Scene,
    package: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<Materials, ExportError> {
    ctx.check_cancelled()?;
    if scene.materials.is_empty() {
        return Ok(Materials {
            material_paths: Vec::new(),
            images: Vec::new(),
        });
    }
    let uses = textured_primitives(scene, ctx)?;
    let looks = layer.add_prim(Some(root), "Looks", "Scope");
    let mut material_paths = Vec::with_capacity(scene.materials.len());
    let mut images = Images::new(package);
    let flip_v = scene.space.uv_origin == Some(UvOrigin::TopLeft);
    for (index, material) in scene.materials.iter().enumerate() {
        ctx.check_cancelled()?;
        let converted = if flip_v && !material.bindings.is_empty() {
            let mut converted = material.clone();
            for binding in &mut converted.bindings {
                ctx.check_cancelled()?;
                // Match ConvertSpace before comparing bindings or folding the pivot.
                let transform = &mut binding.transform;
                transform.pivot.y = 1.0 - transform.pivot.y;
                transform.offset.y = -transform.offset.y;
                transform.rotation = -transform.rotation;
            }
            Some(converted)
        } else {
            None
        };
        let material = converted.as_ref().unwrap_or(material);
        let prim = layer.add_prim(
            Some(looks),
            numbered_name("Material", index, material.name.as_deref()),
            "Material",
        );
        layer.prims[prim].display_name(material.name.as_deref());
        material_paths.push(layer.path(prim));
        let location = format!("OpenUSD material {index}");
        let mut preview = Preview::read(material, &location, ctx)?;
        let mut textures = Textures::default();
        let sources = Sources {
            scene,
            primitives: &uses[index],
            material: index,
        };
        for binding in &material.bindings {
            ctx.check_cancelled()?;
            textures.add(&mut preview, binding, &sources, &mut images, ctx)?;
        }
        textures.write(layer, prim, &preview, scene, &mut images, ctx)?;
    }
    Ok(Materials {
        material_paths,
        images: images.entries,
    })
}

fn textured_primitives<'scene>(
    scene: &'scene Scene,
    ctx: &ExportContext<'_>,
) -> Result<Vec<Vec<&'scene Primitive>>, ExportError> {
    let mut uses = vec![Vec::new(); scene.materials.len()];
    if scene
        .materials
        .iter()
        .any(|material| !material.bindings.is_empty())
    {
        for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            ctx.check_cancelled()?;
            if let Some(id) = primitive.material
                && !scene[id].bindings.is_empty()
                && primitive.face_count() != 0
                && matches!(
                    primitive.topology,
                    TopologyKind::Triangles | TopologyKind::Polygons
                )
            {
                uses[id.index()].push(primitive);
            }
        }
    }
    Ok(uses)
}
