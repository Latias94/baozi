use std::{collections::HashMap, hash::Hash, mem::size_of};

use baozi_core::{
    AuthoredTransform, CameraId, LightId, LogicalMesh, Mat4, MaterialId, MeshId, MeshInstanceId,
    Node, NodeId, Quat, Scene, Vec3,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits, try_reserve_map};

use crate::document::{Document, Object};
use crate::hierarchy::{InheritanceScale, ModelTransform};
use crate::properties::PropertySet;
use crate::tree::{push, reserve_one};
use crate::{animation, cameras_lights, copy_string, deform, geometry, invalid, materials, space};

pub(crate) struct Model {
    pub(crate) source: i64,
    pub(crate) node: NodeId,
    pub(crate) transform: ModelTransform,
    pub(crate) targets: [NodeId; 3],
    pub(crate) translation_offset: [f64; 3],
    anchor: NodeId,
    animated: bool,
    rotation_animated: bool,
    scale_animated: bool,
}

impl Model {
    pub(crate) fn animate(
        &mut self,
        component: animation::Component,
        scene: &mut Scene,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if !self.animated && self.transform.has_pivot_chain() {
            expand_animated_pivots(self, scene, context)?;
        }
        self.animated = true;
        self.rotation_animated |= component == animation::Component::Rotation;
        self.scale_animated |= component == animation::Component::Scale;
        Ok(())
    }
}

pub(crate) struct Models {
    pub(crate) entries: Vec<Model>,
    by_source: Vec<usize>,
}

impl Models {
    pub(crate) fn get(&self, source: i64) -> Option<&Model> {
        self.index(source).map(|index| &self.entries[index])
    }

    pub(crate) fn get_mut(&mut self, source: i64) -> Option<&mut Model> {
        self.index(source).map(|index| &mut self.entries[index])
    }

    fn index(&self, source: i64) -> Option<usize> {
        let position = self
            .by_source
            .binary_search_by_key(&source, |&i| self.entries[i].source)
            .ok()?;
        Some(self.by_source[position])
    }
}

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
    let stacks = animation.prepare(&mut models, &mut scene, budget, context)?;
    place_models(doc, &models, &mut scene, budget, context)?;
    let materials = materials::read(doc, &mut scene, budget, context)?;
    let mut meshes = read_attachments(doc, &mut scene, &models, &materials.ids, budget, context)?;
    for geometry in doc.objects("Geometry") {
        if geometry.subtype() == "Mesh" && !meshes.variants.contains_key(&geometry.id) {
            meshes.mesh(geometry, &[], &mut scene, budget, context)?;
        }
    }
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

