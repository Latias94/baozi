use std::{collections::HashMap, hash::Hash, mem::size_of};

use baozi_core::{AuthoredTransform, LogicalMesh, MeshInstanceId, NodeId, Scene, Skin, SkinId};
use baozi_import::util::alloc::{try_reserve_exact, try_reserve_map};
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError, ImportLimits};
use glam::{DAffine3, DMat4, DVec4};

use crate::{
    copy_text, invalid,
    layer::{Array, ListOp, Prim, Row, Specifier, Value, field, push},
    mesh::Geometry,
    stage::{Index, Timeline, add_node, prim_label},
    xform::{checkpoint, matrix, to_scene_matrix},
};

mod animation;
mod blendshapes;
mod influences;

pub(crate) use blendshapes::BlendShapes;

#[derive(Default)]
pub(crate) struct Skeletons<'a> {
    rigs: HashMap<usize, Rig>,
    weights: HashMap<usize, Option<animation::Weights<'a>>>,
}

#[derive(Default)]
pub(crate) struct Binding<'a, 'layer> {
    pub(crate) skin: Option<SkinId>,
    weights: Option<&'a animation::Weights<'layer>>,
}

impl Binding<'_, '_> {
    pub(crate) fn animate_morphs<'name>(
        self,
        mesh: &mut LogicalMesh,
        tokens: impl ExactSizeIterator<Item = &'name str>,
        instance: MeshInstanceId,
        timeline: &mut Timeline,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if let Some(weights) = self.weights {
            weights.apply(mesh, tokens, instance, timeline, budget, ctx)?;
        }
        Ok(())
    }
}

