use std::collections::{HashMap, HashSet};

use baozi_core::{
    AuthoredTransform, Axis, MeshId, MeshInstance, MeshInstanceId, MetadataValue, Node, NodeId,
    Scene, SceneSpace,
};
use baozi_import::{ImportContext, ImportError, ImportLimits};

use crate::{
    arena_id, invalid,
    model::{Model, ParseCounts, Placement, Resource, Shape},
    opc::{Package, require_relationship},
    push, put, reserve,
    surface::SurfaceAssets,
};

type ObjectKey = (usize, u32);

#[derive(Default)]
struct Frame {
    parent: Option<(NodeId, ObjectKey)>,
    next: usize,
}

pub(crate) fn read_scene(
    package: &Package,
    context: &mut ImportContext<'_>,
) -> Result<Scene, ImportError> {
    let mut counts = ParseCounts::default();
    let mut main = Model::read(package, package.main.clone(), context, &mut counts)?;
    let metadata = std::mem::take(&mut main.metadata);
    let mut scene = Scene {
        space: SceneSpace {
            up_axis: Some(Axis::PosZ),
            front_axis: Some(Axis::NegY),
            unit_scale_to_meters: Some(main.units),
            ..SceneSpace::OPENGL
        },
        metadata,
        ..Default::default()
    };
    let root_units = main.units;
    let mut surfaces = SurfaceAssets::new(package, root_units);
    let mut models = Vec::new();
    push(&mut models, main, "model parts")?;
    let mut part_indices = HashMap::new();
    let mut stack = Vec::new();
    push(&mut stack, Frame::default(), "object hierarchy")?;
    let mut active = HashSet::new();
    let mut meshes = HashMap::new();
    let limits = *context.limits();
    while let Some(depth) = stack.len().checked_sub(1) {
        let frame = &mut stack[depth];
        let (parent, origin, placements) = match frame.parent {
            None => (None, 0, &models[0].build),
            Some((node, (part, owner))) => {
                let object = object(&models[part], owner)?;
                let Shape::Components(children) = &object.shape else {
                    return Err(invalid("invalid component frame"));
                };
                (Some(node), part, children)
            }
        };
        let Some(next) = placements.get(frame.next) else {
            if let Some((_, owner)) = stack.pop().and_then(|frame| frame.parent) {
                active.remove(&owner);
            }
            continue;
        };
        frame.next += 1;
        ImportLimits::check_count("node depth", depth + 1, limits.max_depth)?;
        ImportLimits::check_count(
            "nodes",
            scene.nodes.len().saturating_add(1),
            limits.max_nodes,
        )?;
        if scene.nodes.len().is_multiple_of(256) {
            context.check_cancelled()?;
        }
        let transform = placed_transform(next, models[origin].units / root_units)?;
        let object_id = next.object;
        let part = match &next.part {
            Some(path) => {
                let actual = package.target(None, path)?;
                if let Some(&part) = part_indices.get(actual) {
                    part
                } else {
                    if actual == &package.main {
                        return Err(invalid(
                            "Production path must refer to a non-root model part",
                        ));
                    }
                    let main = &models[0];
                    require_relationship(&main.relationships.models, actual, &main.path, context)?;
                    let model = Model::read(package, actual.clone(), context, &mut counts)?;
                    let part = models.len();
                    push(&mut models, model, "model parts")?;
                    put(&mut part_indices, actual, part, "model part paths")?;
                    part
                }
            }
            None => origin,
        };
        let model = &models[part];
        let key = (part, object_id);
        if active.contains(&key) {
            return Err(invalid(format!(
                "component cycle at object {object_id} in {}",
                model.path
            )));
        }
        let object = object(model, object_id)?;
        let name_bytes = object.name.as_ref().map_or(0, String::len) as u64
            + object.part_number.as_ref().map_or(0, String::len) as u64;
        if name_bytes != 0 {
            context.charge_embedded_bytes(name_bytes)?;
        }
        let mut node = Node {
            name: object.name.clone(),
            parent,
            transform,
            ..Default::default()
        };
        node.metadata
            .insert("3mf:type".into(), MetadataValue::String(object.kind.into()));
        if let Some(number) = &object.part_number {
            node.metadata.insert(
                "3mf:partnumber".into(),
                MetadataValue::String(number.clone()),
            );
        }
        let node_id = NodeId(arena_id(scene.nodes.len())?);
        match &object.shape {
            Shape::Mesh {
                vertices,
                triangles,
            } => {
                if object.kind == "other" {
                    return Err(invalid("build references an object of type other"));
                }
                let mesh = if let Some(&mesh) = meshes.get(&key) {
                    mesh
                } else {
                    let mesh = surfaces.mesh(
                        part,
                        model,
                        object,
                        (vertices, triangles),
                        &mut scene,
                        context,
                    )?;
                    let id = MeshId(arena_id(scene.meshes.len())?);
                    push(&mut scene.meshes, mesh, "scene meshes")?;
                    put(&mut meshes, key, id, "object meshes")?;
                    id
                };
                push(
                    &mut node.mesh_instances,
                    MeshInstanceId(arena_id(scene.mesh_instances.len())?),
                    "node mesh instances",
                )?;
                push(
                    &mut scene.mesh_instances,
                    MeshInstance {
                        node: node_id,
                        mesh,
                        instance_transforms: None,
                        skin: None,
                        morph_weights: None,
                        metadata: Default::default(),
                    },
                    "scene mesh instances",
                )?;
            }
            Shape::Components(_) => {
                active
                    .try_reserve(1)
                    .map_err(|_| reserve("active components", 1))?;
                active.insert(key);
                push(
                    &mut stack,
                    Frame {
                        parent: Some((node_id, key)),
                        next: 0,
                    },
                    "object hierarchy",
                )?;
            }
            Shape::Unsupported => {
                return Err(invalid("object lacks a supported mesh or component shape"));
            }
        }
        push(&mut scene.nodes, node, "scene nodes")?;
        if let Some(parent) = parent {
            push(&mut scene[parent].children, node_id, "node children")?;
        } else {
            push(&mut scene.roots, node_id, "build roots")?;
        }
    }
    Ok(scene)
}

fn object<'model>(
    model: &'model Model<'_>,
    id: u32,
) -> Result<&'model crate::model::Object, ImportError> {
    match model.resources.get(&id) {
        Some(Resource::Object(object)) => Ok(object),
        _ => Err(invalid(format!("missing object {id} in {}", model.path))),
    }
}

fn placed_transform(placement: &Placement, scale: f64) -> Result<AuthoredTransform, ImportError> {
    let Some(matrix) = placement.transform.as_deref() else {
        return Ok(AuthoredTransform::IDENTITY);
    };
    let mut columns = matrix.to_cols_array_2d();
    for lane in &mut columns[3][..3] {
        *lane = (f64::from(*lane) * scale) as f32;
        if !lane.is_finite() {
            return Err(invalid("placement transform overflows in root model units"));
        }
    }
    Ok(AuthoredTransform::Matrix(
        baozi_core::Mat4::from_cols_array_2d(columns),
    ))
}
