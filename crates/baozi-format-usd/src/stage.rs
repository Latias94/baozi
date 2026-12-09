use baozi_core::{
    AuthoredTransform64, Axis, MeshId, MeshInstanceId, Node, NodeId, Scene, SceneSpace, UvOrigin,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::{
    Files, copy_text, custom_properties, geom, invalid,
    layer::{Field, Layer, Prim, Specifier, Value, field, push},
    material::Materials,
    mesh,
    skel::{BlendShapes, Skeletons},
    visuals, xform,
};

pub(crate) use self::timeline::{Timeline, time_code_rate};
use self::{display_primvars::DisplayAncestors, material_bindings::MaterialAncestors};

pub(crate) mod display_primvars;
mod instancer;
mod material_bindings;
pub(crate) mod physics;
mod timeline;

// Concrete Imageables in OpenUSD 25.11 outside the runtime projection profile.
const UNSUPPORTED_IMAGEABLES: &[&str] = &[
    "BasisCurves",
    "CylinderLight",
    "DomeLight",
    "DomeLight_1",
    "Field3DAsset",
    "GenerativeProcedural",
    "GeometryLight",
    "HermiteCurves",
    "LightFilter",
    "NurbsCurves",
    "NurbsPatch",
    "OpenVDBAsset",
    "Plane",
    "PluginLight",
    "PluginLightFilter",
    "Points",
    "PortalLight",
    "SpatialAudio",
    "TetMesh",
    "Volume",
];

pub(crate) struct Index<'a, 'data> {
    layer: &'a Layer<'data>,
    paths: Vec<String>,
    ordinals: Vec<usize>,
    ends: Vec<usize>,
}

impl<'a, 'data> Index<'a, 'data> {
    pub(crate) fn new(
        layer: &'a Layer<'data>,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let count = layer.prims.len();
        let mut paths: Vec<String> = budget.array(count, "OpenUSD prim paths")?;
        let mut ends = budget.array(count, "OpenUSD subtree boundaries")?;
        let mut ordinals = budget.array(count, "OpenUSD prim path lookup")?;
        let mut ancestors = Vec::new();
        for (index, prim) in layer.prims.iter().enumerate() {
            xform::checkpoint(index, context)?;
            while ancestors
                .last()
                .is_some_and(|&parent| Some(parent) != prim.parent)
            {
                if let Some(parent) = ancestors.pop() {
                    ends[parent] = index;
                }
            }
            if ancestors.last().copied() != prim.parent {
                return Err(invalid("layer prims are not in namespace traversal order"));
            }
            ImportLimits::check_count(
                "OpenUSD prim depth",
                ancestors.len() + 1,
                context.limits().max_depth,
            )?;
            if prim.name.is_empty() || prim.name.contains(['/', '.', '[', ']', '{', '}']) {
                return Err(invalid("invalid prim name"));
            }
            let parent = prim.parent.map_or("", |parent| paths[parent].as_str());
            let len = parent
                .len()
                .checked_add(prim.name.len() + 1)
                .ok_or_else(|| invalid("prim path length overflows"))?;
            let charge = context.reserve_bytes("OpenUSD prim path bytes", len as u64)?;
            let mut path = String::new();
            path.try_reserve_exact(len)
                .map_err(|_| ImportError::allocation("OpenUSD prim path", len))?;
            path.push_str(parent);
            path.push('/');
            path.push_str(&prim.name);
            push(&mut ancestors, index, budget)?;
            paths.push(path);
            ends.push(count);
            ordinals.push(index);
            charge.commit();
        }
        ordinals.sort_unstable_by(|&a, &b| paths[a].cmp(&paths[b]));
        for (index, ordinals) in ordinals.windows(2).enumerate() {
            xform::checkpoint(index, context)?;
            if paths[ordinals[0]] == paths[ordinals[1]] {
                return Err(invalid(format_args!(
                    "duplicate prim path {}",
                    paths[ordinals[0]]
                )));
            }
        }
        Ok(Self {
            layer,
            paths,
            ordinals,
            ends,
        })
    }

    pub(crate) fn ordinal(&self, path: &str) -> Option<usize> {
        self.ordinals
            .binary_search_by(|&row| self.path(row).cmp(path))
            .ok()
            .map(|index| self.ordinals[index])
    }

    pub(crate) fn resolve_path(
        &self,
        owner: usize,
        mut path: &str,
        ctx: &ImportContext<'_>,
    ) -> Result<Option<usize>, ImportError> {
        ctx.check_cancelled()?;
        if path.starts_with('/') {
            return Ok(self.ordinal(path));
        }
        if path.is_empty() {
            return Ok(None);
        }
        let mut anchor = Some(owner);
        path = path.strip_prefix("./").unwrap_or(path);
        while let Some(rest) = path.strip_prefix("../").or((path == "..").then_some("")) {
            ctx.check_cancelled()?;
            let Some(row) = anchor else { return Ok(None) };
            anchor = self.parent(row);
            path = rest;
        }
        if matches!(path, "" | ".") {
            return Ok(anchor);
        }
        let prefix = anchor.map_or("", |row| self.path(row));
        let len = prefix
            .len()
            .checked_add(path.len())
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| invalid("relative prim path length overflows"))?;
        let _bytes = ctx.reserve_bytes("OpenUSD relative prim path", len as u64)?;
        let mut absolute = String::new();
        absolute
            .try_reserve_exact(len)
            .map_err(|_| ImportError::allocation("OpenUSD relative prim path", len))?;
        absolute.push_str(prefix);
        absolute.push('/');
        absolute.push_str(path);
        Ok(self.ordinal(&absolute))
    }

    pub(crate) fn path(&self, index: usize) -> &str {
        &self.paths[index]
    }

    pub(crate) fn nth(&self, index: usize) -> &'a Prim<'data> {
        &self.layer.prims[index]
    }

    pub(crate) fn parent(&self, index: usize) -> Option<usize> {
        self.nth(index).parent
    }

    pub(crate) fn children(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let mut cursor = index + 1;
        let end = self.ends[index];
        std::iter::from_fn(move || {
            if cursor < end {
                let row = cursor;
                cursor = self.ends[row];
                Some(row)
            } else {
                None
            }
        })
    }

    fn default_prim(&self) -> Option<usize> {
        let name = field(&self.layer.fields, "defaultPrim")?.text()?;
        if name.starts_with('/') {
            self.ordinal(name)
        } else {
            (0..self.paths.len())
                .find(|&row| self.parent(row).is_none() && self.nth(row).name == name)
        }
    }

    pub(crate) fn inherited(
        &self,
        row: usize,
        property: &str,
    ) -> Option<(usize, &'a Value<'data>)> {
        std::iter::successors(Some(row), |&index| self.parent(index))
            .find_map(|index| self.nth(index).value(property).map(|value| (index, value)))
    }
}

