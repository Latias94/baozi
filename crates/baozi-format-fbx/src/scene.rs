use std::{collections::HashMap, hash::Hash, mem::size_of};

use baozi_core::{
    AuthoredTransform, CameraId, LightId, LogicalMesh, Mat4, MaterialId, MeshId, MeshInstanceId,
    Node, NodeId, Scene,
};
use baozi_import::util::alloc::try_reserve_map;
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::document::{Document, Object};
use crate::properties::PropertySet;
use crate::tree::{push, reserve_one};
use crate::{animation, cameras_lights, copy_string, deform, geometry, invalid, materials, space};

use self::mesh_jobs::ProjectionQueue;
pub(crate) use self::models::{Model, Models};
use self::models::{check_depth, place_models, read_models};

mod mesh_jobs;
mod models;

pub(crate) struct MeshProjection {
    pub(crate) source: i64,
    pub(crate) mesh: MeshId,
    pub(crate) control_point_count: usize,
    pub(crate) control_points: Vec<Vec<u32>>,
    pub(crate) instances: Vec<MeshInstanceId>,
}

pub(crate) fn read(
    doc: &Document<'_, '_>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Scene, ImportError> {
    let mut scene = Scene::new();
    scene.space = space::read(doc, context)?;
    scene.name = doc
        .root("Documents")
        .and_then(|root| root.child("Document"))
        .and_then(|node| node.text(1))
        .filter(|name| !name.is_empty())
        .map(|name| copy_string(name, context))
        .transpose()?;
    let mut models = read_models(doc, &mut scene, budget, context)?;
    let animation = animation::Source::read(doc, budget, context)?;
    let mut stacks = animation.prepare(&mut models, &mut scene, budget, context)?;
    place_models(doc, &mut models, &mut scene, &mut stacks, budget, context)?;
    let materials = materials::read(doc, &mut scene, budget, context)?;
    let meshes = read_meshes(doc, &mut scene, &models, &materials.ids, budget, context)?;
    materials.resolve_uv_sets(&mut scene, context)?;
    let morphs = deform::read(
        doc,
        &models,
        &meshes.projections,
        &mut scene,
        budget,
        context,
    )?;
    animation::finish(stacks, &morphs, &mut scene, budget, context)?;
    check_depth(&scene, budget, context)?;
    Ok(scene)
}

fn read_meshes(
    doc: &Document<'_, '_>,
    scene: &mut Scene,
    models: &Models,
    materials: &HashMap<i64, MaterialId>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Meshes, ImportError> {
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    if let Some(pool) = context.thread_pool()
        && pool.current_num_threads() > 1
    {
        return pool.in_place_scope_fifo(|scope| {
            let mut queue = mesh_jobs::Host::new(scope, pool.current_num_threads());
            assemble_meshes(doc, scene, models, materials, budget, context, &mut queue)
        });
    }
    assemble_meshes(
        doc,
        scene,
        models,
        materials,
        budget,
        context,
        &mut mesh_jobs::Serial,
    )
}

fn assemble_meshes<'tree>(
    doc: &Document<'tree, '_>,
    scene: &mut Scene,
    models: &Models,
    materials: &HashMap<i64, MaterialId>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
    queue: &mut impl ProjectionQueue<'tree>,
) -> Result<Meshes, ImportError> {
    let mut meshes = read_attachments(doc, scene, models, materials, budget, context, queue)?;
    for geometry in doc.objects("Geometry") {
        if geometry.subtype() == "Mesh" && !meshes.variants.contains_key(&geometry.id) {
            meshes.mesh(geometry, &[], scene, budget, context, queue)?;
        }
    }
    queue.finish(scene, &mut meshes.projections)?;
    Ok(meshes)
}

fn read_attachments<'tree>(
    doc: &Document<'tree, '_>,
    scene: &mut Scene,
    models: &Models,
    materials: &HashMap<i64, MaterialId>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
    queue: &mut impl ProjectionQueue<'tree>,
) -> Result<Meshes, ImportError> {
    let mut meshes = Meshes::default();
    let mut visuals = Visuals::default();
    for model in &models.entries {
        context.check_cancelled()?;
        let links = || {
            doc.incoming(model.source)
                .filter(|link| link.property.is_none())
                .filter_map(|link| doc.object(link.source))
        };
        let mut slots = Vec::new();
        for object in links() {
            if let Some(&material) = materials.get(&object.id) {
                push(&mut slots, material, context)?;
            }
        }
        // FBX Show affects meshes and lights but leaves cameras on the visible host.
        let mut attachments = [None; 2];
        for object in links() {
            context.check_cancelled()?;
            match (object.kind(), object.subtype()) {
                ("Geometry", "Mesh") => {
                    let host = attachment_node(
                        &mut attachments,
                        model,
                        scene,
                        model.show_attachments,
                        context,
                    )?;
                    let mesh = meshes.mesh(object, &slots, scene, budget, context, queue)?;
                    let projection = &mut meshes.projections[mesh.index()];
                    if projection
                        .instances
                        .last()
                        .is_some_and(|&id| scene[id].node == host)
                    {
                        continue;
                    }
                    reserve_one(&mut scene.mesh_instances, context)?;
                    reserve_one(&mut scene[host].mesh_instances, context)?;
                    if MeshInstanceId::try_from(scene.mesh_instances.len()).is_err() {
                        return Err(invalid("mesh instance ID exceeds u32"));
                    }
                    let instance = scene.add_mesh_instance(host, mesh)?;
                    push(&mut projection.instances, instance, context)?;
                }
                ("NodeAttribute", "Camera" | "Light") => {
                    let visible = object.subtype() == "Camera" || model.show_attachments;
                    let host = attachment_node(&mut attachments, model, scene, visible, context)?;
                    visuals.attach(object, host, scene, doc, budget, context)?;
                }
                ("Geometry", "Shape") => {}
                ("Geometry", _) => context.recover(
                    "fbx.unsupported_geometry",
                    format!(
                        "FBX geometry {} uses unsupported type {:?}",
                        object.id,
                        object.subtype()
                    ),
                    None,
                )?,
                _ => {}
            }
        }
    }
    Ok(meshes)
}

