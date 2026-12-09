use std::collections::{BTreeMap, BTreeSet};

use baozi_model::csg::CsgControl;
use baozi_model::recipe::text::check_recipe_graph;
use baozi_model::recipe::{AttachToParent, InstanceNode, NodeDef, TrackValues};
use baozi_model::rig::{SkinBindDef, WeightStrategy};
use baozi_model::selector::{EdgeSelector, FaceSelector};
use baozi_model::socket::SocketRef;
use baozi_model::{ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe};

use crate::revision::invalid_model;
use crate::session::RecipeErrorFormatter;
use crate::{SessionError, SessionErrorKind};

#[cfg(test)]
mod m9_tests;
mod sockets;
mod targets;
#[cfg(test)]
mod tests;

type JointParents<'a> = BTreeMap<&'a str, Option<&'a str>>;
type SkeletonJoints<'a> = BTreeMap<&'a str, JointParents<'a>>;

pub(super) fn validate(
    recipe: &Recipe,
    budget: &ModelBudget,
    format_recipe_error: Option<&RecipeErrorFormatter<'_>>,
) -> Result<(), SessionError> {
    let placement_error =
        |mut error: SessionError, placement: &InstanceNode, group, indices: &[usize]| {
            if let Some(format) = format_recipe_error {
                let name = placement
                    .name
                    .as_deref()
                    .or(placement.source.as_deref())
                    .unwrap_or("pivot");
                let model_error = ModelError::new(ModelErrorKind::InvalidRecipe, error.message)
                    .at_placement(name, group, indices);
                error.message = format(&model_error);
            }
            error
        };
    let joints = skeleton_joints(recipe)?;
    for (name, material) in &recipe.materials {
        for slot in [
            &material.base_color_texture,
            &material.metallic_roughness_texture,
            &material.normal_texture,
            &material.emissive_texture,
            &material.occlusion_texture,
        ]
        .into_iter()
        .flatten()
        {
            require(recipe.textures.contains_key(&slot.texture), || {
                format!(
                    "material {name:?} references unknown texture {:?}",
                    slot.texture
                )
            })?;
        }
    }

    let mut socket_refs = Vec::new();
    let mut graph = BTreeMap::new();
    let mut needs_model_graph = recipe
        .animations
        .iter()
        .any(|track| matches!(track.values, TrackValues::MorphWeight { .. }));
    let has_live_fields = |placement: &InstanceNode| {
        !placement.morph_weights.is_empty()
            || placement.skin.as_ref().is_some_and(|skin| {
                skin.from_placement.is_some()
                    || skin.skin_index.is_some()
                    || skin.skeleton.is_none()
                    || matches!(
                        skin.weights,
                        WeightStrategy::BoneHeat { .. } | WeightStrategy::Transfer { .. }
                    )
            })
    };
    for (name, node) in &recipe.defs {
        let mut dependencies = def_edges!(node)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>();
        match node {
            NodeDef::Group { children } => {
                visit_placements(children, |placement, parent, indices| {
                    needs_model_graph |= has_live_fields(placement);
                    dependencies.extend(placement.source.as_deref());
                    dependencies.extend(placement.collision.as_deref());
                    check_placement(recipe, &joints, placement, parent, &mut socket_refs).map_err(
                        |error| placement_error(error, placement, Some(name.as_str()), indices),
                    )
                })?;
            }
            NodeDef::PaintMaterial { material, .. }
            | NodeDef::ExternalSolid {
                material: Some(material),
                ..
            } => {
                check_material(recipe, name, material)?;
            }
            NodeDef::DefineSockets { sockets, .. } => {
                let mut names = BTreeSet::new();
                for socket in sockets {
                    require(
                        !socket.name.is_empty()
                            && !socket.name.contains('/')
                            && names.insert(&socket.name),
                        || {
                            format!(
                                "definition {name:?} has an invalid or duplicate socket name {:?}",
                                socket.name
                            )
                        },
                    )?;
                }
            }
            NodeDef::AttachSocket {
                target,
                target_socket,
                child,
                child_socket,
                ..
            } => {
                socket_refs.extend([
                    (target.as_str(), target_socket),
                    (child.as_str(), child_socket),
                ]);
            }
            NodeDef::ExternalPart { .. }
            | NodeDef::SkeletonHull { .. }
            | NodeDef::LatticeDeform { .. }
            | NodeDef::TransferNormals { .. } => needs_model_graph = true,
            _ => {}
        }
        for needed in &dependencies {
            require(recipe.defs.contains_key(*needed), || {
                format!("definition {name:?} references unknown definition {needed:?}")
            })?;
        }
        graph.insert(name.as_str(), dependencies);
    }
    visit_placements(&recipe.roots, |placement, parent, indices| {
        needs_model_graph |= has_live_fields(placement);
        check_placement(recipe, &joints, placement, parent, &mut socket_refs)
            .map_err(|error| placement_error(error, placement, None, indices))
    })?;
    check_graph(&graph, budget)?;
    sockets::validate(recipe, socket_refs, budget)?;
    if needs_model_graph {
        check_recipe_graph(recipe, &mut ModelLedger::new(budget), CsgControl::default()).map_err(
            |error| match format_recipe_error {
                Some(format) => invalid(format(&error)),
                None => invalid_model(error),
            },
        )?;
        Ok(())
    } else {
        targets::validate(recipe, budget)
    }
}

