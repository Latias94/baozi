use std::ops::Range;

use baozi_core::{
    AnimationChannel, AnimationClip, AuthoredTransform, Axis, MeshId, MeshInstanceId, Node, NodeId,
    Scene, SceneSpace, UvOrigin,
};
use baozi_import::{AssetPath, DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::{
    Files, copy_text, decode, invalid, is_layer_path,
    layer::{Field, Layer, ListOp, Prim, Reference, Specifier, Value, field, push},
    material::Materials,
    mesh,
    skel::Skeletons,
    visuals, xform,
};

use self::material_bindings::MaterialAncestors;

mod material_bindings;

pub(crate) struct Index<'a, 'data> {
    layer: &'a Layer<'data>,
    paths: Vec<String>,
    ordinals: Vec<usize>,
    ends: Vec<usize>,
}

impl<'a, 'data> Index<'a, 'data> {
    fn new(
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
        .map(|row| copy_text(&index.nth(row).name, context))
        .transpose()?;
    scene.space = space(layer)?;
    let mut projection = Projection {
        scene,
        materials: Materials::default(),
        timeline: Timeline::new(layer)?,
        active: Vec::new(),
        budget,
    };
    projection.project_scope(
        &index,
        Scope::new(files, 0..layer.prims.len(), None),
        context,
    )?;
    projection.timeline.finish(&mut projection.scene, budget)?;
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

struct Scope<'a> {
    files: &'a Files<'a>,
    range: Range<usize>,
    host: Option<NodeId>,
    skip_root_transform: bool,
}

impl<'a> Scope<'a> {
    fn new(files: &'a Files<'a>, range: Range<usize>, host: Option<NodeId>) -> Self {
        Self {
            files,
            range,
            host,
            skip_root_transform: false,
        }
    }
}

struct Projection<'a> {
    scene: Scene,
    materials: Materials,
    timeline: Timeline,
    active: Vec<(AssetPath, String)>,
    budget: &'a DecodeBudget,
}

struct MeshScope<'a, 'layer> {
    files: &'a Files<'a>,
    nodes: &'a [Option<NodeId>],
    start: usize,
    skeletons: Skeletons,
    material_ancestors: MaterialAncestors<'layer>,
}

impl Projection<'_> {
    fn project_scope(
        &mut self,
        index: &Index<'_, '_>,
        scope: Scope<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if field(&index.layer.fields, "subLayers").is_some_and(has_items) {
            ctx.recover(
                "usd.composition",
                "sublayer stacks are outside the OpenUSD runtime profile",
                None,
            )?;
        }
        let start = scope.range.start;
        let mut nodes = self
            .budget
            .array(scope.range.len(), "OpenUSD projected nodes")?;
        nodes.resize(scope.range.len(), None);
        let mut attachments = Vec::new();
        let mut row = start;
        while row < scope.range.end {
            ctx.check_cancelled()?;
            let prim = index.nth(row);
            let mut parent = prim
                .parent
                .filter(|&parent| parent >= start)
                .map_or(scope.host, |parent| nodes[parent - start]);
            if prim.specifier == Specifier::Class
                || metadata_bool(&prim.fields, "active") == Some(false)
            {
                row = index.ends[row];
                continue;
            }
            if prim.specifier == Specifier::Over {
                ctx.recover(
                    "usd.composition",
                    format!("uncomposed override at {}", index.path(row)),
                    None,
                )?;
                row = index.ends[row];
                continue;
            }
            let formulation = match prim.type_name.as_ref() {
                "Material" | "Shader" | "NodeGraph" | "GeomSubset" | "SkelAnimation" => {
                    row = index.ends[row];
                    continue;
                }
                "" | "Scope" | "Xform" | "SkelRoot" | "Skeleton" | "Mesh" | "Camera"
                | "DistantLight" | "SphereLight" | "RectLight" | "DiskLight" => {
                    prim.type_name.as_ref()
                }
                kind => {
                    ctx.recover(
                        "usd.prim_type",
                        format!("unsupported {kind} prim at {}", index.path(row)),
                        None,
                    )?;
                    ""
                }
            };
            check_prim_fields(prim, index.path(row), ctx)?;
            let mut transform_steps = if row == start && scope.skip_root_transform {
                Vec::new()
            } else {
                let xform = xform::read(prim, self.budget, ctx)?;
                if xform.reset {
                    parent = None;
                }
                xform.steps
            };
            if transform_steps.is_empty() {
                let node = add_node(
                    &mut self.scene,
                    parent,
                    Some(&prim.name),
                    AuthoredTransform::IDENTITY,
                    self.budget,
                    ctx,
                )?;
                parent = Some(node);
            } else {
                let last = transform_steps.len() - 1;
                for (step, entry) in transform_steps.drain(..).enumerate() {
                    let name = (step == last).then_some(prim.name.as_ref());
                    let node =
                        add_node(&mut self.scene, parent, name, entry.value, self.budget, ctx)?;
                    if let Some(motion) = entry.motion {
                        self.timeline.add_motion(node, motion, self.budget)?;
                    }
                    parent = Some(node);
                }
            }
            let node = parent.ok_or_else(|| invalid("expected a projected node"))?;
            nodes[row - start] = Some(node);
            let arc = arc(prim, index.path(row), ctx)?;
            if arc.is_some()
                || matches!(
                    formulation,
                    "Mesh" | "Camera" | "DistantLight" | "SphereLight" | "RectLight" | "DiskLight"
                )
            {
                push(&mut attachments, (row, node, formulation, arc), self.budget)?;
            }
            row += 1;
        }
        let mut meshes = MeshScope {
            files: scope.files,
            nodes: &nodes,
            start,
            skeletons: Skeletons::default(),
            material_ancestors: MaterialAncestors::default(),
        };
        for (row, node, formulation, arc) in attachments {
            ctx.check_cancelled()?;
            let prim = index.nth(row);
            match formulation {
                "Mesh" => self.mesh(index, row, node, &mut meshes, ctx)?,
                "Camera" => visuals::camera(prim, node, &mut self.scene, self.budget, ctx)?,
                "DistantLight" | "SphereLight" | "RectLight" | "DiskLight" => {
                    visuals::light(prim, node, &mut self.scene, self.budget, ctx)?
                }
                _ => {}
            }
            if let Some(arc) = arc {
                if formulation == "Mesh"
                    || index
                        .children(row)
                        .any(|child| index.nth(child).specifier == Specifier::Over)
                {
                    ctx.recover(
                        "usd.composition",
                        format!(
                            "cannot merge local geometry or descendant overrides at {}",
                            index.path(row)
                        ),
                        None,
                    )?;
                } else {
                    self.project_reference(&arc, index, row, node, scope.files, ctx)?;
                }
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
        ImportLimits::check_count(
            "meshes",
            self.scene.meshes.len() + 1,
            ctx.limits().max_meshes,
        )?;
        let prim = index.nth(row);
        let double_sided = match prim.value("doubleSided") {
            Some(Value::Bool(value)) => *value,
            None | Some(Value::None) => false,
            _ => return Err(invalid("doubleSided must be a boolean")),
        };
        let subsets = index
            .children(row)
            .map(|child| index.nth(child))
            .filter(|child| child.type_name == "GeomSubset");
        let mut geometry = mesh::read(prim, subsets, self.budget, ctx)?;
        let projected_node = |row: usize| {
            row.checked_sub(scope.start)
                .and_then(|row| scope.nodes.get(row))
                .copied()
                .flatten()
        };
        let skin = scope.skeletons.bind(
            index,
            row,
            projected_node,
            &mut geometry,
            &mut self.scene,
            &mut self.timeline,
            self.budget,
            ctx,
        )?;
        let inherited = scope
            .material_ancestors
            .resolve(index, row, self.budget, ctx)?;
        let inherited_target =
            inherited.map(|(owner, binding)| (index.path(owner), binding.target));
        let strong_ancestor = inherited.is_some_and(|(_, binding)| binding.stronger);
        for ((primitive, binding), owner) in geometry
            .mesh
            .primitives
            .iter_mut()
            .zip(geometry.bindings)
            .zip(geometry.binding_owners)
        {
            ctx.check_cancelled()?;
            let binding = binding.filter(|_| !strong_ancestor);
            let owner = owner.filter(|_| binding.is_some());
            let path = index.path(row);
            let mut subset_path = String::new();
            let _reservation = if let Some(subset) = owner {
                let length = path.len().saturating_add(1).saturating_add(subset.len());
                let reservation =
                    ctx.reserve_bytes("OpenUSD material binding path", length as u64)?;
                subset_path.try_reserve_exact(length).map_err(|_| {
                    ImportError::allocation("OpenUSD material binding path", length)
                })?;
                subset_path.push_str(path);
                subset_path.push('/');
                subset_path.push_str(subset);
                Some(reservation)
            } else {
                None
            };
            let owner_path = owner.map_or(path, |_| subset_path.as_str());
            if let Some((owner_path, binding)) = binding
                .map(|binding| (owner_path, binding))
                .or(inherited_target)
            {
                primitive.material = self.materials.resolve(
                    binding,
                    owner_path,
                    index,
                    scope.files,
                    primitive,
                    double_sided,
                    &mut self.scene,
                    self.budget,
                    ctx,
                )?;
            }
            if primitive.material.is_none() && double_sided {
                primitive.material = Some(
                    self.materials
                        .default_double_sided(&mut self.scene, self.budget)?,
                );
            }
        }
        let id = MeshId::try_from(self.scene.meshes.len())
            .map_err(|_| invalid("scene mesh IDs exceed u32"))?;
        push(&mut self.scene.meshes, geometry.mesh, self.budget)?;
        let instance = add_instance(&mut self.scene, node, id, self.budget)?;
        self.scene[instance].skin = skin;
        Ok(())
    }

    fn project_reference(
        &mut self,
        arc: &ArcTarget<'_>,
        index: &Index<'_, '_>,
        row: usize,
        node: NodeId,
        files: &Files<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        ImportLimits::check_count(
            "OpenUSD composition depth",
            self.active.len() + 1,
            ctx.limits().max_depth.min(32),
        )?;
        let local_order = index.nth(row).value("xformOpOrder").is_some();
        if let Some(asset) = arc.asset {
            let resolved = files.read_path(asset, ctx, |_| Ok(()));
            let (path, bytes) = match resolved {
                Ok(resolved) => resolved,
                Err(error) if error.is_not_found() => {
                    return ctx.recover("usd.reference", error.to_string(), None);
                }
                Err(error) => return Err(error),
            };
            if !is_layer_path(&path) {
                return ctx.recover(
                    "usd.reference",
                    format!("unsupported layer asset {path}"),
                    None,
                );
            }
            let referenced = decode(&bytes, &path, self.budget, ctx)?;
            if time_code_rate(&referenced.fields)? != self.timeline.rate {
                ctx.recover(
                    "usd.reference_time",
                    "referenced layer has a different time-code rate",
                    None,
                )?;
            }
            let nested = Index::new(&referenced, self.budget, ctx)?;
            self.project_target(
                arc.target,
                &nested,
                node,
                &files.layer(&path),
                local_order,
                ctx,
            )
        } else {
            self.project_target(arc.target, index, node, files, local_order, ctx)
        }
    }

    fn project_target(
        &mut self,
        target: Option<&str>,
        index: &Index<'_, '_>,
        node: NodeId,
        files: &Files<'_>,
        skip_root_transform: bool,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let choice = match target {
            Some(path) => index.ordinal(path),
            None => index.default_prim(),
        };
        let Some(root) = choice else {
            return ctx.recover(
                "usd.reference",
                format!(
                    "cannot resolve referenced prim {target:?} in {}",
                    files.origin
                ),
                None,
            );
        };
        let path = index.path(root);
        if self
            .active
            .iter()
            .any(|(origin, active)| origin == files.origin && active == path)
        {
            return Err(invalid(format_args!("cyclic reference to {path}")));
        }
        let origin = files.origin.clone();
        push(
            &mut self.active,
            (origin, copy_text(path, ctx)?),
            self.budget,
        )?;
        let mut scope = Scope::new(files, root..index.ends[root], Some(node));
        scope.skip_root_transform = skip_root_transform;
        let result = self.project_scope(index, scope, ctx);
        self.active.pop();
        result
    }
}

fn arc<'a>(
    prim: &'a Prim<'_>,
    path: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<ArcTarget<'a>>, ImportError> {
    let mut result = None;
    for field in &prim.fields {
        if !matches!(field.name.as_ref(), "references" | "payload" | "payloads")
            || !has_items(&field.value)
        {
            continue;
        }
        let item = if let Value::Array(items) = &field.value {
            if let [item] = items.as_slice() {
                Some(item)
            } else {
                None
            }
        } else {
            Some(&field.value)
        };
        let target = match item {
            Some(Value::Reference(Reference {
                asset,
                target,
                offset,
                scale,
            })) if *offset == 0.0 && *scale == 1.0 => Some(ArcTarget {
                asset: asset.as_deref(),
                target: target.as_deref(),
            }),
            Some(Value::Asset(asset)) => Some(ArcTarget {
                asset: Some(asset),
                target: None,
            }),
            Some(Value::Path(path)) => Some(ArcTarget {
                asset: None,
                target: Some(path),
            }),
            _ => None,
        };
        if result.is_some()
            || target.is_none()
            || matches!(field.operation, Some(ListOp::Delete | ListOp::Reorder))
        {
            ctx.recover(
                "usd.composition",
                format!("unsupported list editing or time mapping at {path}"),
                None,
            )?;
            return Ok(None);
        }
        result = target;
    }
    Ok(result)
}

struct ArcTarget<'a> {
    asset: Option<&'a str>,
    target: Option<&'a str>,
}

