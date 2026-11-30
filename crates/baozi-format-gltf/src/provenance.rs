use baozi_core::{
    AnimationClipId, CameraId, GLTF_SOURCE_INDEX_KEY, GLTF_SOURCE_UNIQUE_ANIMATION_NAME_KEY,
    ImageId, LightId, MaterialId, MeshId, MetadataMap, MetadataValue, NodeId, Scene, SkinId,
};
use baozi_import::ImportError;

pub(crate) fn record_index(metadata: &mut MetadataMap, index: usize) -> Result<(), ImportError> {
    let index = u32::try_from(index)
        .map_err(|_| ImportError::invalid_data("glTF source object index exceeds u32"))?;
    metadata.insert(
        GLTF_SOURCE_INDEX_KEY.into(),
        MetadataValue::Uint(u64::from(index)),
    );
    Ok(())
}

fn source_index(metadata: &MetadataMap) -> Option<u32> {
    match metadata.get(GLTF_SOURCE_INDEX_KEY)? {
        MetadataValue::Uint(index) => u32::try_from(*index).ok(),
        _ => None,
    }
}

/// Returns the material's zero-based index in the source glTF `materials` array.
/// Returns `None` if the ID is out of range or the material has no glTF source index.
pub fn material_source_index(scene: &Scene, id: MaterialId) -> Option<u32> {
    source_index(&scene.material(id)?.metadata)
}

/// Returns the image's zero-based index in the source glTF `images` array.
/// Returns `None` if the ID is out of range or the image has no glTF source index.
pub fn image_source_index(scene: &Scene, id: ImageId) -> Option<u32> {
    source_index(&scene.image(id)?.metadata)
}

/// Returns the clip's zero-based index in the source glTF `animations` array.
/// Returns `None` if the ID is out of range or the clip has no glTF source index.
pub fn animation_source_index(scene: &Scene, id: AnimationClipId) -> Option<u32> {
    source_index(&scene.animation(id)?.metadata)
}

/// Returns the clip's original nonempty name if it appears exactly once in the source glTF
/// `animations` array. The count includes clips omitted by scene selection.
pub fn unique_animation_name(scene: &Scene, id: AnimationClipId) -> Option<&str> {
    let metadata = &scene.animation(id)?.metadata;
    source_index(metadata)?;
    match metadata.get(GLTF_SOURCE_UNIQUE_ANIMATION_NAME_KEY)? {
        MetadataValue::String(name) if !name.is_empty() => Some(name.as_str()),
        _ => None,
    }
}

/// Returns the camera's zero-based index in the source glTF `cameras` array.
/// Returns `None` if the ID is out of range or the camera has no glTF source index.
pub fn camera_source_index(scene: &Scene, id: CameraId) -> Option<u32> {
    source_index(&scene.camera(id)?.metadata)
}

/// Returns the light's zero-based index in the source glTF `KHR_lights_punctual` light array.
/// Returns `None` if the ID is out of range or the light has no glTF source index.
pub fn light_source_index(scene: &Scene, id: LightId) -> Option<u32> {
    source_index(&scene.light(id)?.metadata)
}

/// Returns the node's zero-based index in the source glTF `nodes` array.
/// Returns `None` if the ID is out of range or the node has no glTF source index.
pub fn node_source_index(scene: &Scene, id: NodeId) -> Option<u32> {
    source_index(&scene.node(id)?.metadata)
}

/// Returns the logical mesh's zero-based index in the source glTF `meshes` array.
/// Returns `None` if the ID is out of range or the mesh has no glTF source index.
pub fn mesh_source_index(scene: &Scene, id: MeshId) -> Option<u32> {
    source_index(&scene.mesh(id)?.metadata)
}

/// Returns the skin's zero-based index in the source glTF `skins` array.
/// Returns `None` if the ID is out of range or the skin has no glTF source index.
pub fn skin_source_index(scene: &Scene, id: SkinId) -> Option<u32> {
    source_index(&scene.skin(id)?.metadata)
}
