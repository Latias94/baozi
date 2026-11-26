use baozi_core::{ImageId, MaterialId, SamplerId, Scene, TextureId};
use baozi_import::{ImportContext, ImportError};

use crate::schema::{id, item};

pub(crate) fn retain_selected(
    scene: &mut Scene,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut materials = vec![false; scene.materials.len()];
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        if let Some(material) = primitive.material {
            mark(&mut materials, material.index(), "material")?;
        }
    }
    let mut textures = vec![false; scene.textures.len()];
    for (material, selected) in scene.materials.iter().zip(&materials) {
        if *selected {
            for binding in &material.bindings {
                mark(&mut textures, binding.texture.index(), "texture")?;
            }
        }
    }
    let mut samplers = vec![false; scene.samplers.len()];
    for (texture, selected) in scene.textures.iter().zip(&textures) {
        if *selected && let Some(sampler) = texture.sampler {
            mark(&mut samplers, sampler.index(), "sampler")?;
        }
    }
    ctx.check_cancelled()?;
    let materials = retain(&mut scene.materials, &materials)?;
    let textures = retain(&mut scene.textures, &textures)?;
    let samplers = retain(&mut scene.samplers, &samplers)?;
    for primitive in scene
        .meshes
        .iter_mut()
        .flat_map(|mesh| &mut mesh.primitives)
    {
        if let Some(material) = &mut primitive.material {
            *material = MaterialId(*item(&materials, material.index(), "material")?);
        }
    }
    for material in &mut scene.materials {
        for binding in &mut material.bindings {
            binding.texture = TextureId(*item(&textures, binding.texture.index(), "texture")?);
        }
    }
    for texture in &mut scene.textures {
        if let Some(sampler) = &mut texture.sampler {
            *sampler = SamplerId(*item(&samplers, sampler.index(), "sampler")?);
        }
    }
    Ok(())
}

pub(crate) fn image_projection(scene: &mut Scene, images: usize) -> Result<Vec<bool>, ImportError> {
    let mut selected = vec![false; images];
    for texture in &scene.textures {
        mark(&mut selected, texture.image.index(), "image")?;
    }
    let mut index = 0;
    let mut remap = vec![0; images];
    for (source, selected) in selected.iter().enumerate() {
        if *selected {
            remap[source] = id(index)?;
            index += 1;
        }
    }
    for texture in &mut scene.textures {
        texture.image = ImageId(remap[texture.image.index()]);
    }
    Ok(selected)
}

fn mark(selected: &mut [bool], index: usize, name: &str) -> Result<(), ImportError> {
    *selected.get_mut(index).ok_or_else(|| {
        ImportError::invalid_data(format!("{name} index {index} is out of range"))
    })? = true;
    Ok(())
}

fn retain<T>(arena: &mut Vec<T>, selected: &[bool]) -> Result<Vec<u32>, ImportError> {
    let mut remap = vec![0; selected.len()];
    let mut next = 0;
    for (index, &keep) in selected.iter().enumerate() {
        if keep {
            remap[index] = id(next)?;
            next += 1;
        }
    }
    let mut flags = selected.iter().copied();
    arena.retain(|_| flags.next().unwrap_or(false));
    Ok(remap)
}
