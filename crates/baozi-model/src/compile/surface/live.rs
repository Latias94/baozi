use baozi_core::{
    AnimationTarget, GltfAnimationPointer, GltfPointerHost, ImageData, ImageId, Scene, TextureId,
};

use crate::ModelLedger;
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::ops::surface_atlas::buffer;

// Geometry edits can replace materials after their surface stacks have been sampled.
// Keep authored and imported assets, and compact only unreferenced surface atlases.
pub(in crate::compile) fn retain_live_atlases(
    scene: &mut Scene,
    baked: Vec<TextureId>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if baked.is_empty() {
        return Ok(());
    }
    let materials = live_materials(scene, ledger, control)?;
    let mut textures = buffer(scene.textures.len(), ledger)?;
    textures.resize(scene.textures.len(), Some(0));
    let baked_bytes = baked.len() * size_of::<TextureId>();
    for id in baked {
        textures[id.index()] = None;
    }
    ledger.release_memory(baked_bytes);
    for (material, &live) in scene.materials.iter().zip(&materials) {
        control.check()?;
        if live {
            ledger.charge_work(material.bindings.len())?;
            for binding in &material.bindings {
                textures[binding.texture.index()] = Some(0);
            }
        }
    }
    let material_bytes = materials.len() * size_of::<bool>();
    drop(materials);
    ledger.release_memory(material_bytes);

    let texture_bytes = textures.len() * size_of::<Option<u32>>();
    if textures.iter().all(Option::is_some) {
        drop(textures);
        ledger.release_memory(texture_bytes);
        return Ok(());
    }
    ledger.charge_work(scene.textures.len())?;
    ledger.charge_work(scene.images.len())?;
    let mut images = buffer(scene.images.len(), ledger)?;
    images.resize(scene.images.len(), Some(0));
    for (texture, slot) in scene.textures.iter().zip(&textures) {
        if slot.is_none() {
            images[texture.image.index()] = None;
        }
    }

    compact(&mut scene.textures, &mut textures, |_| {});
    for texture in &scene.textures {
        images[texture.image.index()] = Some(0);
    }
    let thumbnail = scene
        .vrm
        .as_mut()
        .and_then(|vrm| vrm.avatar.as_mut())
        .and_then(|avatar| avatar.meta.as_mut())
        .and_then(|meta| meta.thumbnail_image.as_mut());
    if let Some(id) = thumbnail.as_deref() {
        images[id.index()] = Some(0);
    }
    compact(&mut scene.images, &mut images, |image| {
        if let ImageData::Encoded { bytes, .. } = &image.data {
            ledger.release_texture_bytes(bytes.len());
        }
    });
    if let Some(id) = thumbnail {
        *id = ImageId(images[id.index()].expect("retained thumbnail"));
    }
    for texture in &mut scene.textures {
        texture.image = ImageId(images[texture.image.index()].expect("retained texture image"));
    }
    for material in &mut scene.materials {
        control.check()?;
        ledger.charge_work(material.bindings.len())?;
        material.bindings.retain_mut(|binding| {
            if let Some(id) = textures[binding.texture.index()] {
                binding.texture = TextureId(id);
                true
            } else {
                false
            }
        });
    }
    let image_bytes = images.len() * size_of::<Option<u32>>();
    drop(images);
    drop(textures);
    ledger.release_memory(texture_bytes + image_bytes);
    Ok(())
}

fn live_materials(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<bool>, ModelError> {
    let mut live = buffer(scene.materials.len(), ledger)?;
    live.resize(scene.materials.len(), false);
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        control.check()?;
        ledger.charge_work(1 + primitive.material_variants.len())?;
        for id in primitive
            .material
            .into_iter()
            .chain(primitive.material_variants.iter().map(|&(_, id)| id))
        {
            live[id.index()] = true;
        }
    }
    if let Some(vrm) = &scene.vrm {
        for id in vrm.referenced_materials() {
            control.check()?;
            ledger.charge_work(1)?;
            live[id.index()] = true;
        }
    }
    for channel in scene.animations.iter().flat_map(|clip| &clip.channels) {
        control.check()?;
        ledger.charge_work(1)?;
        if let AnimationTarget::Pointer(path) = &channel.target
            && let Some(pointer) = GltfAnimationPointer::parse(path)
            && let GltfPointerHost::Material(id) = pointer.host()
        {
            live[id.index()] = true;
        }
    }
    Ok(live)
}

fn compact<T>(arena: &mut Vec<T>, map: &mut [Option<u32>], mut discard: impl FnMut(&T)) {
    let mut slots = map.iter_mut();
    let mut next = 0;
    arena.retain(|item| {
        let slot = slots.next().expect("arena remap slot");
        if slot.is_some() {
            *slot = Some(next);
            next += 1;
            true
        } else {
            discard(item);
            false
        }
    });
}
