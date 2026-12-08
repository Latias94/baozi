mod animation;
mod attachment;
mod baozi_extras;
mod instancing;

use std::collections::HashMap;
use std::mem::size_of;

use baozi_core::{
    AuthoredTransform, CameraId, GeometryRoleFlags, LightId, Mat4, MeshId, MeshInstance,
    MeshInstanceId, MetadataValue, Node, NodeId, Quat, Scene, Skin, SkinId, Vec3,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::{
    Diagnostic, DiagnosticSubject, ImportContext, ImportError, ImportErrorKind, ImportLimits,
    ImportMode,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::accessor::{AccessorData, Component, Shape};
use crate::budget::{DecodeBudget, decoded_array};
use crate::integer;
use crate::mesh::read_mesh;
use crate::resources::{DecodeContext, Resources};
use crate::schema::{Document, Extensions, NODE_VISIBILITY, id, item, metadata_value};
use crate::{GltfOptions, GltfSceneSelection};

pub(crate) use animation::{RawAnimation, read_animations};
use attachment::Attachments;
pub(crate) use attachment::RawCamera;

#[derive(Deserialize)]
pub(crate) struct RawScene {
    name: Option<String>,
    #[serde(default, deserialize_with = "integer::optional_vec")]
    nodes: Option<Vec<usize>>,
    pub(crate) extensions: Option<Extensions>,
    extras: Option<Box<RawValue>>,
}

#[derive(Deserialize)]
pub(crate) struct RawNode {
    name: Option<String>,
    #[serde(default, deserialize_with = "integer::optional_vec")]
    children: Option<Vec<usize>>,
    #[serde(default, deserialize_with = "integer::optional")]
    pub(crate) mesh: Option<usize>,
    #[serde(default, deserialize_with = "integer::optional")]
    skin: Option<usize>,
    #[serde(default, deserialize_with = "integer::optional")]
    camera: Option<usize>,
    weights: Option<Vec<f32>>,
    matrix: Option<[f32; 16]>,
    translation: Option<[f32; 3]>,
    rotation: Option<[f32; 4]>,
    scale: Option<[f32; 3]>,
    pub(crate) extensions: Option<Extensions>,
    extras: Option<Box<RawValue>>,
}

impl RawNode {
    pub(crate) fn children(&self) -> &[usize] {
        self.children.as_deref().unwrap_or_default()
    }

    fn visibility(&self, index: usize) -> Result<Option<RawVisibility<'_>>, ImportError> {
        self.extensions
            .as_ref()
            .and_then(|extensions| extensions.get(NODE_VISIBILITY))
            .map(|raw| {
                serde_json::from_str(raw.get()).map_err(|error| {
                    ImportError::invalid_data(format!("{NODE_VISIBILITY} on node {index}: {error}"))
                })
            })
            .transpose()
    }
}

#[derive(Deserialize)]
struct RawVisibility<'a> {
    visible: Option<bool>,
    #[serde(default, borrow, deserialize_with = "visibility_extras")]
    extras: Option<&'a RawValue>,
}

fn visibility_extras<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(input).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawSkin {
    name: Option<String>,
    #[serde(deserialize_with = "integer::vec")]
    joints: Vec<usize>,
    #[serde(default, deserialize_with = "integer::optional")]
    skeleton: Option<usize>,
    #[serde(default, deserialize_with = "integer::optional")]
    inverse_bind_matrices: Option<usize>,
    extensions: Option<Extensions>,
    extras: Option<Box<RawValue>>,
}

pub(crate) struct SceneProjection {
    pub nodes: Vec<Option<NodeId>>,
    pub meshes: HashMap<usize, MeshId>,
    pub skins: HashMap<usize, SkinId>,
    pub cameras: HashMap<usize, CameraId>,
    pub lights: HashMap<usize, LightId>,
    pub animations: HashMap<usize, usize>,
}