pub(crate) fn project(
    layer: &Layer<'_>,
    files: &Files<'_>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Scene, ImportError> {
    let index = Index::new(layer, budget, context)?;
    let mut scene = Scene::new();
    scene.name = index
        .default_prim()
        .map(|row| copy_text(prim_label(index.nth(row)), context))
        .transpose()?;
    scene.space = space(layer)?;
    let mut projection = Projection {
        units: physics::Units::new(&index, &scene)?,
        scene,
        materials: Materials::default(),
        timeline: Timeline::new(layer)?,
        budget,
    };
    projection.project_layer(&index, files, context)?;
    projection
        .timeline
        .finish(&mut projection.scene, layer, budget, context)?;
    Ok(projection.scene)
}

fn space(layer: &Layer<'_>) -> Result<SceneSpace, ImportError> {
    let (up, front) = match field(&layer.fields, "upAxis") {
        None => (Axis::PosY, Axis::PosZ),
        Some(value) => match value.text() {
            Some("Y") => (Axis::PosY, Axis::PosZ),
            Some("Z") => (Axis::PosZ, Axis::NegY),
            _ => return Err(invalid("stage upAxis must be Y or Z")),
        },
    };
    let units = field(&layer.fields, "metersPerUnit")
        .map(xform::scalar)
        .transpose()?
        .unwrap_or(0.01);
    if units <= 0.0 {
        return Err(invalid("metersPerUnit must be positive"));
    }
    Ok(SceneSpace {
        up_axis: Some(up),
        front_axis: Some(front),
        unit_scale_to_meters: Some(units),
        uv_origin: Some(UvOrigin::BottomLeft),
        ..SceneSpace::GLTF
    })
}

struct Projection<'a> {
    units: physics::Units,
    scene: Scene,
    materials: Materials,
    timeline: Timeline,
    budget: &'a DecodeBudget,
}

struct MeshScope<'a, 'layer> {
    files: &'a Files<'a>,
    nodes: &'a [Option<NodeId>],
    skeletons: Skeletons<'layer>,
    material_ancestors: MaterialAncestors<'layer>,
    display_ancestors: DisplayAncestors,
}