// The same typed edge list drives validation and renaming. Group edges live on
// InstanceNode values and are visited alongside root placements.
macro_rules! def_edges {
    ($node:expr) => {
        match $node {
            NodeDef::Transform { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::Shell { source, .. }
            | NodeDef::InsetFaces { source, .. }
            | NodeDef::ExtrudeFaces { source, .. }
            | NodeDef::FaceFeature { source, .. }
            | NodeDef::Deform { source, .. }
            | NodeDef::LatticeDeform { source, .. }
            | NodeDef::BevelEdges { source, .. }
            | NodeDef::Subdivide { source, .. }
            | NodeDef::PaintMaterial { source, .. }
            | NodeDef::TagFaces { source, .. }
            | NodeDef::AsOrigin { source, .. }
            | NodeDef::AutoUv { source, .. }
            | NodeDef::BakeSurfaceMaps { source, .. }
            | NodeDef::ProjectDecal { source, .. }
            | NodeDef::ArrayLinear { source, .. }
            | NodeDef::ArrayRadial { source, .. }
            | NodeDef::DefineSockets { source, .. }
            | NodeDef::ConditionExternal { source, .. }
            | NodeDef::FitBounds { source, .. }
            | NodeDef::CollisionProxy { source, .. } => [Some(source), None],
            NodeDef::TransferNormals { source, mode, .. } => [
                Some(source),
                match mode {
                    baozi_model::NormalTransferMode::FromSurface { proxy } => Some(proxy),
                    _ => None,
                },
            ],
            NodeDef::Boolean { left, right, .. }
            | NodeDef::Align {
                source: left,
                target: right,
                ..
            }
            | NodeDef::PlaceOnTop {
                target: left,
                child: right,
                ..
            }
            | NodeDef::AttachSocket {
                target: left,
                child: right,
                ..
            } => [Some(left), Some(right)],
            NodeDef::Group { .. }
            | NodeDef::Box { .. }
            | NodeDef::ChamferedBox { .. }
            | NodeDef::Cylinder { .. }
            | NodeDef::Cone { .. }
            | NodeDef::Sphere { .. }
            | NodeDef::Capsule { .. }
            | NodeDef::Torus { .. }
            | NodeDef::Extrude { .. }
            | NodeDef::Revolve { .. }
            | NodeDef::Sweep { .. }
            | NodeDef::Loft { .. }
            | NodeDef::SkeletonHull { .. }
            | NodeDef::ExternalPart { .. }
            | NodeDef::ExternalSolid { .. } => [None, None],
            _ => {
                return Err(invalid(
                    "cannot resolve references for an unsupported operation",
                ))
            }
        }
    };
}
use def_edges;

pub(super) fn rename_def(
    recipe: &mut Recipe,
    from: &str,
    to: &str,
    rewrite_refs: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), SessionError> {
    if from == to || recipe.defs.contains_key(to) {
        return Err(super::invalid_edit(format!(
            "definition {to:?} is already in use"
        )));
    }
    if !recipe.defs.contains_key(from) {
        return Err(super::missing("definition", from));
    }

    // Account for the key and all matching references before growing any strings.
    let growth = to.len().saturating_sub(from.len());
    if growth != 0 {
        charge_rename_growth(ledger, growth)?;
        if rewrite_refs {
            visit_def_references(recipe, control, |reference| {
                if reference == from {
                    charge_rename_growth(ledger, growth)?;
                }
                Ok(())
            })?;
        }
    }

    if rewrite_refs {
        visit_def_references(recipe, control, |reference| {
            if reference == from {
                replace_name(reference, to)?;
            }
            Ok(())
        })?;
    }
    control.check().map_err(invalid_model)?;
    let (mut name, def) = recipe.defs.remove_entry(from).expect("checked definition");
    replace_name(&mut name, to)?;
    recipe.defs.insert(name, def);
    Ok(())
}

fn charge_rename_growth(ledger: &mut ModelLedger, growth: usize) -> Result<(), SessionError> {
    ledger
        .charge_recipe_bytes(growth)
        .and_then(|()| ledger.charge_memory(growth))
        .map_err(|error| {
            SessionError::new(
                SessionErrorKind::BudgetExceeded,
                format!("definition rename growth: {error}"),
            )
        })
}

fn replace_name(reference: &mut String, to: &str) -> Result<(), SessionError> {
    reference
        .try_reserve_exact(to.len().saturating_sub(reference.len()))
        .map_err(|error| SessionError::new(SessionErrorKind::BudgetExceeded, error))?;
    reference.clear();
    reference.push_str(to);
    Ok(())
}

fn visit_def_references(
    recipe: &mut Recipe,
    control: CsgControl<'_>,
    mut visit: impl FnMut(&mut String) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    fn placements(
        nodes: &mut [InstanceNode],
        control: CsgControl<'_>,
        visit: &mut impl FnMut(&mut String) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        for node in nodes {
            control.check().map_err(invalid_model)?;
            for source in node.source.iter_mut().chain(&mut node.collision) {
                visit(source)?;
            }
            placements(&mut node.children, control, visit)?;
        }
        Ok(())
    }

    fn face_origins(
        selector: &mut FaceSelector,
        control: CsgControl<'_>,
        visit: &mut impl FnMut(&mut String) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        control.check().map_err(invalid_model)?;
        match selector {
            FaceSelector::FromPart(name) => visit(name),
            FaceSelector::And(items) | FaceSelector::Or(items) => items
                .iter_mut()
                .try_for_each(|item| face_origins(item, control, visit)),
            FaceSelector::Not(item) => face_origins(item, control, visit),
            _ => Ok(()),
        }
    }

    fn edge_origins(
        selector: &mut EdgeSelector,
        control: CsgControl<'_>,
        visit: &mut impl FnMut(&mut String) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        control.check().map_err(invalid_model)?;
        match selector {
            EdgeSelector::OnSeam { a, b } => {
                visit(a)?;
                visit(b)
            }
            EdgeSelector::And(items) | EdgeSelector::Or(items) => items
                .iter_mut()
                .try_for_each(|item| edge_origins(item, control, visit)),
            EdgeSelector::Not(item) => edge_origins(item, control, visit),
            _ => Ok(()),
        }
    }

    for node in recipe.defs.values_mut() {
        control.check().map_err(invalid_model)?;
        for reference in def_edges!(&mut *node).into_iter().flatten() {
            visit(reference)?;
        }
        let selector = match node {
            NodeDef::FaceFeature { selector, .. } => Some(selector),
            _ => super::slots::face_selector_mut(node).map(|(_, selector)| selector),
        };
        if let Some(selector) = selector {
            face_origins(selector, control, &mut visit)?;
        }
        match node {
            NodeDef::Group { children } => placements(children, control, &mut visit)?,
            NodeDef::BevelEdges { selector, .. } => edge_origins(selector, control, &mut visit)?,
            NodeDef::Subdivide { creases, .. } => {
                for crease in creases {
                    edge_origins(&mut crease.selector, control, &mut visit)?;
                }
            }
            _ => {}
        }
    }
    placements(&mut recipe.roots, control, &mut visit)
}

pub(super) fn authored_placement<'a>(
    recipe: &'a mut Recipe,
    name: &str,
) -> Result<&'a mut InstanceNode, SessionError> {
    fn find<'a>(nodes: &'a mut [InstanceNode], name: &str) -> Option<&'a mut InstanceNode> {
        for node in nodes {
            if node.name.as_deref() == Some(name) {
                return Some(node);
            }
            if let Some(node) = find(&mut node.children, name) {
                return Some(node);
            }
        }
        None
    }

    let mut found = false;
    for nodes in
        std::iter::once(recipe.roots.as_slice()).chain(recipe.defs.values().filter_map(group))
    {
        visit_placements(nodes, |node, _, _| {
            if node.name.as_deref() == Some(name) && std::mem::replace(&mut found, true) {
                return Err(super::invalid_edit(format!(
                    "authored placement name {name:?} is ambiguous"
                )));
            }
            Ok(())
        })?;
    }
    if !found {
        let reason = if recipe
            .defs
            .values()
            .any(|node| generated_names(node).contains(&Some(name)))
        {
            "names a generated placement"
        } else if name.contains('/')
            || recipe
                .skeletons
                .values()
                .any(|skeleton| skeleton.joints.iter().any(|joint| joint.name == name))
        {
            "can identify a joint target"
        } else {
            "does not exist"
        };
        return Err(super::invalid_edit(format!(
            "placement {name:?} {reason}; an authored placement is required"
        )));
    }
    if let Some(node) = find(&mut recipe.roots, name) {
        return Ok(node);
    }
    for def in recipe.defs.values_mut() {
        if let NodeDef::Group { children } = def
            && let Some(node) = find(children, name)
        {
            return Ok(node);
        }
    }
    unreachable!("the same authored traversal already found the placement")
}