fn attachment_node(
    attachments: &mut [Option<NodeId>; 2],
    model: &Model,
    scene: &mut Scene,
    visible: bool,
    context: &ImportContext<'_>,
) -> Result<NodeId, ImportError> {
    let attachment = &mut attachments[usize::from(!visible)];
    if let Some(node) = *attachment {
        return Ok(node);
    }
    let transform = model.transform.geometric();
    let node = if visible && transform.to_matrix() == Mat4::IDENTITY {
        model.node
    } else {
        let node = child_node(scene, model.node, transform, context)?;
        scene[node].visible = visible;
        node
    };
    *attachment = Some(node);
    Ok(node)
}

fn child_node(
    scene: &mut Scene,
    parent: NodeId,
    transform: AuthoredTransform,
    context: &ImportContext<'_>,
) -> Result<NodeId, ImportError> {
    ImportLimits::check_count(
        "nodes",
        scene.nodes.len().saturating_add(1),
        context.limits().max_nodes,
    )?;
    if NodeId::try_from(scene.nodes.len()).is_err() {
        return Err(invalid("node ID exceeds u32"));
    }
    reserve_one(&mut scene.nodes, context)?;
    reserve_one(&mut scene[parent].children, context)?;
    let mut node = Node::new();
    node.transform = transform;
    Ok(scene.add_child_node(parent, node)?)
}

#[derive(Default)]
struct Meshes {
    variants: HashMap<i64, HashMap<Vec<MaterialId>, MeshId>>,
    projections: Vec<MeshProjection>,
}

