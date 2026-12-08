use baozi_core::SharedBytes;
use baozi_core::{LogicalMesh, Scene, UvOrigin};

use baozi_export::{ExportContext, ExportError};

use super::{
    UsdExportOptions,
    geometry::{self, UvWidth},
    layer::Layer,
    physics,
    project::numbered_name,
};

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
    pub(super) images: Vec<(String, SharedBytes)>,
}

pub(super) fn write<'scene>(
    layer: &mut Layer,
    root: usize,
    scene: &'scene Scene,
    meshes: impl IntoIterator<Item = (&'scene LogicalMesh, bool)>,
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
    let uv_sets = texture_uv_sets(scene, meshes, ctx)?;
    let looks = layer.add_prim(Some(root), "Looks", "Scope");
    let mut material_paths = Vec::with_capacity(scene.materials.len());
    let mut images = Images::new(package);
    let flip_v = scene.space.uv_origin == Some(UvOrigin::TopLeft);
    let include_physics = ctx
        .option::<UsdExportOptions>()
        .is_none_or(|options| options.include_physics);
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
        if include_physics && let Some(physical) = material.physics {
            physics::material(&mut layer.prims[prim], physical, scene.space, ctx)?;
        }
        material_paths.push(layer.path(prim));
        let location = format!("OpenUSD material {index}");
        let mut preview = Preview::read(material, &location, ctx)?;
        let mut textures = Textures::default();
        let sources = Sources {
            scene,
            uv_sets: uv_sets[index].as_deref(),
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

fn texture_uv_sets<'scene>(
    scene: &'scene Scene,
    meshes: impl IntoIterator<Item = (&'scene LogicalMesh, bool)>,
    ctx: &ExportContext<'_>,
) -> Result<Vec<Option<Vec<bool>>>, ExportError> {
    let mut sets: Vec<Option<Vec<bool>>> = vec![None; scene.materials.len()];
    if !scene
        .materials
        .iter()
        .any(|material| !material.bindings.is_empty())
    {
        return Ok(sets);
    }
    for (mesh, deforming) in meshes {
        ctx.check_cancelled()?;
        let mut widths = None;
        for primitive in &mesh.primitives {
            ctx.check_cancelled()?;
            if let Some(id) = primitive.material
                && !scene[id].bindings.is_empty()
                && geometry::is_surface(primitive)
            {
                let widths = match &mut widths {
                    Some(widths) => widths,
                    slot => slot.insert(geometry::uv_widths(
                        mesh.primitives
                            .iter()
                            .filter(|part| geometry::projects_primitive(part, deforming)),
                        ctx,
                    )?),
                };
                let count = primitive.texcoords.len();
                let projected_2d = widths
                    .iter()
                    .take(count)
                    .map(|width| *width == UvWidth::Two);
                match &mut sets[id.index()] {
                    Some(common) => {
                        common.truncate(count);
                        for (valid, projected_2d) in common.iter_mut().zip(projected_2d) {
                            *valid &= projected_2d;
                        }
                    }
                    slot => *slot = Some(projected_2d.collect()),
                }
            }
        }
    }
    Ok(sets)
}