fn group(node: &NodeDef) -> Option<&[InstanceNode]> {
    match node {
        NodeDef::Group { children } => Some(children),
        _ => None,
    }
}

fn generated_names(node: &NodeDef) -> [Option<&str>; 2] {
    match node {
        NodeDef::AttachSocket {
            target_name,
            child_name,
            ..
        }
        | NodeDef::PlaceOnTop {
            target_name,
            child_name,
            ..
        } => [target_name.as_deref(), child_name.as_deref()],
        _ => [None; 2],
    }
}

fn visit_placements<'a>(
    nodes: &'a [InstanceNode],
    mut visit: impl FnMut(
        &'a InstanceNode,
        Option<&'a InstanceNode>,
        &[usize],
    ) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    let mut stack = vec![(nodes.iter().enumerate(), None)];
    let mut indices = Vec::new();
    while let Some((siblings, parent)) = stack.last_mut() {
        if let Some((index, node)) = siblings.next() {
            indices.push(index);
            visit(node, *parent, &indices)?;
            if node.children.is_empty() {
                indices.pop();
            } else {
                stack.push((node.children.iter().enumerate(), Some(node)));
            }
        } else {
            stack.pop();
            indices.pop();
        }
    }
    Ok(())
}

fn check_placement<'a>(
    recipe: &Recipe,
    joints: &SkeletonJoints<'_>,
    placement: &'a InstanceNode,
    parent: Option<&'a InstanceNode>,
    socket_refs: &mut Vec<(&'a str, &'a SocketRef)>,
) -> Result<(), SessionError> {
    let name = placement
        .name
        .as_deref()
        .or(placement.source.as_deref())
        .unwrap_or("pivot");
    for source in placement.source.iter().chain(&placement.collision) {
        require(recipe.defs.contains_key(source), || {
            format!("placement {name:?} references unknown definition {source:?}")
        })?;
    }
    if let Some(material) = &placement.material {
        check_material(recipe, name, material)?;
    }
    if let Some(skin) = &placement.skin {
        check_skin(joints, name, skin)?;
    }
    if let Some(attach) = &placement.attach {
        let source = placement.source.as_deref().ok_or_else(|| {
            invalid(format!(
                "attachment on {name:?} requires a placement source"
            ))
        })?;
        let parent = parent
            .filter(|_| !placement.ground)
            .and_then(|parent| parent.source.as_deref())
            .ok_or_else(|| {
                invalid(format!(
                    "attachment on {name:?} requires a parent with a source and cannot be grounded"
                ))
            })?;
        if let AttachToParent::Socket {
            parent_socket,
            child_socket,
            ..
        } = attach
        {
            socket_refs.extend([(parent, parent_socket), (source, child_socket)]);
        }
    }
    Ok(())
}