impl<'a> Skeletons<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn project_unbound(
        &mut self,
        index: &Index<'_, '_>,
        row: usize,
        root: NodeId,
        scene: &mut Scene,
        timeline: &mut Timeline,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if !self.rigs.contains_key(&row)
            && optional_array(index.nth(row), "joints")?.is_some_and(|joints| !joints.is_empty())
        {
            self.rig(index, row, root, scene, timeline, budget, ctx)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn bind(
        &mut self,
        index: &Index<'a, '_>,
        mesh_row: usize,
        projected_node: impl Fn(usize) -> Option<NodeId>,
        geometry: &mut Geometry<'_>,
        scene: &mut Scene,
        timeline: &mut Timeline,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Binding<'_, 'a>, ImportError> {
        let morphs = !geometry.mesh.morph_targets.is_empty();
        let influences = influences::Binding::read(index, mesh_row, geometry.point_count, ctx)?;
        if influences.is_none() && !morphs {
            return Ok(Binding::default());
        }
        let skeleton = relationship(index, mesh_row, "skel:skeleton", "Skeleton", ctx)?;
        let skin = match (influences, skeleton) {
            (Some(influences), Some(skeleton_row)) => self.bind_skin(
                index,
                mesh_row,
                skeleton_row,
                projected_node,
                influences,
                geometry,
                scene,
                timeline,
                budget,
                ctx,
            )?,
            (Some(_), None) => {
                if index.inherited(mesh_row, "skel:skeleton").is_none() {
                    ctx.recover(
                        "usd.skel_binding",
                        format!(
                            "joint influences at {} have no skeleton binding",
                            index.path(mesh_row)
                        ),
                        None,
                    )?;
                }
                None
            }
            (None, _) => None,
        };
        let weights = if morphs {
            self.morph_weights(index, mesh_row, skeleton, budget, ctx)?
        } else {
            None
        };
        Ok(Binding { skin, weights })
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_skin(
        &mut self,
        index: &Index<'_, '_>,
        mesh_row: usize,
        skeleton_row: usize,
        projected_node: impl Fn(usize) -> Option<NodeId>,
        influences: influences::Binding<'_, '_>,
        geometry: &mut Geometry<'_>,
        scene: &mut Scene,
        timeline: &mut Timeline,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<SkinId>, ImportError> {
        let path = index.path(mesh_row);
        let Some(root) = projected_node(skeleton_row) else {
            ctx.recover(
                "usd.skel_binding",
                format!(
                    "skeleton {} for {path} is outside the projected scope",
                    index.path(skeleton_row)
                ),
                None,
            )?;
            return Ok(None);
        };

        let geom_bind = index
            .inherited(mesh_row, "primvars:skel:geomBindTransform")
            .filter(|(_, value)| !matches!(value, Value::None))
            .map(|(_, value)| affine(value))
            .transpose()?
            .unwrap_or(DAffine3::IDENTITY);
        let skeleton = index.nth(skeleton_row);
        let names = required_array(skeleton, "joints")?;
        required_array(skeleton, "bindTransforms")?;
        let rig = self.rig(index, skeleton_row, root, scene, timeline, budget, ctx)?;
        let order = JointOrder {
            names,
            sorted: &rig.by_name,
        };
        let mesh_joints = index
            .inherited(mesh_row, "skel:joints")
            .map(|(_, value)| value);
        let remap = influences::JointRemap::read(mesh_joints, order, ctx)?;
        influences.apply(geometry, &remap, path, budget, ctx)?;
        rig.skin(geom_bind, prim_label(skeleton), scene, budget, ctx)
            .map(Some)
    }

    #[allow(clippy::too_many_arguments)]
    fn rig(
        &mut self,
        index: &Index<'_, '_>,
        row: usize,
        root: NodeId,
        scene: &mut Scene,
        timeline: &mut Timeline,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<&mut Rig, ImportError> {
        if !self.rigs.contains_key(&row) {
            reserve_cache_entry(&mut self.rigs, budget, "OpenUSD skeleton cache")?;
            let rig = Rig::read(index, row, root, scene, timeline, budget, ctx)?;
            self.rigs.insert(row, rig);
        }
        Ok(self.rigs.get_mut(&row).expect("joint rig was projected"))
    }

    fn morph_weights(
        &mut self,
        index: &Index<'a, '_>,
        mesh_row: usize,
        skeleton: Option<usize>,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<&animation::Weights<'a>>, ImportError> {
        let host = skeleton
            .filter(|&row| {
                !inactive(index, row) && index.inherited(row, "skel:animationSource").is_some()
            })
            .unwrap_or(mesh_row);
        let source = match self.rigs.get(&host) {
            Some(rig) => rig.animation_source,
            None => animation::source(index, host, ctx)?,
        };
        let Some(source) = source else {
            return Ok(None);
        };
        if !self.weights.contains_key(&source) {
            reserve_cache_entry(&mut self.weights, budget, "OpenUSD morph animation cache")?;
            let weights = animation::Weights::read(index, source, budget, ctx)?;
            self.weights.insert(source, weights);
        }
        Ok(self.weights.get(&source).and_then(Option::as_ref))
    }
}

struct Rig {
    root: NodeId,
    nodes: Vec<NodeId>,
    inverse_binds: Vec<DAffine3>,
    by_name: Vec<usize>,
    skins: HashMap<[u64; 12], SkinId>,
    animation_source: Option<usize>,
    _joint_bytes: ByteReservation,
}

impl Rig {
    fn read(
        index: &Index<'_, '_>,
        row: usize,
        root: NodeId,
        scene: &mut Scene,
        timeline: &mut Timeline,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let prim = index.nth(row);
        let joints = required_array(prim, "joints")?;
        if joints.is_empty() {
            return Err(invalid(format_args!(
                "skeleton {} has no joints",
                index.path(row)
            )));
        }
        let node_count = scene
            .nodes
            .len()
            .checked_add(joints.len())
            .ok_or_else(|| invalid("joint node count overflows"))?;
        ImportLimits::check_count(
            "nodes",
            node_count,
            ctx.limits().max_nodes.min(u32::MAX as usize),
        )?;
        let bind = optional_array(prim, "bindTransforms")?;
        if let Some(bind) = bind {
            check_joint_count(bind, joints.len(), "bindTransforms")?;
        }
        let rest = optional_array(prim, "restTransforms")?;
        if let Some(rest) = rest {
            check_joint_count(rest, joints.len(), "restTransforms")?;
        }
        let labels = optional_array(prim, "jointNames")?;
        if let Some(labels) = labels {
            check_joint_count(labels, joints.len(), "jointNames")?;
        }

        let width = size_of::<NodeId>()
            + size_of::<usize>()
            + usize::from(bind.is_some()) * size_of::<DAffine3>();
        let joint_bytes = ctx.reserve_bytes(
            "OpenUSD skeleton joint storage",
            checked_bytes(joints.len(), width)?,
        )?;
        let mut by_name = reserved(joints.len(), "OpenUSD joint name lookup")?;
        let mut inverse_binds = reserved(
            bind.map_or(0, Array::len),
            "OpenUSD inverse bind transforms",
        )?;
        for (i, joint) in joints.iter().enumerate() {
            checkpoint(i, ctx)?;
            validate_joint_path(token(joint)?, ctx)?;
            if let Some(bind) = bind {
                let transform = affine(bind.at(i))?;
                let determinant = transform.matrix3.determinant();
                if determinant == 0.0 || !determinant.is_finite() {
                    return Err(invalid(format_args!(
                        "joint {i} bind transform is singular"
                    )));
                }
                let inverse = transform.inverse();
                if !inverse.is_finite() {
                    return Err(invalid("inverse bind transform exceeds the finite range"));
                }
                inverse_binds.push(inverse);
            }
            by_name.push(i);
        }
        by_name.sort_unstable_by_key(|&i| joint_name(joints.at(i)));
        ctx.check_cancelled()?;
        if by_name
            .windows(2)
            .any(|pair| joint_name(joints.at(pair[0])) == joint_name(joints.at(pair[1])))
        {
            return Err(invalid(format_args!(
                "duplicate joint path on {}",
                index.path(row)
            )));
        }
        let order = JointOrder {
            names: joints,
            sorted: &by_name,
        };
        let animation_source = animation::source(index, row, ctx)?;
        let animation = animation_source
            .map(|source| animation::Animation::read(index, source, order, ctx))
            .transpose()?
            .flatten();
        let mut nodes = reserved(joints.len(), "OpenUSD projected joints")?;
        for (i, joint) in joints.iter().enumerate() {
            checkpoint(i, ctx)?;
            let path = joint_name(joint);
            let parent = path
                .rmatch_indices('/')
                .find_map(|(slash, _)| order.find(&path[..slash]));
            let parent = match parent {
                Some(parent) => *nodes
                    .get(parent)
                    .ok_or_else(|| invalid(format_args!("joint {path} precedes its parent")))?,
                None => root,
            };
            let label = labels
                .map(|labels| match labels.at(i) {
                    Row::Generic(Value::Text(value)) => Ok(value.as_ref()),
                    _ => Err(invalid("jointNames entries must be text")),
                })
                .transpose()?
                .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
            let rest = rest.map(|rest| affine(rest.at(i))).transpose()?;
            let rest_transform = rest
                .map(|rest| to_scene_matrix(DMat4::from(rest)).map(AuthoredTransform::Matrix))
                .transpose()?;
            let pose = animation
                .as_ref()
                .map(|animation| animation.pose(i, rest, path, ctx))
                .transpose()?
                .flatten();
            let transform = pose
                .as_ref()
                .map(|pose| pose.transform)
                .or(rest_transform)
                .ok_or_else(|| {
                    invalid(format_args!(
                        "joint {path} has no rest transform or default animation pose"
                    ))
                })?;
            let node = add_node(scene, Some(parent), Some(label), transform, budget, ctx)?;
            nodes.push(node);
            if let Some(pose) = pose {
                pose.add_channels(node, timeline, budget, ctx)?;
            }
        }
        Ok(Self {
            root,
            nodes,
            inverse_binds,
            by_name,
            skins: HashMap::new(),
            animation_source,
            _joint_bytes: joint_bytes,
        })
    }

    fn skin(
        &mut self,
        geom_bind: DAffine3,
        name: &str,
        scene: &mut Scene,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<SkinId, ImportError> {
        let key = geom_bind
            .to_cols_array()
            .map(|value| if value == 0.0 { 0 } else { value.to_bits() });
        if let Some(&id) = self.skins.get(&key) {
            return Ok(id);
        }
        let id = SkinId::try_from(scene.skins.len())
            .map_err(|_| invalid("scene skin IDs exceed u32"))?;
        let mut joints = budget.array(self.nodes.len(), "OpenUSD skin joints")?;
        let mut inverse_binds =
            budget.array(self.nodes.len(), "OpenUSD skin inverse bind matrices")?;
        for (i, (&node, &inverse)) in self.nodes.iter().zip(&self.inverse_binds).enumerate() {
            checkpoint(i, ctx)?;
            joints.push(node);
            // USD binds both matrices in world space. The joint's projected world transform
            // supplies skeleton placement at evaluation time.
            inverse_binds.push(to_scene_matrix(DMat4::from(inverse * geom_bind))?);
        }
        let mut skin = Skin::new(joints, inverse_binds);
        skin.name = Some(copy_text(name, ctx)?);
        skin.skeleton = Some(self.root);
        reserve_cache_entry(&mut self.skins, budget, "OpenUSD skin cache")?;
        push(&mut scene.skins, skin, budget)?;
        self.skins.insert(key, id);
        Ok(id)
    }
}

#[derive(Clone, Copy)]
struct JointOrder<'a, 'data> {
    names: Array<'a, 'data>,
    sorted: &'a [usize],
}

impl JointOrder<'_, '_> {
    fn len(self) -> usize {
        self.names.len()
    }

    fn find(self, path: &str) -> Option<usize> {
        self.sorted
            .binary_search_by(|&row| joint_name(self.names.at(row)).cmp(path))
            .ok()
            .map(|row| self.sorted[row])
    }
}

fn relationship(
    index: &Index<'_, '_>,
    row: usize,
    name: &str,
    target_type: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<usize>, ImportError> {
    let Some((owner, value)) = index.inherited(row, name) else {
        return Ok(None);
    };
    let property = index
        .nth(owner)
        .property(name)
        .expect("inherited property exists");
    if property.type_name != "rel" {
        return Err(invalid(format_args!(
            "{name} on {} must be a relationship",
            index.path(owner)
        )));
    }
    if property.fields.iter().any(|field| {
        field.name == "targetPaths"
            && matches!(field.operation, Some(ListOp::Delete | ListOp::Reorder))
    }) {
        ctx.recover(
            "usd.skel_binding",
            format!(
                "unsupported list editing of {name} on {}",
                index.path(owner)
            ),
            None,
        )?;
        return Ok(None);
    }
    let target = match value {
        Value::None => return Ok(None),
        Value::Array(values) if values.is_empty() => return Ok(None),
        Value::Array(values) => match values.as_slice() {
            [Value::Path(target)] => target.as_ref(),
            _ => {
                ctx.recover(
                    "usd.skel_binding",
                    format!("expected one {name} target on {}", index.path(owner)),
                    None,
                )?;
                return Ok(None);
            }
        },
        Value::Path(target) => target.as_ref(),
        _ => {
            return Err(invalid(format_args!(
                "invalid {name} target on {}",
                index.path(owner)
            )));
        }
    };
    if let Some(target) = target_ordinal(index, owner, target, ctx)?
        && index.nth(target).type_name == target_type
        && index.nth(target).specifier == Specifier::Def
    {
        return Ok(Some(target));
    }
    ctx.recover(
        "usd.skel_binding",
        format!(
            "cannot resolve {name} <{target}> on {} to a {target_type}",
            index.path(owner)
        ),
        None,
    )?;
    Ok(None)
}

fn target_ordinal(
    index: &Index<'_, '_>,
    owner: usize,
    mut target: &str,
    ctx: &ImportContext<'_>,
) -> Result<Option<usize>, ImportError> {
    if target.starts_with('/') {
        return Ok(index.ordinal(target));
    }
    if target.is_empty() {
        return Ok(None);
    }
    let mut anchor = Some(owner);
    target = target.strip_prefix("./").unwrap_or(target);
    while let Some(rest) = target
        .strip_prefix("../")
        .or((target == "..").then_some(""))
    {
        ctx.check_cancelled()?;
        let Some(parent) = anchor else {
            return Ok(None);
        };
        anchor = index.parent(parent);
        target = rest;
    }
    if matches!(target, "" | ".") {
        return Ok(anchor);
    }
    let prefix = anchor.map_or("", |row| index.path(row));
    if target.contains(['.', '[', ']', '{', '}']) {
        return Ok(None);
    }
    let length = prefix
        .len()
        .checked_add(target.len())
        .and_then(|size| size.checked_add(1))
        .ok_or_else(|| invalid("skeletal target path length overflows"))?;
    let _charge = ctx.reserve_bytes("OpenUSD skeletal target path bytes", length as u64)?;
    let mut path = String::new();
    path.try_reserve_exact(length)
        .map_err(|_| ImportError::allocation("OpenUSD skeletal target path", length))?;
    path.push_str(prefix);
    path.push('/');
    path.push_str(target);
    Ok(index.ordinal(&path))
}

fn validate_joint_path(path: &str, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    let mut depth = 0;
    for component in path.strip_prefix('/').unwrap_or(path).split('/') {
        checkpoint(depth, ctx)?;
        depth += 1;
        ImportLimits::check_count("OpenUSD joint path depth", depth, ctx.limits().max_depth)?;
        if component.is_empty() || component.contains(['.', '[', ']', '{', '}']) {
            return Err(invalid(format_args!("invalid joint path {path:?}")));
        }
    }
    Ok(())
}

fn joint_name<'a>(value: Row<'a, '_>) -> &'a str {
    // The skeleton's token list was checked before building its lookup.
    value.text().expect("validated joint name")
}

fn token<'a>(value: Row<'a, '_>) -> Result<&'a str, ImportError> {
    match value {
        Row::Generic(Value::Text(text)) if !text.is_empty() => Ok(text),
        _ => Err(invalid("expected a nonempty skeletal token")),
    }
}

fn check_joint_count(rows: Array<'_, '_>, count: usize, name: &str) -> Result<(), ImportError> {
    if rows.len() == count {
        Ok(())
    } else {
        Err(invalid(format_args!("{name} count does not match joints")))
    }
}

fn required_array<'a, 'data>(
    prim: &'a Prim<'data>,
    name: &str,
) -> Result<Array<'a, 'data>, ImportError> {
    optional_array(prim, name)?
        .ok_or_else(|| invalid(format_args!("{} is missing {name}", prim.name)))
}

fn optional_array<'a, 'data>(
    prim: &'a Prim<'data>,
    name: &str,
) -> Result<Option<Array<'a, 'data>>, ImportError> {
    match prim.value(name) {
        None | Some(Value::None) => Ok(None),
        Some(value) => value
            .array()
            .map(Some)
            .ok_or_else(|| invalid(format_args!("{name} must be an array"))),
    }
}

fn has_value(value: &Value<'_>) -> bool {
    match value {
        Value::None => false,
        Value::Dictionary(values) => !values.is_empty(),
        _ => !value.is_empty_sequence(),
    }
}

fn inactive(index: &Index<'_, '_>, row: usize) -> bool {
    std::iter::successors(Some(row), |&row| index.parent(row)).any(|row| {
        let prim = index.nth(row);
        prim.specifier == Specifier::Class
            || matches!(field(&prim.fields, "active"), Some(Value::Bool(false)))
    })
}

fn affine<'a, 'data: 'a>(value: impl Into<Row<'a, 'data>>) -> Result<DAffine3, ImportError> {
    let matrix = matrix(value)?;
    if matrix.row(3) != DVec4::W {
        return Err(invalid("skeletal transform must be affine"));
    }
    Ok(DAffine3::from_mat4(matrix))
}

fn checked_bytes(count: usize, width: usize) -> Result<u64, ImportError> {
    (count as u64)
        .checked_mul(width as u64)
        .ok_or_else(|| invalid("skeletal storage size overflows"))
}

fn reserved<T>(count: usize, resource: &'static str) -> Result<Vec<T>, ImportError> {
    let mut values = Vec::new();
    try_reserve_exact(&mut values, count, resource)?;
    Ok(values)
}

fn scratch<T>(
    count: usize,
    resource: &'static str,
    ctx: &ImportContext<'_>,
) -> Result<(Vec<T>, ByteReservation), ImportError> {
    let charge = ctx.reserve_bytes(resource, checked_bytes(count, size_of::<T>())?)?;
    Ok((reserved(count, resource)?, charge))
}

fn reserve_cache_entry<K: Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    budget: &DecodeBudget,
    resource: &'static str,
) -> Result<(), ImportError> {
    if map.len() == map.capacity() {
        budget.charge_arrays(&[(2 * map.capacity().max(4), size_of::<(K, V)>() + 1)])?;
        try_reserve_map(map, 1, resource)?;
    }
    Ok(())
}
