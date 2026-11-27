use baozi_core::{ImageId, MaterialId, SamplerId, Scene, TextureId};
use baozi_import::{ImportError, try_reserve};

use crate::schema::{id, item};

pub(crate) fn update_ids(
    scene: &mut Scene,
    materials: &[Option<MaterialId>],
    textures: &[bool],
    samplers: &[bool],
) -> Result<(), ImportError> {
    let textures = compact_id_map(textures)?;
    let samplers = compact_id_map(samplers)?;
    let material_id = |source: MaterialId| {
        item(materials, source.index(), "material")?.ok_or_else(|| {
            ImportError::invalid_data("mesh references a material outside the selected scene")
        })
    };
    for primitive in scene
        .meshes
        .iter_mut()
        .flat_map(|mesh| &mut mesh.primitives)
    {
        if let Some(material) = &mut primitive.material {
            *material = material_id(*material)?;
        }
        for (_, material) in &mut primitive.material_variants {
            *material = material_id(*material)?;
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

pub(crate) fn image_projection(
    scene: &mut Scene,
    images: usize,
    thumbnail: Option<usize>,
) -> Result<Vec<bool>, ImportError> {
    let selected = selected(
        images,
        scene
            .textures
            .iter()
            .map(|texture| texture.image.index())
            .chain(thumbnail),
        "image",
    )?;
    let remap = compact_id_map(&selected)?;
    for texture in &mut scene.textures {
        texture.image = ImageId(remap[texture.image.index()]);
    }
    Ok(selected)
}

pub(crate) fn selected(
    count: usize,
    indices: impl IntoIterator<Item = usize>,
    name: &str,
) -> Result<Vec<bool>, ImportError> {
    let mut mask = Vec::new();
    try_reserve(&mut mask, count, "glTF appearance selection")?;
    mask.resize(count, false);
    for index in indices {
        *mask.get_mut(index).ok_or_else(|| {
            ImportError::invalid_data(format!("{name} index {index} is out of range"))
        })? = true;
    }
    Ok(mask)
}

fn compact_id_map(selected: &[bool]) -> Result<Vec<u32>, ImportError> {
    let mut remap = Vec::new();
    try_reserve(&mut remap, selected.len(), "glTF appearance IDs")?;
    remap.resize(selected.len(), 0);
    let mut next = 0;
    for (index, &keep) in selected.iter().enumerate() {
        if keep {
            remap[index] = id(next)?;
            next += 1;
        }
    }
    Ok(remap)
}