fn check_material(recipe: &Recipe, owner: &str, material: &str) -> Result<(), SessionError> {
    require(recipe.materials.contains_key(material), || {
        format!("{owner:?} references unknown material {material:?}")
    })
}

fn skeleton_joints(recipe: &Recipe) -> Result<SkeletonJoints<'_>, SessionError> {
    let mut skeletons = BTreeMap::new();
    for (name, skeleton) in &recipe.skeletons {
        let mut parents = BTreeMap::new();
        for joint in &skeleton.joints {
            require(
                parents
                    .insert(joint.name.as_str(), joint.parent.as_deref())
                    .is_none(),
                || format!("skeleton {name:?} has duplicate joint {:?}", joint.name),
            )?;
        }
        let mut complete = BTreeSet::new();
        for &joint in parents.keys() {
            let mut seen = BTreeSet::new();
            let mut current = Some(joint);
            while let Some(at) = current.filter(|at| !complete.contains(at)) {
                require(seen.insert(at), || {
                    format!("skeleton {name:?} has a joint cycle at {at:?}")
                })?;
                current = *parents.get(at).ok_or_else(|| {
                    invalid(format!(
                        "skeleton {name:?} references unknown parent joint {at:?}"
                    ))
                })?;
            }
            complete.extend(seen);
        }
        skeletons.insert(name.as_str(), parents);
    }
    Ok(skeletons)
}