pub(crate) fn read_scene(
    doc: &Document,
    resources: &Resources<'_>,
    selection: GltfSceneSelection,
    scene: &mut Scene,
    ctx: &mut ImportContext<'_>,
) -> Result<SceneProjection, ImportError> {
    let parents = validate_graph(doc, ctx)?;
    let selected = select_scene(doc, selection, ctx)?;
    let mut inferred_roots = Vec::new();
    let roots = if let Some(selected) = selected {
        scene.name.clone_from(&selected.name);
        let mut properties =
            doc.metadata(selected.extras.as_deref(), selected.extensions.as_ref())?;
        if let Some(packet) = doc.xmp.resolve(selected.extensions.as_ref(), ctx)? {
            properties.insert(crate::xmp::NAME.into(), packet);
        }
        if !properties.is_empty() {
            scene
                .metadata
                .insert("gltf.scene".into(), MetadataValue::Map(properties));
        }
        selected.nodes.as_deref().unwrap_or_default()
    } else {
        try_reserve(&mut inferred_roots, doc.nodes.len(), "glTF inferred roots")?;
        inferred_roots.extend(graph_roots(&parents));
        &inferred_roots
    };

    let selected = node_scope(doc, roots, ctx)?;
    let mut nodes = filled(doc.nodes.len(), None, "glTF node IDs")?;
    let mut next = scene.nodes.len();
    for (node, selected) in nodes.iter_mut().zip(selected) {
        if selected {
            *node = Some(NodeId(id(next)?));
            next += 1;
        }
    }
    let additional = next - scene.nodes.len();
    try_reserve(&mut scene.nodes, additional, "glTF nodes")?;
    try_reserve(&mut scene.roots, roots.len(), "glTF roots")?;
    scene
        .roots
        .extend(roots.iter().filter_map(|&root| nodes[root]));

    let mut attachments = Attachments::default();
    let mut meshes = HashMap::new();
    let mut skins = HashMap::new();
    let budget = resources.budget();
    let variant_count = scene.material_variants.len();
    let ignore_baozi_extras = ctx
        .option::<GltfOptions>()
        .is_some_and(|options| options.ignore_baozi_extras);
    let default_roles = if ignore_baozi_extras {
        GeometryRoleFlags::default()
    } else {
        GeometryRoleFlags::SOLID_DEFAULT
    };
    for (index, raw) in doc.nodes.iter().enumerate() {
        ctx.check_cancelled()?;
        let subject = DiagnosticSubject::Node { node: index };
        let visibility = raw.visibility(index)?;
        let Some(node_id) = nodes[index] else {
            if ctx.mode() == ImportMode::Strict && raw.matrix.is_some() {
                transform(raw, index, &mut ctx.for_subject(subject))?;
            }
            continue;
        };
        let mut node = Node::new();
        node.name = raw.name.clone();
        node.parent = parents[index].and_then(|parent| nodes[parent]);
        node.children = raw
            .children()
            .iter()
            .filter_map(|&child| nodes[child])
            .collect();
        node.transform = transform(raw, index, &mut ctx.for_subject(subject))?;
        node.source_index = crate::provenance::index(index)?;
        let (extras, baozi) = baozi_extras::read(raw.extras.as_deref(), ignore_baozi_extras)?;
        node.metadata = doc.metadata_with_extras(extras, raw.extensions.as_ref());
        node.is_site = baozi.site
            && raw.mesh.is_none()
            && node.name.as_deref().is_some_and(|name| !name.is_empty());
        if let Some(visibility) = visibility {
            node.visible = visibility.visible.unwrap_or(true);
            if let Some(raw) = visibility.extras {
                let value = serde_json::from_str(raw.get()).map_err(crate::schema::json_error)?;
                node.metadata
                    .insert("gltf.node_visibility.extras".into(), metadata_value(value));
            }
        }
        if let Some(packet) = doc
            .xmp
            .resolve(raw.extensions.as_ref(), &mut ctx.for_subject(subject))?
        {
            node.metadata.insert(crate::xmp::NAME.into(), packet);
        }
        let gpu_instancing = raw
            .extensions
            .as_ref()
            .and_then(|extensions| extensions.get(instancing::NAME));
        match raw.mesh {
            Some(source) => {
                let skin = raw
                    .skin
                    .map(|source| {
                        read_once(source, &mut skins, &mut scene.skins, SkinId, || {
                            read_skin(doc, resources, source, &nodes, budget, ctx)
                        })
                    })
                    .transpose()?;
                let mesh = read_once(source, &mut meshes, &mut scene.meshes, MeshId, || {
                    read_mesh(doc, resources, source, index, variant_count, ctx)
                })?;
                let morph_weights = if let Some(weights) = &raw.weights {
                    let mut values = budget.array(weights.len(), "glTF instance morph weights")?;
                    values.extend_from_slice(weights);
                    Some(values)
                } else {
                    None
                };
                let instance_transforms = gpu_instancing
                    .map(|payload| {
                        let max_vertices = ctx.limits().max_vertices;
                        instancing::read(
                            doc,
                            resources,
                            payload,
                            max_vertices,
                            &mut ctx.for_subject(subject),
                        )
                    })
                    .transpose()?;
                let instance = MeshInstanceId(id(scene.mesh_instances.len())?);
                try_reserve(&mut scene.mesh_instances, 1, "glTF mesh instances")?;
                let mut mesh_instance = MeshInstance::new(mesh, node_id);
                mesh_instance.skin = skin;
                mesh_instance.morph_weights = morph_weights;
                mesh_instance.instance_transforms = instance_transforms;
                mesh_instance.collision_role = baozi.roles().unwrap_or(default_roles);
                scene.mesh_instances.push(mesh_instance);
                node.mesh_instances.push(instance);
            }
            None if gpu_instancing.is_some() => {
                return Err(ImportError::invalid_data(format!(
                    "{} on node {index} requires a mesh",
                    instancing::NAME
                )));
            }
            None if raw.skin.is_some() || raw.weights.is_some() => {
                return Err(ImportError::invalid_data(format!(
                    "node {index} has skin or weights without a mesh"
                )));
            }
            None => {}
        }
        attachments.read(doc, raw, &mut node, scene)?;
        scene.nodes.push(node);
    }
    Ok(SceneProjection {
        nodes,
        meshes,
        skins,
        cameras: attachments.cameras,
        lights: attachments.lights,
        animations: HashMap::new(),
    })
}

