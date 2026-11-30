use baozi_core::{
    AnimationClipId, CameraId, ImageId, LightId, MaterialId, MeshId, NodeId, Scene, SkinId,
};
use baozi_import::ImportError;

pub(crate) fn index(index: usize) -> Result<Option<u32>, ImportError> {
    u32::try_from(index)
        .map(Some)
        .map_err(|_| ImportError::invalid_data("glTF source object index exceeds u32"))
}

/// Returns the material's zero-based index in the source glTF `materials` array.
/// Returns `None` if the ID is out of range or the material has no glTF source index.
pub fn material_source_index(scene: &Scene, id: MaterialId) -> Option<u32> {
    scene.material(id)?.source_index
}

/// Returns the image's zero-based index in the source glTF `images` array.
/// Returns `None` if the ID is out of range or the image has no glTF source index.
pub fn image_source_index(scene: &Scene, id: ImageId) -> Option<u32> {
    scene.image(id)?.source_index
}

/// Returns the clip's zero-based index in the source glTF `animations` array.
/// Returns `None` if the ID is out of range or the clip has no glTF source index.
pub fn animation_source_index(scene: &Scene, id: AnimationClipId) -> Option<u32> {
    scene.animation(id)?.source_index
}

/// Returns the clip's original nonempty name if it appears exactly once in the source glTF
/// `animations` array. The count includes clips omitted by scene selection.
pub fn unique_animation_name(scene: &Scene, id: AnimationClipId) -> Option<&str> {
    let clip = scene.animation(id)?;
    clip.source_index?;
    clip.unique_source_name
        .as_deref()
        .filter(|name| !name.is_empty())
}

/// Returns the camera's zero-based index in the source glTF `cameras` array.
/// Returns `None` if the ID is out of range or the camera has no glTF source index.
pub fn camera_source_index(scene: &Scene, id: CameraId) -> Option<u32> {
    scene.camera(id)?.source_index
}

/// Returns the light's zero-based index in the source glTF `KHR_lights_punctual` light array.
/// Returns `None` if the ID is out of range or the light has no glTF source index.
pub fn light_source_index(scene: &Scene, id: LightId) -> Option<u32> {
    scene.light(id)?.source_index
}

/// Returns the node's zero-based index in the source glTF `nodes` array.
/// Returns `None` if the ID is out of range or the node has no glTF source index.
pub fn node_source_index(scene: &Scene, id: NodeId) -> Option<u32> {
    scene.node(id)?.source_index
}

/// Returns the logical mesh's zero-based index in the source glTF `meshes` array.
/// Returns `None` if the ID is out of range or the mesh has no glTF source index.
pub fn mesh_source_index(scene: &Scene, id: MeshId) -> Option<u32> {
    scene.mesh(id)?.source_index
}

/// Returns the skin's zero-based index in the source glTF `skins` array.
/// Returns `None` if the ID is out of range or the skin has no glTF source index.
pub fn skin_source_index(scene: &Scene, id: SkinId) -> Option<u32> {
    scene.skin(id)?.source_index
}