fn check_skin(
    joints: &SkeletonJoints<'_>,
    name: &str,
    skin: &SkinBindDef,
) -> Result<(), SessionError> {
    let Some(skeleton_name) = skin.skeleton.as_deref() else {
        return Ok(());
    };
    let skeleton = joints.get(skeleton_name).ok_or_else(|| {
        invalid(format!(
            "placement {name:?} references unknown skeleton {skeleton_name:?}"
        ))
    })?;
    let check = |joint: &str| {
        require(skeleton.contains_key(joint), || {
            format!(
                "placement {name:?} references unknown joint {joint:?} of skeleton {skeleton_name:?}"
            )
        })
    };
    match &skin.weights {
        WeightStrategy::Rigid { joint } => check(joint)?,
        WeightStrategy::AxisGradient { stops, .. } => {
            for stop in stops {
                check(&stop.joint)?;
            }
        }
        WeightStrategy::ByFaceTag {
            rules,
            fallback_joint,
        } => {
            check(fallback_joint)?;
            for joint in rules.values() {
                check(joint)?;
            }
        }
        WeightStrategy::BoneHeat { allowed_bones, .. } => {
            for joint in allowed_bones {
                check(joint)?;
            }
        }
        WeightStrategy::BoneProximity { .. } | WeightStrategy::Transfer { .. } => {}
        _ => return Err(invalid("unsupported skin weighting strategy")),
    }
    Ok(())
}

fn check_graph(
    graph: &BTreeMap<&str, Vec<&str>>,
    budget: &ModelBudget,
) -> Result<(), SessionError> {
    let mut ledger = ModelLedger::new(budget);
    let mut complete = BTreeMap::new();
    for (&name, edges) in graph {
        if complete.contains_key(name) {
            continue;
        }
        let mut stack = vec![(name, edges.iter(), 1_usize)];
        ledger.enter_node(name).map_err(invalid_model)?;
        while let Some((name, edges, height)) = stack.last_mut() {
            if let Some(&next) = edges.next() {
                if let Some(&known) = complete.get(next) {
                    *height = (*height).max(1 + known);
                } else {
                    ledger.enter_node(next).map_err(invalid_model)?;
                    stack.push((next, graph[next].iter(), 1));
                }
            } else {
                ledger.check_depth(*height).map_err(invalid_model)?;
                let (name, height) = (*name, *height);
                complete.insert(name, height);
                stack.pop();
                ledger.exit_node();
                if let Some((_, _, parent_height)) = stack.last_mut() {
                    *parent_height = (*parent_height).max(1 + height);
                }
            }
        }
    }
    Ok(())
}

fn require(ok: bool, message: impl FnOnce() -> String) -> Result<(), SessionError> {
    if !ok {
        return Err(invalid(message()));
    }
    Ok(())
}

fn invalid(message: impl std::fmt::Display) -> SessionError {
    SessionError::new(SessionErrorKind::InvalidRecipe, message)
}
