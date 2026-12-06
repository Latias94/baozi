use std::borrow::Cow;
use std::collections::{BTreeMap, btree_map::Entry};

use baozi_postprocess::util::topology::{checkpoint, triangulate_primitive};

use crate::scene::{AuthoredTransform, LogicalMesh, MeshId, NodeId, TopologyKind};
use crate::session::delivery::postprocess_error;
use crate::session::{SessionControl, SessionError, eval_error, mating};
use crate::{PassContext, PostProcessError, Scene, SceneSpace};

pub(super) fn prepare(
    scene: &mut Cow<'_, Scene>,
    control: &SessionControl,
) -> Result<usize, SessionError> {
    let mut imported_gltf = false;
    let mut reindex = false;
    if scene.space == SceneSpace::GLTF && scene.metadata.contains_key("extras") {
        for (id, node) in scene.nodes_iter() {
            control.check()?;
            if let Some(source) = node.source_index {
                imported_gltf = true;
                if source != id.0 {
                    reindex = true;
                    break;
                }
            }
        }
    }
    let (relations, mut dropped) =
        mating::read_metadata(scene, imported_gltf, &control.cancellation).map_err(eval_error)?;
    let mut retained = Vec::new();
    let mut split_nodes = BTreeMap::new();
    let mut emitted_meshes = BTreeMap::new();
    let mut context = PassContext::new().with_cancellation(control.cancellation.clone());
    'declarations: for relation in relations {
        for &node in relation
            .target_leaf_nodes
            .iter()
            .chain(&relation.child_leaf_nodes)
        {
            control.check()?;
            let splits = match split_nodes.entry(node) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => *entry.insert(
                    splits_placements(scene, node, &mut emitted_meshes, &mut context)
                        .map_err(postprocess_error)?,
                ),
            };
            if splits {
                dropped += 1;
                continue 'declarations;
            }
        }
        retained.push(relation);
    }
    control.check()?;
    if dropped != 0 || reindex {
        mating::update_metadata(scene.to_mut(), &retained);
    }
    if scene.space != SceneSpace::GLTF {
        dropped +=
            mating::convert_metadata_space(scene.to_mut(), SceneSpace::GLTF, &control.cancellation)
                .map_err(eval_error)?;
    }
    Ok(dropped)
}

fn splits_placements(
    scene: &Scene,
    owner: NodeId,
    emitted_meshes: &mut BTreeMap<MeshId, bool>,
    context: &mut PassContext<'_>,
) -> Result<bool, PostProcessError> {
    let mut owner_has_mesh = false;
    for id in &scene[owner].mesh_instances {
        context.check_cancelled()?;
        let Some(instance) = scene.mesh_instance(*id) else {
            continue;
        };
        if matches!(instance.instance_transforms.as_deref(), Some([])) {
            continue;
        }
        let emits = match emitted_meshes.entry(instance.mesh) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let Some(mesh) = scene.mesh(instance.mesh) else {
                    continue;
                };
                *entry.insert(emits_mesh(mesh, context)?)
            }
        };
        if !emits {
            continue;
        }
        // Graph::place_mesh reserves the owner for the first emitted mesh. Any matrix in a
        // rigid instance's placement list sends the entire list to generated child nodes.
        if owner_has_mesh {
            return Ok(true);
        }
        if instance.skin.is_none()
            && let Some(transforms) = &instance.instance_transforms
        {
            for (index, local) in transforms.iter().enumerate() {
                checkpoint(Some(context), index)?;
                if !matches!(local, AuthoredTransform::Trs { .. }) {
                    return Ok(true);
                }
            }
        }
        owner_has_mesh = true;
    }
    Ok(false)
}

fn emits_mesh(mesh: &LogicalMesh, context: &mut PassContext<'_>) -> Result<bool, PostProcessError> {
    for primitive in &mesh.primitives {
        context.check_cancelled()?;
        if primitive.corner_count() == 0 {
            continue;
        }
        if primitive.topology != TopologyKind::Polygons {
            return Ok(true);
        }
        // The writer omits a mesh when triangulation leaves all its primitives empty.
        let mut primitive = primitive.clone();
        triangulate_primitive(&mut primitive, context)?;
        if primitive.corner_count() != 0 {
            return Ok(true);
        }
    }
    Ok(false)
}