fn read_models(
    doc: &Document<'_, '_>,
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Models, ImportError> {
    let count = doc.objects("Model").count();
    ImportLimits::check_count("nodes", count, context.limits().max_nodes)?;
    let mut entries = budget.array(count, "FBX model projections")?;
    let mut by_source = budget.array(count, "FBX model lookup")?;
    scene.nodes = budget.array(count, "FBX scene nodes")?;
    let template = doc
        .template("Model", Some("FbxNode"))
        .or_else(|| doc.template("Model", None));
    for object in doc.objects("Model") {
        context.check_cancelled()?;
        let transform = ModelTransform::read(PropertySet::new(object.element, template), context)?;
        let mut node = Node::new();
        node.name = object
            .name()
            .map(|name| copy_string(name, context))
            .transpose()?;
        node.transform = transform.local();
        let id = NodeId::try_from(scene.nodes.len()).map_err(|_| invalid("node ID exceeds u32"))?;
        scene.nodes.push(node);
        by_source.push(entries.len());
        entries.push(Model {
            source: object.id,
            node: id,
            transform,
            targets: [id; 3],
            translation_offset: [0.0; 3],
            anchor: id,
            animated: false,
            rotation_animated: false,
            scale_animated: false,
        });
    }
    by_source.sort_unstable_by_key(|&i| entries[i].source);
    Ok(Models { entries, by_source })
}

fn place_models(
    doc: &Document<'_, '_>,
    models: &Models,
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    for model in &models.entries {
        context.check_cancelled()?;
        let mut parent = None;
        for link in doc
            .outgoing(model.source)
            .filter(|link| link.property.is_none())
        {
            let candidate = if link.target == 0 {
                None
            } else if let Some(target) = models.get(link.target) {
                Some(target.node)
            } else {
                continue;
            };
            match parent {
                None => parent = Some(candidate),
                Some(existing) if existing == candidate => {}
                Some(_) => context.recover(
                    "fbx.multiple_model_parents",
                    format!("FBX model {} has more than one parent", model.source),
                    None,
                )?,
            }
        }
        if let Some(parent) = parent.flatten() {
            scene[model.anchor].parent = Some(parent);
            push(&mut scene[parent].children, model.anchor, context)?;
        } else {
            push(&mut scene.roots, model.anchor, context)?;
        }
    }
    resolve_inheritance(scene, models, budget, context)
}

fn resolve_inheritance(
    scene: &mut Scene,
    models: &Models,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut stack = budget.array(models.entries.len(), "FBX inheritance traversal")?;
    stack.extend(
        scene
            .roots
            .iter()
            .map(|&node| (node, None::<InheritanceScale>)),
    );
    let mut visited = 0usize;
    while let Some((anchor, inherited)) = stack.pop() {
        context.check_cancelled()?;
        let model = &models.entries[anchor.index()];
        let (local, mut scale, animated_compensation) = model.transform.resolve_inheritance(
            inherited,
            model.rotation_animated,
            model.scale_animated,
            context,
        )?;
        let compensated = local != model.transform.local();
        if animated_compensation || (model.animated && compensated) {
            context.recover(
                "fbx.animated_inheritance",
                format!(
                    "FBX model {} requires dynamic scale inheritance compensation",
                    model.source
                ),
                None,
            )?;
            if model.animated || !compensated {
                // Descendants inherit the authored scale when no compensation is applied.
                scale = model.transform.uncompensated_scale(model.scale_animated);
            }
        }
        if !model.animated && compensated {
            scene[anchor].transform = local;
        }
        visited += 1;
        stack.extend(
            scene[model.node]
                .children
                .iter()
                .map(|&node| (node, Some(scale))),
        );
    }
    if visited != models.entries.len() {
        return Err(invalid("model hierarchy contains a cycle"));
    }
    check_depth(scene, budget, context)
}

fn expand_animated_pivots(
    model: &mut Model,
    scene: &mut Scene,
    context: &ImportContext<'_>,
) -> Result<(), ImportError> {
    fn trs(translation: Vec3, rotation: Quat, scale: Vec3) -> AuthoredTransform {
        AuthoredTransform::Trs {
            translation,
            rotation,
            scale,
        }
    }

    let transform = &model.transform;
    let base = model.anchor;
    let wide = |value: Vec3| value.to_array().map(f64::from);
    let translation = wide(transform.translation);
    let rotation_offset = wide(transform.rotation_offset);
    let rotation_pivot = wide(transform.rotation_pivot);
    let scaling_offset = wide(transform.scaling_offset);
    let scaling_pivot = wide(transform.scaling_pivot);
    let offset = std::array::from_fn(|axis| rotation_offset[axis] + rotation_pivot[axis]);
    let base_translation = Vec3::from_array(std::array::from_fn(|axis| {
        (translation[axis] + offset[axis]) as f32
    }));
    let scaling_translation = Vec3::from_array(std::array::from_fn(|axis| {
        (-rotation_pivot[axis] + scaling_offset[axis] + scaling_pivot[axis]) as f32
    }));
    let base_transform = trs(base_translation, transform.pre_rotation, Vec3::ONE);
    let scale_transform = trs(scaling_translation, Quat::IDENTITY, transform.scale);
    if ![base_transform, scale_transform]
        .into_iter()
        .all(|transform| transform.is_valid() && transform.to_matrix().is_finite())
    {
        return Err(invalid(format_args!(
            "animated pivot transform for model {} exceeds the supported finite range",
            model.source
        )));
    }
    scene[base].transform = base_transform;
    let angles = transform.rotation_degrees.to_array().map(f32::to_radians);
    let rotation = child_node(
        scene,
        base,
        trs(Vec3::ZERO, transform.order.to_quat(angles), Vec3::ONE),
        context,
    )?;
    let post = if transform.post_rotation_inverse == Quat::IDENTITY {
        rotation
    } else {
        child_node(
            scene,
            rotation,
            trs(Vec3::ZERO, transform.post_rotation_inverse, Vec3::ONE),
            context,
        )?
    };
    let scale = child_node(scene, post, scale_transform, context)?;
    let host = if transform.scaling_pivot == Vec3::ZERO {
        scale
    } else {
        child_node(
            scene,
            scale,
            trs(-transform.scaling_pivot, Quat::IDENTITY, Vec3::ONE),
            context,
        )?
    };
    scene[host].name = scene[base].name.take();
    model.node = host;
    model.targets = [base, rotation, scale];
    model.translation_offset = offset;
    Ok(())
}

fn check_depth(
    scene: &Scene,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut stack = budget.array(scene.nodes.len(), "FBX hierarchy traversal")?;
    stack.extend(scene.roots.iter().map(|&node| (node, 1)));
    let mut visited = 0usize;
    while let Some((node, depth)) = stack.pop() {
        context.check_cancelled()?;
        visited += 1;
        ImportLimits::check_count("node depth", depth, context.limits().max_depth)?;
        stack.extend(scene[node].children.iter().map(|&child| (child, depth + 1)));
    }
    if visited != scene.nodes.len() {
        return Err(invalid("model hierarchy contains a cycle"));
    }
    Ok(())
}

fn read_attachments(
    doc: &Document<'_, '_>,
    scene: &mut Scene,
    models: &Models,
    materials: &HashMap<i64, MaterialId>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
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
        let mut attachment = None;
        for object in links() {
            context.check_cancelled()?;
            match (object.kind(), object.subtype()) {
                ("Geometry", "Mesh") => {
                    let host = attachment_node(&mut attachment, model, scene, context)?;
                    let mesh = meshes.mesh(object, &slots, scene, budget, context)?;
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
                    let host = attachment_node(&mut attachment, model, scene, context)?;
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
    attachment: &mut Option<NodeId>,
    model: &Model,
    scene: &mut Scene,
    context: &ImportContext<'_>,
) -> Result<NodeId, ImportError> {
    if let Some(node) = *attachment {
        return Ok(node);
    }
    let transform = model.transform.geometric();
    let node = if transform.to_matrix() == Mat4::IDENTITY {
        model.node
    } else {
        child_node(scene, model.node, transform, context)?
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
    fn mesh(
        &mut self,
        object: Object<'_, '_>,
        slots: &[MaterialId],
        scene: &mut Scene,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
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
        let geometry = geometry::mesh(object.element, budget, context)?;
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