fn select_scene<'a>(
    doc: &'a Document,
    selection: GltfSceneSelection,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<&'a RawScene>, ImportError> {
    if let Some(index) = doc.scene {
        item(&doc.scenes, index, "default scene")?;
    }
    let index = match (selection, doc.scene, doc.scenes.len()) {
        (GltfSceneSelection::Index(index), _, _) | (_, Some(index), _) => index,
        (_, None, 0) => return Ok(None),
        (_, None, 1) => 0,
        _ if ctx.mode() == ImportMode::Strict => {
            return Err(ImportError::invalid_data(
                "multiple glTF scenes have no default",
            ));
        }
        _ => {
            ctx.warn(Diagnostic::warning(
                "gltf-scene-selection",
                "no default glTF scene was declared; using scene 0",
            ));
            0
        }
    };
    item(&doc.scenes, index, "scene").map(Some)
}

fn graph_roots(parents: &[Option<usize>]) -> impl Iterator<Item = usize> + '_ {
    parents
        .iter()
        .enumerate()
        .filter_map(|(node, parent)| parent.is_none().then_some(node))
}

fn validate_graph(
    doc: &Document,
    ctx: &ImportContext<'_>,
) -> Result<Vec<Option<usize>>, ImportError> {
    let mut parents = filled(doc.nodes.len(), None, "glTF node parents")?;
    for (parent, node) in doc.nodes.iter().enumerate() {
        ctx.check_cancelled()?;
        for &child in node.children() {
            let entry = parents.get_mut(child).ok_or_else(|| {
                ImportError::invalid_data(format!("node {parent} references missing child {child}"))
            })?;
            if entry.replace(parent).is_some() {
                return Err(ImportError::invalid_data(format!(
                    "node {child} has multiple incoming child links"
                )));
            }
        }
    }
    let mut pending = Vec::new();
    try_reserve(&mut pending, doc.nodes.len(), "glTF graph traversal")?;
    pending.extend(graph_roots(&parents));
    let mut visited = 0;
    while let Some(node) = pending.pop() {
        ctx.check_cancelled()?;
        visited += 1;
        pending.extend_from_slice(doc.nodes[node].children());
    }
    if visited != doc.nodes.len() {
        return Err(ImportError::invalid_data(
            "glTF node hierarchy contains a cycle",
        ));
    }
    let mut last_scene = filled(doc.nodes.len(), usize::MAX, "glTF scene roots")?;
    for (scene, raw) in doc.scenes.iter().enumerate() {
        ctx.check_cancelled()?;
        for &root in raw.nodes.as_deref().unwrap_or_default() {
            if item(&parents, root, "scene root")?.is_some() || last_scene[root] == scene {
                return Err(ImportError::invalid_data(format!(
                    "scene {scene} has invalid or duplicate root {root}"
                )));
            }
            last_scene[root] = scene;
        }
    }
    Ok(parents)
}

