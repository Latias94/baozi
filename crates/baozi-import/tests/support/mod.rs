#![allow(
    dead_code,
    reason = "each integration-test crate uses only the canonical Scene fixture variants it needs"
)]

use baozi_import::authoring::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AuthoredTransform,
    DeformationAuthoringBatch, GeometryAuthoringBatch, NodeAuthoringBatch, NodeAuthoringNode,
    NodeLocalId, NodeParent, Presence, ProfileAuthoringBatch, SceneAuthoringBatch, SceneSpace,
    SpatialAuthoringBatch,
};
use baozi_import::{
    DependencyOutcome, DependencyRoleId, DependencySnapshot, ParseContext, ParseResult,
};

pub(crate) fn root_dependency<'session>(
    scope: &mut ParseContext<'session, '_>,
    role: &DependencyRoleId,
    hostile_reference: &str,
) -> ParseResult<DependencyOutcome<'session>> {
    let origin = scope.root_origin();
    scope.dependency(&origin, role, hostile_reference)
}

pub(crate) fn required_root_dependency<'session>(
    scope: &mut ParseContext<'session, '_>,
    role: &DependencyRoleId,
    hostile_reference: &str,
) -> ParseResult<DependencySnapshot<'session>> {
    let outcome = root_dependency(scope, role, hostile_reference)?;
    scope.into_available_dependency(outcome)
}

/// Submits the smallest complete canonical Scene accepted by the production import rail.
pub(crate) fn submit_minimal_scene(scope: &mut ParseContext<'_, '_>) -> ParseResult<()> {
    submit_scene_with_space(scope, SceneSpace::UNKNOWN)
}

/// Submits a complete node-only Scene large enough for validation-stage control tests.
pub(crate) fn submit_node_scene(
    scope: &mut ParseContext<'_, '_>,
    node_count: usize,
) -> ParseResult<()> {
    submit_node_scene_with_name(scope, node_count, None)
}

/// Submits one complete node-only Scene with a nonempty canonical node name.
pub(crate) fn submit_named_scene(scope: &mut ParseContext<'_, '_>, name: &str) -> ParseResult<()> {
    submit_node_scene_with_name(scope, 1, Some(name))
}

fn submit_node_scene_with_name(
    scope: &mut ParseContext<'_, '_>,
    node_count: usize,
    name: Option<&str>,
) -> ParseResult<()> {
    let roots = (0..node_count)
        .map(|index| NodeLocalId::new(u32::try_from(index).expect("test node index fits u32")))
        .collect::<Vec<_>>();
    let nodes = (0..node_count)
        .map(|_| {
            let node = NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            );
            match name {
                Some(name) => node.with_name(name),
                None => node,
            }
        })
        .collect::<Vec<_>>();
    let scene_space = SceneSpace::UNKNOWN;

    scope.submit_complete(SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&scene_space, &[], &[]),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::empty(),
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::empty(),
    ))
}

/// Submits a complete Scene whose node-parent relation must be rejected by canonical preflight.
pub(crate) fn submit_invalid_parent_scene(scope: &mut ParseContext<'_, '_>) -> ParseResult<()> {
    let roots = [NodeLocalId::new(0)];
    let nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            Presence::Present(NodeParent::new(NodeLocalId::new(2), 0)),
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        ),
    ];
    let scene_space = SceneSpace::UNKNOWN;

    scope.submit_complete(SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&scene_space, &[], &[]),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::empty(),
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::empty(),
    ))
}

/// Submits the minimal complete Scene with a caller-selected coordinate profile.
pub(crate) fn submit_scene_with_space(
    scope: &mut ParseContext<'_, '_>,
    scene_space: SceneSpace,
) -> ParseResult<()> {
    let roots = [];
    let nodes = [];
    scope.submit_complete(SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&scene_space, &[], &[]),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::empty(),
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::empty(),
    ))
}