impl Projection<'_> {
    fn project_layer(
        &mut self,
        index: &Index<'_, '_>,
        files: &Files<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let count = index.layer.prims.len();
        let mut nodes = self.budget.array(count, "OpenUSD projected nodes")?;
        nodes.resize(count, None);
        let mut attachments = Vec::new();
        let mut point_instancers = Vec::new();
        let mut joints = Vec::new();
        let mut invisible_until = 0;
        let mut row = 0;
        while row < count {
            ctx.check_cancelled()?;
            let prim = index.nth(row);
            let mut parent = prim.parent.and_then(|parent| nodes[parent]);
            if prim.specifier != Specifier::Def
                || metadata_bool(&prim.fields, "active") == Some(false)
            {
                row = index.ends[row];
                continue;
            }
            let prim_type = prim.type_name.as_ref();
            physics::inspect(index, row, is_geometry(prim_type), &mut self.scene, ctx)?;
            if physics::is_articulation_container(prim) {
                nodes[row] = parent;
                row += 1;
                continue;
            }
            let read_visibility = match prim_type {
                "Material" | "Shader" | "NodeGraph" | "GeomSubset" | "SkelAnimation"
                | "BlendShape" => {
                    row = index.ends[row];
                    continue;
                }
                "PhysicsScene" => {
                    row = index.ends[row];
                    continue;
                }
                "PhysicsFixedJoint" | "PhysicsRevoluteJoint" | "PhysicsPrismaticJoint" => {
                    push(&mut joints, row, self.budget)?;
                    row = index.ends[row];
                    continue;
                }
                kind if kind.starts_with("Physics") => {
                    physics::omit(
                        &mut self.scene,
                        ctx,
                        index.path(row),
                        format_args!("unsupported {kind} prim"),
                    )?;
                    row = index.ends[row];
                    continue;
                }
                "" | "Scope" | "Xform" | "SkelRoot" | "Skeleton" | "Mesh" | "Camera"
                | "DistantLight" | "SphereLight" | "RectLight" | "DiskLight" | "PointInstancer" => {
                    true
                }
                kind if geom::supported(kind) => true,
                kind => {
                    let message = format!("unsupported {kind} prim at {}", index.path(row));
                    ctx.recover("usd.prim_type", message, None)?;
                    UNSUPPORTED_IMAGEABLES.contains(&kind)
                }
            };
            let authored_visible =
                !read_visibility || authored_visibility(prim, index.path(row), ctx)? != Some(false);
            let inherits_invisibility = row < invisible_until;
            if !authored_visible {
                invisible_until = invisible_until.max(index.ends[row]);
            }
            let point_instancer = prim_type == "PointInstancer";
            if point_instancer && !instancer::supported_host(index, row, 0, ctx)? {
                row = index.ends[row];
                continue;
            } else {
                check_prim_fields(prim, index.path(row), ctx)?;
            }
            let rigid = physics::has_schema(prim, "PhysicsRigidBodyAPI");
            if rigid {
                parent = physics::kinematic_parent(index, row, &nodes, ctx)?.or(parent);
            }
            let xform = xform::read_ops(prim, rigid && parent.is_some(), self.budget, ctx)?;
            if xform.reset {
                parent = None;
            }
            let name = prim_label(prim);
            let mut first_node = None;
            let mut transform_steps = xform.steps;
            if transform_steps.is_empty() {
                let node = add_node(
                    &mut self.scene,
                    parent,
                    Some(name),
                    AuthoredTransform64::IDENTITY,
                    self.budget,
                    ctx,
                )?;
                parent = Some(node);
            } else {
                let last = transform_steps.len() - 1;
                for (step, entry) in transform_steps.drain(..).enumerate() {
                    let name = (step == last).then_some(name);
                    let node =
                        add_node(&mut self.scene, parent, name, entry.value, self.budget, ctx)?;
                    first_node.get_or_insert(node);
                    if let Some(motion) = entry.motion {
                        self.timeline.add_motion(node, motion, self.budget)?;
                    }
                    parent = Some(node);
                }
            }
            let node = parent.ok_or_else(|| invalid("expected a projected node"))?;
            self.scene[node].is_site = prim_type == "Xform"
                && matches!(prim.value("baozi:isSite"), Some(Value::Bool(true)));
            self.scene[node].visible = authored_visible
                || rigid
                    && matches!(
                        prim.value("baozi:kinematicVisible"),
                        Some(Value::Bool(true))
                    );
            if rigid {
                match physics::rigid_body(prim, self.units) {
                    Ok(body) => self.scene[node].rigid_body = body,
                    Err(reason) => physics::omit(&mut self.scene, ctx, index.path(row), reason)?,
                }
            }
            if xform.reset && inherits_invisibility {
                self.scene[first_node.unwrap_or(node)].visible = false;
            }
            if !is_geometry(prim_type) {
                custom_properties::capture(prim, &mut self.scene[node].metadata, self.budget, ctx)?;
            }
            nodes[row] = Some(node);
            if point_instancer {
                // Prototype descendants are only visited through the relationship targets.
                push(&mut point_instancers, (row, node), self.budget)?;
                row = index.ends[row];
                continue;
            }
            if is_geometry(prim_type)
                || matches!(
                    prim_type,
                    "Camera" | "DistantLight" | "SphereLight" | "RectLight" | "DiskLight"
                )
            {
                push(&mut attachments, (row, node), self.budget)?;
            }
            row += 1;
        }
        physics::joints::project(
            joints,
            index,
            &nodes,
            &mut self.scene,
            &self.timeline,
            self.units,
            self.budget,
            ctx,
        )?;
        physics::collision_filters(index, &nodes, &mut self.scene, self.budget, ctx)?;
        let mut meshes = MeshScope {
            files,
            nodes: &nodes,
            skeletons: Skeletons::default(),
            material_ancestors: MaterialAncestors::default(),
            display_ancestors: DisplayAncestors::default(),
        };
        for (row, node) in attachments {
            ctx.check_cancelled()?;
            let prim = index.nth(row);
            match prim.type_name.as_ref() {
                "Camera" => visuals::camera(prim, node, &mut self.scene, self.budget, ctx)?,
                "DistantLight" | "SphereLight" | "RectLight" | "DiskLight" => {
                    visuals::light(prim, node, &mut self.scene, self.budget, ctx)?
                }
                _ => self.mesh(index, row, node, &mut meshes, ctx)?,
            }
        }
        self.project_instancers(index, point_instancers, &mut meshes, ctx)?;
        for (row, &node) in nodes.iter().enumerate() {
            xform::checkpoint(row, ctx)?;
            if let Some(node) = node
                && index.nth(row).type_name == "Skeleton"
            {
                meshes.skeletons.project_unbound(
                    index,
                    row,
                    node,
                    &mut self.scene,
                    &mut self.timeline,
                    self.budget,
                    ctx,
                )?;
            }
        }
        Ok(())
    }

    fn mesh<'layer>(
        &mut self,
        index: &Index<'layer, '_>,
        row: usize,
        node: NodeId,
        scope: &mut MeshScope<'_, 'layer>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let shapes = BlendShapes::read(index, row, self.budget, ctx)?;
        let mut geometry = self.mesh_geometry(
            index,
            row,
            shapes.has_normal_offsets(),
            &mut scope.display_ancestors,
            ctx,
        )?;
        shapes.apply(&mut geometry, self.budget, ctx)?;
        let projected_node = |row: usize| scope.nodes.get(row).copied().flatten();
        let skeleton_binding = scope.skeletons.bind(
            index,
            row,
            projected_node,
            &mut geometry,
            &mut self.scene,
            &mut self.timeline,
            self.budget,
            ctx,
        )?;
        let id = self.store_mesh(
            index,
            row,
            scope.files,
            &mut scope.material_ancestors,
            geometry,
            ctx,
        )?;
        let instance = add_instance(&mut self.scene, node, id, self.budget)?;
        self.scene[instance].skin = skeleton_binding.skin;
        physics::apply_collider(index, row, instance, &mut self.scene, ctx)?;
        skeleton_binding.animate_morphs(
            &mut self.scene[id],
            shapes.tokens(),
            instance,
            &mut self.timeline,
            self.budget,
            ctx,
        )?;
        Ok(())
    }

    fn mesh_geometry<'layer>(
        &self,
        index: &Index<'layer, '_>,
        row: usize,
        morph_normals: bool,
        display_ancestors: &mut DisplayAncestors,
        ctx: &mut ImportContext<'_>,
    ) -> Result<mesh::Geometry<'layer>, ImportError> {
        ImportLimits::check_count(
            "meshes",
            self.scene.meshes.len() + 1,
            ctx.limits().max_meshes,
        )?;
        let prim = index.nth(row);
        let subsets = index
            .children(row)
            .map(|child| index.nth(child))
            .filter(|child| child.type_name == "GeomSubset");
        let mut geometry = if geom::supported(&prim.type_name) {
            geom::read(prim, self.budget, ctx)?
        } else if morph_normals {
            mesh::read_with_morph_normals(prim, subsets, self.budget, ctx)?
        } else {
            mesh::read(prim, subsets, self.budget, ctx)?
        };
        if let Some(name) = authored_display_name(prim) {
            geometry.mesh.name = Some(copy_text(name, ctx)?);
        }
        display_ancestors.apply(index, row, &mut geometry.mesh.primitives, self.budget, ctx)?;
        custom_properties::capture(prim, &mut geometry.mesh.metadata, self.budget, ctx)?;
        Ok(geometry)
    }
}