fn node_scope(
    doc: &Document,
    roots: &[usize],
    ctx: &ImportContext<'_>,
) -> Result<Vec<bool>, ImportError> {
    let mut scope = filled(doc.nodes.len(), false, "glTF node selection")?;
    let mut pending = Vec::new();
    try_reserve(&mut pending, doc.nodes.len(), "glTF scene traversal")?;
    pending.extend(roots.iter().map(|&root| (root, 1usize)));
    while let Some((index, depth)) = pending.pop() {
        ctx.check_cancelled()?;
        ImportLimits::check_count("node depth", depth, ctx.limits().max_depth)?;
        scope[index] = true;
        pending.extend(
            doc.nodes[index]
                .children()
                .iter()
                .map(|&child| (child, depth + 1)),
        );
    }
    Ok(scope)
}

fn transform(
    raw: &RawNode,
    index: usize,
    ctx: &mut impl DecodeContext,
) -> Result<AuthoredTransform, ImportError> {
    let strict = ctx.mode() == ImportMode::Strict;
    if let Some(matrix) = raw.matrix {
        let matrix = Mat4::from(matrix);
        if raw.translation.is_some() || raw.rotation.is_some() || raw.scale.is_some() {
            return Err(ImportError::invalid_data(format!(
                "node {index} has both matrix and TRS"
            )));
        }
        if !matrix.is_finite() || !matrix.is_affine() {
            return Err(ImportError::invalid_data(format!(
                "node {index} matrix must be finite and affine"
            )));
        }
        let zero_scale = matrix.columns[..3].contains(&[0.0; 4]);
        let orthogonal = !zero_scale && matrix.is_trs_decomposable();
        let exceeds_tolerance = strict
            && !zero_scale
            && ctx
                .strict_tolerances()
                .matrix_orthogonality
                .map_or(!orthogonal, |tolerance| {
                    matrix_orthogonality_error(matrix) > tolerance
                });
        let problem = if zero_scale {
            Some("has a zero scale column")
        } else if !orthogonal || exceeds_tolerance {
            Some("is not decomposable to TRS (contains shear)")
        } else {
            None
        };
        if let Some(problem) = problem {
            let message = format!("node {index} matrix {problem}");
            if strict && (zero_scale || exceeds_tolerance) {
                return Err(ImportError::invalid_data(message));
            }
            ctx.warn(Diagnostic::warning("gltf-node-matrix-non-trs", message));
        }
        return Ok(AuthoredTransform::Matrix(matrix));
    }
    let mut rotation = raw.rotation.map_or(Quat::IDENTITY, Quat::from);
    let length = quaternion_length(rotation.to_array());
    let unit = is_unit(length);
    if !length.is_finite()
        || (strict
            && (length == 0.0
                || ctx
                    .strict_tolerances()
                    .node_rotation_length
                    .map_or(!unit, |tolerance| (length - 1.0).abs() > tolerance)))
    {
        return Err(ImportError::invalid_data(format!(
            "node {index} rotation must be a finite unit quaternion"
        )));
    }
    if !unit {
        ctx.warn(Diagnostic::warning(
            "gltf-node-rotation",
            format!("node {index} has a non-unit rotation quaternion"),
        ));
        if strict || length == 0.0 {
            rotation = rotation.normalize_or_identity();
        }
    }
    Ok(AuthoredTransform::Trs {
        translation: raw.translation.unwrap_or([0.0; 3]).into(),
        rotation,
        scale: raw.scale.unwrap_or([1.0; 3]).into(),
    })
}

