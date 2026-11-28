//! Built-in export plugins and their typed [`ExportOptions`](crate::ExportOptions).

pub mod gltf;
pub mod obj;
pub mod ply;
pub mod stl;

pub use gltf::GltfExporter;
pub use obj::ObjExporter;
pub use ply::PlyExporter;
pub use stl::StlExporter;

use baozi_core::{LogicalMesh, MetadataValue, Scene};

use crate::{ExportContext, ExportError};

fn warn_flattened_scene(
    scene: &Scene,
    ctx: &mut ExportContext<'_>,
    mesh_metadata_is_represented: impl Fn(&LogicalMesh, &str, &MetadataValue) -> bool,
) -> Result<(), ExportError> {
    if !scene.animations.is_empty()
        || !scene.skins.is_empty()
        || scene.meshes.iter().any(|mesh| {
            !mesh.morph_targets.is_empty()
                || mesh
                    .primitives
                    .iter()
                    .any(|primitive| primitive.influences.is_some())
        })
    {
        ctx.warn_loss(
            "export.deformation",
            "the format exports base-pose geometry without skinning, morph targets, or animation",
        )?;
    }
    if !scene.cameras.is_empty() || !scene.lights.is_empty() {
        ctx.warn_loss("export.attachments", "the format omits cameras and lights")?;
    }
    if !scene.material_variants.is_empty() {
        ctx.warn_loss("export.variants", "the format omits material variants")?;
    }
    if !scene.metadata.is_empty()
        || scene.nodes.iter().any(|node| !node.metadata.is_empty())
        || scene
            .mesh_instances
            .iter()
            .any(|instance| !instance.metadata.is_empty())
        || scene.meshes.iter().any(|mesh| {
            mesh.metadata
                .iter()
                .any(|(key, value)| !mesh_metadata_is_represented(mesh, key, value))
                || mesh
                    .primitives
                    .iter()
                    .any(|primitive| !primitive.metadata.is_empty())
        })
    {
        ctx.warn_loss(
            "export.metadata",
            "the format omits scene and geometry metadata",
        )?;
    }
    Ok(())
}