pub(crate) fn is_geometry(kind: &str) -> bool {
    kind == "Mesh" || geom::supported(kind)
}

pub(crate) fn prim_label<'a>(prim: &'a Prim<'_>) -> &'a str {
    authored_display_name(prim).unwrap_or(&prim.name)
}

fn authored_display_name<'a>(prim: &'a Prim<'_>) -> Option<&'a str> {
    match field(&prim.fields, "displayName") {
        Some(Value::Text(name)) => Some(name),
        _ => None,
    }
}

fn has_items(value: &Value<'_>) -> bool {
    !matches!(value, Value::None) && !value.is_empty_sequence()
}

fn authored_samples(value: &Value<'_>) -> bool {
    has_items(value) && !matches!(value, Value::Dictionary(samples) if samples.is_empty())
}

fn authored_visibility(
    prim: &Prim<'_>,
    path: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<bool>, ImportError> {
    if prim
        .value("visibility.timeSamples")
        .is_some_and(authored_samples)
    {
        ctx.recover(
            "usd.visibility_animation",
            format!("animated visibility at {path} cannot be represented; using the default"),
            None,
        )?;
    }
    match prim.value("visibility") {
        None => Ok(None),
        Some(Value::None) => Ok(Some(true)),
        Some(Value::Text(value)) if value == "inherited" => Ok(Some(true)),
        Some(Value::Text(value)) if value == "invisible" => Ok(Some(false)),
        _ => Err(invalid(format_args!(
            "visibility at {path} must be inherited or invisible"
        ))),
    }
}

fn metadata_bool(fields: &[Field<'_>], name: &str) -> Option<bool> {
    match field(fields, name)? {
        Value::Bool(value) => Some(*value),
        _ => None,
    }
}

fn check_prim_fields(
    prim: &Prim<'_>,
    path: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    if is_geometry(&prim.type_name) {
        return Ok(());
    }
    for property in &prim.properties {
        if let Some(name) = property.name.strip_suffix(".timeSamples")
            && !name.starts_with("xformOp:")
            && !matches!(name, "extentsHint" | "extent" | "visibility")
        {
            ctx.recover(
                "usd.animation_property",
                format!("animated property {name:?} at {path} is outside the runtime profile"),
                None,
            )?;
        }
    }
    Ok(())
}

pub(crate) fn add_node(
    scene: &mut Scene,
    parent: Option<NodeId>,
    name: Option<&str>,
    transform: AuthoredTransform64,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<NodeId, ImportError> {
    ImportLimits::check_count("nodes", scene.nodes.len() + 1, ctx.limits().max_nodes)?;
    let id =
        NodeId::try_from(scene.nodes.len()).map_err(|_| invalid("scene node IDs exceed u32"))?;
    let mut node = Node::new();
    node.parent = parent;
    node.name = name.map(|name| copy_text(name, ctx)).transpose()?;
    node.set_transform_f64(transform);
    push(&mut scene.nodes, node, budget)?;
    if let Some(parent) = parent {
        push(&mut scene[parent].children, id, budget)?;
    } else {
        push(&mut scene.roots, id, budget)?;
    }
    Ok(id)
}

fn add_instance(
    scene: &mut Scene,
    node: NodeId,
    mesh: MeshId,
    budget: &DecodeBudget,
) -> Result<MeshInstanceId, ImportError> {
    let instance = MeshInstanceId::try_from(scene.mesh_instances.len())
        .map_err(|_| invalid("scene mesh instance IDs exceed u32"))?;
    push(
        &mut scene.mesh_instances,
        baozi_core::MeshInstance::new(mesh, node),
        budget,
    )?;
    push(&mut scene[node].mesh_instances, instance, budget)?;
    Ok(instance)
}