fn matrix_orthogonality_error(matrix: Mat4) -> f64 {
    let [x, y, z, _] = matrix.columns;
    let [x, y, z] = [x, y, z].map(|[x, y, z, _]| {
        let axis = [x, y, z].map(f64::from);
        let inverse = axis
            .iter()
            .map(|lane| lane * lane)
            .sum::<f64>()
            .sqrt()
            .recip();
        axis.map(|lane| lane * inverse)
    });
    let abs_dot =
        |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(a, b)| a * b).sum::<f64>().abs();
    abs_dot(x, y).max(abs_dot(x, z)).max(abs_dot(y, z))
}

fn matrix_translation_trs(matrix: Mat4) -> Option<AuthoredTransform> {
    if !matrix.is_trs_decomposable() {
        return None;
    }
    let [x, y, z, [tx, ty, tz, _]] = matrix.columns;
    let columns = [x, y, z].map(|[x, y, z, _]| Vec3::new(x, y, z));
    let mut scale = columns.map(Vec3::length);
    if scale.iter().any(|part| !part.is_finite()) {
        return None;
    }
    let mut axes = columns.map(Vec3::normalize_or_zero);
    let zeros = axes.map(|axis| axis == Vec3::ZERO);
    let rotation = match zeros.into_iter().filter(|&zero| zero).count() {
        3 => Quat::IDENTITY,
        2 => {
            // For a single nonzero axis, choose a stable perpendicular for the next axis.
            let present = zeros.iter().position(|&zero| !zero)?;
            let direction = axes[present].to_array();
            let least_aligned =
                (0..3).min_by(|&a, &b| direction[a].abs().total_cmp(&direction[b].abs()))?;
            let mut reference = [0.0; 3];
            reference[least_aligned] = 1.0;
            let next = (present + 1) % 3;
            axes[next] = axes[present].cross(reference.into()).normalize_or_zero();
            axes[(present + 2) % 3] = axes[present].cross(axes[next]);
            rotation_from_axes(axes)?
        }
        _ => {
            // Fill the missing axis, or assign a reflection to the third scale component.
            let normal = zeros.iter().position(|&zero| zero).unwrap_or(2);
            let a = (normal + 1) % 3;
            let b = (normal + 2) % 3;
            let axis = axes[a].cross(axes[b]).normalize_or_zero();
            scale[normal] = scale[normal].copysign(axes[normal].dot(axis));
            axes[normal] = axis;
            axes[b] = axis.cross(axes[a]);
            rotation_from_axes(axes)?
        }
    };
    let trs = AuthoredTransform::Trs {
        translation: [tx, ty, tz].into(),
        rotation,
        scale: scale.into(),
    };
    // Check the linear block at each column's own scale to preserve small axes as well.
    let recomposed = trs.to_matrix();
    matrix.columns[..3]
        .iter()
        .zip(&recomposed.columns)
        .zip(scale)
        .all(|((original, rebuilt), scale)| {
            let tolerance = f64::from(scale.abs()) * (8.0 * f64::from(f32::EPSILON));
            original
                .iter()
                .zip(rebuilt)
                .all(|(&a, &b)| (f64::from(a) - f64::from(b)).abs() <= tolerance)
        })
        .then_some(trs)
}

fn rotation_from_axes(axes: [Vec3; 3]) -> Option<Quat> {
    let [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]] = axes.map(|axis| axis.to_array());
    let trace = xx + yy + zz;
    // Use the largest diagonal for the near-half-turn cases to avoid cancellation.
    let parts = if trace >= 0.0 {
        [yz - zy, zx - xz, xy - yx, 1.0 + trace]
    } else if xx >= yy && xx >= zz {
        [1.0 + xx - yy - zz, xy + yx, xz + zx, yz - zy]
    } else if yy >= zz {
        [xy + yx, 1.0 - xx + yy - zz, yz + zy, zx - xz]
    } else {
        [xz + zx, yz + zy, 1.0 - xx - yy + zz, xy - yx]
    };
    Quat::from_array(parts).normalize()
}