fn has_items(value: &Value<'_>) -> bool {
    !matches!(value, Value::None) && value.sequence().is_none_or(|items| !items.is_empty())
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
    for field in &prim.fields {
        if matches!(
            field.name.as_ref(),
            "inherits" | "specializes" | "variantSet" | "variantSets" | "variants" | "relocates"
        ) && has_items(&field.value)
        {
            ctx.recover(
                "usd.composition",
                format!("unsupported {} composition at {path}", field.name),
                None,
            )?;
        }
    }
    for property in &prim.properties {
        if prim.type_name != "Mesh"
            && let Some(name) = property.name.strip_suffix(".timeSamples")
            && !name.starts_with("xformOp:")
            && !matches!(name, "extentsHint" | "extent")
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
    transform: AuthoredTransform,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<NodeId, ImportError> {
    ImportLimits::check_count("nodes", scene.nodes.len() + 1, ctx.limits().max_nodes)?;
    let id =
        NodeId::try_from(scene.nodes.len()).map_err(|_| invalid("scene node IDs exceed u32"))?;
    let mut node = Node::new();
    node.parent = parent;
    node.name = name.map(|name| copy_text(name, ctx)).transpose()?;
    node.transform = transform;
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

pub(crate) struct Timeline {
    start: Option<f64>,
    end: Option<f64>,
    rate: f64,
    motions: Vec<(NodeId, xform::Motion)>,
    raw_channels: Vec<AnimationChannel>,
}

fn time_code_rate(fields: &[Field<'_>]) -> Result<f64, ImportError> {
    let read = |name| field(fields, name).map(xform::scalar).transpose();
    let rate = read("timeCodesPerSecond")?
        .or(read("framesPerSecond")?)
        .unwrap_or(24.0);
    if rate <= 0.0 {
        return Err(invalid("invalid stage animation rate"));
    }
    Ok(rate)
}

impl Timeline {
    fn new(layer: &Layer<'_>) -> Result<Self, ImportError> {
        let value = |name| field(&layer.fields, name).map(xform::scalar).transpose();
        let start = value("startTimeCode")?;
        let end = value("endTimeCode")?;
        let rate = time_code_rate(&layer.fields)?;
        if start.zip(end).is_some_and(|(start, end)| start > end) {
            return Err(invalid("invalid stage animation time range"));
        }
        Ok(Self {
            start,
            end,
            rate,
            motions: Vec::new(),
            raw_channels: Vec::new(),
        })
    }

    fn add_motion(
        &mut self,
        node: NodeId,
        motion: xform::Motion,
        budget: &DecodeBudget,
    ) -> Result<(), ImportError> {
        push(&mut self.motions, (node, motion), budget)
    }

    pub(crate) fn add_channel(
        &mut self,
        channel: AnimationChannel,
        budget: &DecodeBudget,
    ) -> Result<(), ImportError> {
        push(&mut self.raw_channels, channel, budget)
    }

    fn finish(self, scene: &mut Scene, budget: &DecodeBudget) -> Result<(), ImportError> {
        if self.motions.is_empty() && self.raw_channels.is_empty() {
            return Ok(());
        }
        let times = self
            .motions
            .iter()
            .map(|(_, motion)| motion.times.as_slice())
            .chain(
                self.raw_channels
                    .iter()
                    .map(|channel| channel.timestamps.as_slice()),
            );
        let mut first = self.start.unwrap_or(f64::INFINITY);
        let mut last = self.end.unwrap_or(f64::NEG_INFINITY);
        for timeline in times {
            if let (Some(&start), Some(&end)) = (timeline.first(), timeline.last()) {
                first = first.min(start);
                last = last.max(end);
            }
        }
        let mut channels = self.raw_channels;
        for channel in &mut channels {
            for time in &mut channel.timestamps {
                *time = (*time - first) / self.rate;
            }
            if channel.timestamps.iter().any(|time| !time.is_finite())
                || channel.timestamps.windows(2).any(|pair| pair[0] >= pair[1])
            {
                return Err(invalid(
                    "time codes lose ordering when converted to seconds",
                ));
            }
        }
        for (node, motion) in self.motions {
            push(
                &mut channels,
                motion.channel(node, first, self.rate)?,
                budget,
            )?;
        }
        let duration = (last - first) / self.rate;
        if !duration.is_finite() {
            return Err(invalid("time-code range exceeds finite clip duration"));
        }
        push(
            &mut scene.animations,
            AnimationClip::new(duration, channels),
            budget,
        )
    }
}
