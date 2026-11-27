//! Built-in export plugins and their typed [`ExportOptions`](crate::ExportOptions).

pub mod gltf;
pub mod obj;
pub mod ply;
pub mod stl;

pub use gltf::GltfExporter;
pub use obj::ObjExporter;
pub use ply::PlyExporter;
pub use stl::StlExporter;

use baozi_core::{LogicalMesh, Mat4, MetadataValue, Scene, TopologyKind};

use crate::{ExportContext, ExportError};

struct Placement<'a> {
    pub mesh: &'a LogicalMesh,
    pub name: Option<&'a str>,
    pub transform: Mat4,
}

fn placements(scene: &Scene) -> Vec<Placement<'_>> {
    let worlds = scene.compute_world_transforms();
    let mut placed = vec![false; scene.meshes.len()];
    let mut result = Vec::new();
    for instance in &scene.mesh_instances {
        let mesh = &scene[instance.mesh];
        placed[instance.mesh.index()] = true;
        let name = scene[instance.node]
            .name
            .as_deref()
            .or(mesh.name.as_deref());
        let world = worlds[instance.node.index()];
        match &instance.instance_transforms {
            None => result.push(Placement {
                mesh,
                name,
                transform: world,
            }),
            Some(transforms) => result.extend(transforms.iter().map(|transform| Placement {
                mesh,
                name,
                transform: world.mul_mat4(transform.to_matrix()),
            })),
        }
    }
    result.extend(
        scene
            .meshes
            .iter()
            .zip(placed)
            .filter_map(|(mesh, placed)| {
                (!placed).then_some(Placement {
                    mesh,
                    name: mesh.name.as_deref(),
                    transform: Mat4::IDENTITY,
                })
            }),
    );
    result
}

fn triangle_corners(topology: TopologyKind, face: usize) -> [usize; 3] {
    match topology {
        TopologyKind::Triangles => [3 * face, 3 * face + 1, 3 * face + 2],
        TopologyKind::TriangleStrip if face.is_multiple_of(2) => [face, face + 1, face + 2],
        TopologyKind::TriangleStrip => [face + 1, face, face + 2],
        TopologyKind::TriangleFan => [0, face + 1, face + 2],
        _ => unreachable!("fixed triangle topology"),
    }
}

fn warn_flattened_scene(scene: &Scene, ctx: &mut ExportContext<'_>) -> Result<(), ExportError> {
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
                .any(|(key, value)| match (key.as_str(), value) {
                    ("obj:ordinal", MetadataValue::Uint(_)) => false,
                    ("obj:object", MetadataValue::String(value)) => {
                        mesh.name.as_ref() != Some(value)
                    }
                    _ => true,
                })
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