fn quaternion_length(quaternion: [f32; 4]) -> f64 {
    quaternion
        .into_iter()
        .map(|value| f64::from(value).powi(2))
        .sum::<f64>()
        .sqrt()
}

fn is_unit(length: f64) -> bool {
    (length - 1.0).abs() <= 8.0 * f64::from(f32::EPSILON)
}

fn read_skin(
    doc: &Document,
    resources: &Resources<'_>,
    index: usize,
    nodes: &[Option<NodeId>],
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Skin, ImportError> {
    let raw = item(&doc.skins, index, "skin")?;
    let resolve = |source| {
        item(nodes, source, "skin node")?.ok_or_else(|| {
            ImportError::invalid_data(format!(
                "skin {index} references node {source} outside the selected scene"
            ))
        })
    };
    let count = raw.joints.len();
    if count == 0 {
        return Err(ImportError::invalid_data(format!(
            "skin {index} has no joints"
        )));
    }
    ImportLimits::check_count("skin joints", count, nodes.len())?;
    let skeleton = raw.skeleton.map(resolve).transpose()?;
    budget.charge_arrays(&[(count, size_of::<NodeId>()), (count, size_of::<Mat4>())])?;
    let mut joints = decoded_array(count, "glTF skin joints")?;
    for &joint in &raw.joints {
        joints.push(resolve(joint)?);
    }
    let bindings = if let Some(source) = raw.inverse_bind_matrices {
        let accessor = item(&doc.accessors, source, "accessor")?;
        if accessor.encoding() != (Shape::Mat4, Component::F32, false) {
            return Err(ImportError::invalid_data(format!(
                "accessor {source} has the wrong float encoding"
            )));
        }
        if accessor.count() < count {
            return Err(ImportError::invalid_data(format!(
                "skin {index} has fewer inverse bind matrices than joints"
            )));
        }
        Some(AccessorData::open(
            &resources.buffers,
            source,
            accessor.count(),
            false,
            ctx,
        )?)
    } else {
        None
    };
    let mut inverse_bind_matrices = decoded_array(count, "glTF inverse bind matrices")?;
    if let Some(data) = bindings {
        data.for_prefix(count, ctx, |_, row| {
            inverse_bind_matrices.push(Mat4::from(std::array::from_fn(|lane| row[lane] as f32)));
            Ok(())
        })?;
    } else {
        inverse_bind_matrices.resize(count, Mat4::IDENTITY);
    }
    let mut skin = Skin::new(joints, inverse_bind_matrices);
    skin.name = raw.name.clone();
    skin.skeleton = skeleton;
    skin.source_index = crate::provenance::index(index)?;
    skin.metadata = doc.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
    Ok(skin)
}

fn filled<T: Clone>(count: usize, value: T, resource: &'static str) -> Result<Vec<T>, ImportError> {
    let mut values = Vec::new();
    try_reserve(&mut values, count, resource)?;
    values.resize(count, value);
    Ok(values)
}

fn read_once<T, I: Copy>(
    source: usize,
    remap: &mut HashMap<usize, I>,
    arena: &mut Vec<T>,
    typed: impl FnOnce(u32) -> I,
    read: impl FnOnce() -> Result<T, ImportError>,
) -> Result<I, ImportError> {
    if let Some(&id) = remap.get(&source) {
        return Ok(id);
    }
    let id = typed(id(arena.len())?);
    try_reserve(arena, 1, "glTF attachments")?;
    remap
        .try_reserve(1)
        .map_err(|_| ImportErrorKind::Allocation {
            resource: "glTF attachment IDs",
            additional: 1,
        })?;
    arena.push(read()?);
    remap.insert(source, id);
    Ok(id)
}
