//! Evaluates VRM node constraints bound to scene nodes.

use baozi_core::{
    AuthoredTransform, CancellationToken, Mat4, NodeId, Scene, SceneSpace, Vec3,
    vrm::{VrmAimAxis, VrmConstraintKind, VrmRollAxis},
};

use crate::{EvalError, checkpoint};

pub(crate) mod rotation;

#[derive(Debug, Clone, Copy)]
enum Kind {
    Roll(Vec3),
    Aim(Vec3),
    Rotation,
}

impl TryFrom<VrmConstraintKind> for Kind {
    type Error = EvalError;

    fn try_from(kind: VrmConstraintKind) -> Result<Self, Self::Error> {
        const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
        const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
        const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);
        Ok(match kind {
            VrmConstraintKind::Roll(VrmRollAxis::X) => Self::Roll(X),
            VrmConstraintKind::Roll(VrmRollAxis::Y) => Self::Roll(Y),
            VrmConstraintKind::Roll(VrmRollAxis::Z) => Self::Roll(Z),
            VrmConstraintKind::Aim(VrmAimAxis::PositiveX) => Self::Aim(X),
            VrmConstraintKind::Aim(VrmAimAxis::NegativeX) => Self::Aim(-X),
            VrmConstraintKind::Aim(VrmAimAxis::PositiveY) => Self::Aim(Y),
            VrmConstraintKind::Aim(VrmAimAxis::NegativeY) => Self::Aim(-Y),
            VrmConstraintKind::Aim(VrmAimAxis::PositiveZ) => Self::Aim(Z),
            VrmConstraintKind::Aim(VrmAimAxis::NegativeZ) => Self::Aim(-Z),
            VrmConstraintKind::Rotation => Self::Rotation,
            _ => return Err(EvalError::Unsupported("VRM node constraint kind")),
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct Constraint {
    target: NodeId,
    source: NodeId,
    kind: Kind,
    weight: f32,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Rotate(usize),
    World(NodeId),
}

#[derive(Debug)]
pub(crate) struct VrmConstraints {
    parents: Vec<Option<NodeId>>,
    constraints: Vec<Constraint>,
    order: Vec<Step>,
}

impl VrmConstraints {
    pub(crate) fn from_scene(scene: &Scene) -> Result<Option<Self>, EvalError> {
        let Some(vrm) = scene
            .vrm
            .as_deref()
            .filter(|vrm| !vrm.node_constraints.is_empty())
        else {
            return Ok(None);
        };
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(scene.nodes.len())?;
        nodes.resize(scene.nodes.len(), NodeSteps::default());
        let mut constraints = Vec::new();
        constraints.try_reserve_exact(vrm.node_constraints.len())?;
        for binding in &vrm.node_constraints {
            let target = binding.node;
            let source = binding.constraint.source;
            let weight = binding.constraint.weight;
            let target_steps = nodes.get_mut(target.index()).ok_or(EvalError::InvalidData(
                "VRM constraint target is out of range",
            ))?;
            if scene.node(source).is_none() {
                return Err(EvalError::InvalidData(
                    "VRM constraint source is out of range",
                ));
            }
            if target == source {
                return Err(EvalError::InvalidData(
                    "VRM constraint dependency cycle: a node constrains itself",
                ));
            }
            if target_steps.constraint.is_some() {
                return Err(EvalError::InvalidData("VRM node has multiple constraints"));
            }
            if !weight.is_finite() {
                return Err(EvalError::NonFinite("VRM constraint weight"));
            }
            if !(0.0..=1.0).contains(&weight) {
                return Err(EvalError::InvalidData(
                    "VRM constraint weight is outside [0, 1]",
                ));
            }
            let kind = Kind::try_from(binding.constraint.kind)?;
            target_steps.constraint = Some(constraints.len());
            constraints.push(Constraint {
                target,
                source,
                kind,
                weight,
            });
        }
        check_space(scene.space)?;
        let mut parents = Vec::new();
        parents.try_reserve_exact(scene.nodes.len())?;
        for node in &scene.nodes {
            if node
                .parent
                .is_some_and(|parent| scene.node(parent).is_none())
            {
                return Err(EvalError::InvalidData(
                    "VRM hierarchy parent is out of range",
                ));
            }
            parents.push(node.parent);
        }
        let order = schedule(&parents, &constraints, &mut nodes)?;
        Ok(Some(Self {
            parents,
            constraints,
            order,
        }))
    }

    pub(crate) fn apply(
        &self,
        scene: &Scene,
        locals: &mut [AuthoredTransform],
        worlds: &mut Vec<Mat4>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        check_space(scene.space)?;
        let node_count = self.parents.len();
        if scene.nodes.len() != node_count || locals.len() != node_count {
            return Err(EvalError::InvalidData(
                "VRM constraint plan does not match the scene",
            ));
        }
        // Aiming reads only the scheduled world matrices. Each is overwritten before use.
        if self.order.len() > self.constraints.len() {
            worlds.try_reserve(node_count.saturating_sub(worlds.len()))?;
            worlds.resize(node_count, Mat4::IDENTITY);
        }

        for (index, &step) in self.order.iter().enumerate() {
            checkpoint(cancellation, index)?;
            match step {
                Step::Rotate(index) => {
                    let Constraint {
                        target,
                        source,
                        kind,
                        weight,
                    } = self.constraints[index];
                    let local = locals[target.index()];
                    let rest = rotation::local_rotation(scene[target].transform)?;
                    let rotation = if weight == 0.0 {
                        rest
                    } else {
                        let source_rotations = || {
                            Ok::<_, EvalError>((
                                rotation::local_rotation(scene[source].transform)?,
                                rotation::local_rotation(locals[source.index()])?,
                            ))
                        };
                        let end = match kind {
                            Kind::Roll(axis) => {
                                let (source_rest, source_live) = source_rotations()?;
                                rotation::roll(rest, source_rest, source_live, axis)
                            }
                            Kind::Aim(axis) => rotation::aim(
                                rest,
                                axis,
                                local,
                                self.parent_world(scene, target, worlds)?,
                                worlds[source.index()],
                            )?,
                            Kind::Rotation => {
                                let (source_rest, source_live) = source_rotations()?;
                                rest * (source_rest.conjugate() * source_live)
                            }
                        };
                        rest.slerp(end, weight)
                    };
                    locals[target.index()] = rotation::replace(local, rest, rotation)?;
                }
                Step::World(node) => {
                    let parent = self.parent_world(scene, node, worlds)?;
                    let local = locals[node.index()];
                    if !local.is_valid() {
                        return Err(EvalError::InvalidData(
                            "invalid VRM constraint local transform",
                        ));
                    }
                    let world = parent * local.to_matrix();
                    if !world.is_finite() {
                        return Err(EvalError::NonFinite("VRM constraint world transform"));
                    }
                    worlds[node.index()] = world;
                }
            }
        }
        Ok(())
    }

    fn parent_world(
        &self,
        scene: &Scene,
        node: NodeId,
        worlds: &[Mat4],
    ) -> Result<Mat4, EvalError> {
        let parent = self.parents[node.index()];
        if parent != scene[node].parent {
            return Err(EvalError::InvalidData(
                "VRM constraint hierarchy has changed",
            ));
        }
        Ok(parent.map_or(Mat4::IDENTITY, |id| worlds[id.index()]))
    }
}

pub(crate) fn check_space(space: SceneSpace) -> Result<(), EvalError> {
    let gltf = SceneSpace::GLTF;
    if (space.handedness.is_some() && space.handedness != gltf.handedness)
        || (space.up_axis.is_some() && space.up_axis != gltf.up_axis)
        || (space.front_axis.is_some() && space.front_axis != gltf.front_axis)
    {
        return Err(EvalError::Unsupported(
            "VRM constraints require the authored glTF axis basis",
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Walk {
    Enter(Step),
    Finish(Step),
}

#[derive(Clone, Copy, Default)]
enum Visit {
    #[default]
    New,
    Active,
    Done,
}

#[derive(Clone, Default)]
struct NodeSteps {
    constraint: Option<usize>,
    rotation_visit: Visit,
    world_visit: Visit,
}

fn schedule(
    parents: &[Option<NodeId>],
    constraints: &[Constraint],
    nodes: &mut [NodeSteps],
) -> Result<Vec<Step>, EvalError> {
    let mut pending = Vec::new();
    let mut order = Vec::new();
    order.try_reserve(constraints.len())?;
    for index in 0..constraints.len() {
        pending.try_reserve(1)?;
        pending.push(Walk::Enter(Step::Rotate(index)));
        while let Some(walk) = pending.pop() {
            let step = match walk {
                Walk::Enter(step) | Walk::Finish(step) => step,
            };
            let visit = match step {
                Step::Rotate(index) => &mut nodes[constraints[index].target.index()].rotation_visit,
                Step::World(node) => &mut nodes[node.index()].world_visit,
            };
            if let Walk::Finish(_) = walk {
                *visit = Visit::Done;
                order.try_reserve(1)?;
                order.push(step);
                continue;
            }
            match visit {
                Visit::Done => continue,
                Visit::Active => {
                    return Err(EvalError::InvalidData("VRM constraint dependency cycle"));
                }
                Visit::New => *visit = Visit::Active,
            }

            // Local copies need only the source's final rotation. World transforms also
            // require the final local rotation of every node on the parent chain.
            let dependencies = match step {
                Step::Rotate(index) => {
                    let Constraint {
                        target,
                        source,
                        kind,
                        ..
                    } = constraints[index];
                    match kind {
                        Kind::Aim(_) => [
                            Some(Step::World(source)),
                            parents[target.index()].map(Step::World),
                        ],
                        _ => [nodes[source.index()].constraint.map(Step::Rotate), None],
                    }
                }
                Step::World(node) => [
                    nodes[node.index()].constraint.map(Step::Rotate),
                    parents[node.index()].map(Step::World),
                ],
            };
            pending.try_reserve(3)?;
            pending.push(Walk::Finish(step));
            pending.extend(dependencies.into_iter().flatten().map(Walk::Enter));
        }
    }
    Ok(order)
}