impl Meshes {
    fn mesh<'tree>(
        &mut self,
        object: Object<'tree, '_>,
        slots: &[MaterialId],
        scene: &mut Scene,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
        queue: &mut impl ProjectionQueue<'tree>,
    ) -> Result<MeshId, ImportError> {
        if let Some(variants) = self.variants.get(&object.id)
            && let Some(&mesh) = variants.get(slots)
        {
            return Ok(mesh);
        }
        ImportLimits::check_count(
            "meshes",
            scene.meshes.len().saturating_add(1),
            context.limits().max_meshes,
        )?;
        let mesh =
            MeshId::try_from(scene.meshes.len()).map_err(|_| invalid("mesh ID exceeds u32"))?;
        let deferred = queue.admit(scene, &mut self.projections)?;
        let geometry = geometry::mesh(object.element, budget, context, deferred)?;
        let mut parts = budget.array(geometry.parts.len(), "FBX primitives")?;
        let mut points = budget.array(geometry.parts.len(), "FBX control point projections")?;
        for part in geometry.parts {
            let mut primitive = part.primitive;
            primitive.material = part.material_slot.and_then(|slot| slots.get(slot).copied());
            if !slots.is_empty() && part.material_slot.is_some() && primitive.material.is_none() {
                context.recover(
                    "fbx.material_slot",
                    format!(
                        "FBX geometry {} uses missing material slot {:?}",
                        object.id, part.material_slot
                    ),
                    None,
                )?;
            }
            parts.push(primitive);
            points.push(part.control_points);
        }
        let mut logical = LogicalMesh::new(parts);
        logical.name = object
            .name()
            .map(|name| copy_string(name, context))
            .transpose()?;
        PropertySet::new(object.element, None).capture_user_metadata(
            &mut logical.metadata,
            budget,
            context,
        )?;
        reserve_one(&mut scene.meshes, context)?;
        scene.add_mesh(logical);
        push(
            &mut self.projections,
            MeshProjection {
                source: object.id,
                mesh,
                control_point_count: geometry.control_point_count,
                control_points: points,
                instances: Vec::new(),
            },
            context,
        )?;
        if !self.variants.contains_key(&object.id) {
            reserve_map(&mut self.variants, budget, "FBX mesh variants")?;
        }
        let variants = self.variants.entry(object.id).or_default();
        reserve_map(variants, budget, "FBX mesh material slots")?;
        let mut key = budget.array(slots.len(), "FBX mesh material slot key")?;
        key.extend_from_slice(slots);
        variants.insert(key, mesh);
        if let Some(work) = geometry.projection {
            queue.submit(
                work,
                &mut scene[mesh],
                &mut self.projections[mesh.index()],
                context.cancellation(),
            )?;
        }
        Ok(mesh)
    }
}

#[derive(Default)]
struct Visuals {
    cameras: HashMap<i64, CameraId>,
    lights: HashMap<i64, LightId>,
}

impl Visuals {
    fn attach(
        &mut self,
        object: Object<'_, '_>,
        host: NodeId,
        scene: &mut Scene,
        doc: &Document<'_, '_>,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if object.subtype() == "Camera" {
            let id = if let Some(&id) = self.cameras.get(&object.id) {
                id
            } else {
                let template = doc.template("NodeAttribute", Some("FbxCamera"));
                let mut camera = cameras_lights::camera(
                    PropertySet::new(object.element, template),
                    doc.creator(),
                    context,
                )?;
                camera.name = object
                    .name()
                    .map(|name| copy_string(name, context))
                    .transpose()?;
                reserve_one(&mut scene.cameras, context)?;
                reserve_map(&mut self.cameras, budget, "FBX camera IDs")?;
                let id = scene.add_camera(camera);
                self.cameras.insert(object.id, id);
                id
            };
            if !scene[host].cameras.contains(&id) {
                push(&mut scene[host].cameras, id, context)?;
            }
        } else {
            let id = if let Some(&id) = self.lights.get(&object.id) {
                id
            } else {
                let template = doc.template("NodeAttribute", Some("FbxLight"));
                let mut light =
                    cameras_lights::light(PropertySet::new(object.element, template), context)?;
                light.name = object
                    .name()
                    .map(|name| copy_string(name, context))
                    .transpose()?;
                reserve_one(&mut scene.lights, context)?;
                reserve_map(&mut self.lights, budget, "FBX light IDs")?;
                let id = scene.add_light(light);
                self.lights.insert(object.id, id);
                id
            };
            if !scene[host].lights.contains(&id) {
                push(&mut scene[host].lights, id, context)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn reserve_map<K: Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    budget: &DecodeBudget,
    resource: &'static str,
) -> Result<(), ImportError> {
    if map.len() == map.capacity() {
        let count = map.capacity().max(4);
        // Allow for the control byte, alignment and vacant hash slots in a grown table.
        let slot = size_of::<(K, V)>().saturating_add(1).saturating_mul(2);
        budget.charge_arrays(&[(count, slot)])?;
        try_reserve_map(map, count, resource)?;
    }
    Ok(())
}
