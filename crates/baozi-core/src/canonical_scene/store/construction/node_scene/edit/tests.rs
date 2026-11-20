//! Shared actual Scene fixtures for selected and space edit tests.
use super::super::tests::{profile_fixture, single_trs_batch, test_limits};
use super::super::{NodeSceneSuccessParts, NodeSceneTestTransaction};
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, CameraLocalId, DeformationAuthoringBatch,
    GeometryAuthoringBatch, LightLocalId, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId,
    Presence, SceneAuthoringBatch, SpatialAuthoringBatch,
};
use crate::entity::{
    AuthoredTransform, CameraProjection, LightDefinition, LightEmission, LightKind,
};
use crate::identity::{ReservedSceneGeneration, SceneGenerationError, SceneGenerationId};
use crate::math::Color;
use crate::scene_space::SceneSpace;
use crate::{LocalAxes, SceneValidationLimits};
use std::sync::atomic::AtomicU64;
pub(super) fn build_single_trs_scene(generation_source: &AtomicU64) -> NodeSceneSuccessParts {
    try_build_single_trs_scene(|| SceneGenerationId::reserve_from(generation_source))
        .expect("single-node edit fixture must publish success")
}

pub(super) fn try_build_single_trs_scene(
    reserve_generation: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
) -> Option<NodeSceneSuccessParts> {
    try_build_scene(reserve_generation, false)
}

pub(super) fn try_build_geometry_scene(
    reserve_generation: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
) -> Option<NodeSceneSuccessParts> {
    try_build_scene(reserve_generation, true)
}

pub(super) fn try_build_geometry_scene_with_primitives(
    reserve_generation: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    count: usize,
) -> Option<NodeSceneSuccessParts> {
    try_build_scene_with_primitives(reserve_generation, count, None)
}

pub(super) fn try_build_sparse_space_scene() -> Option<NodeSceneSuccessParts> {
    try_build_scene_with_primitives(SceneGenerationId::reserve, 3, Some(1))
}

fn try_build_scene(
    reserve_generation: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    with_geometry: bool,
) -> Option<NodeSceneSuccessParts> {
    try_build_scene_with_primitives(reserve_generation, usize::from(with_geometry), None)
}

fn try_build_scene_with_primitives(
    reserve_generation: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    count: usize,
    unchanged_row: Option<usize>,
) -> Option<NodeSceneSuccessParts> {
    use crate::attribute::{AttributeDomain, AttributeSemantic};
    use crate::canonical_scene::store::production::{
        AuthoringRange, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
        GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    };

    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let translated = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::try_trs(
            crate::math::Vec3::new(2.0, 3.0, 5.0),
            crate::math::Quat::IDENTITY,
            crate::math::Vec3::new(1.0, 1.0, 1.0),
        )
        .unwrap(),
        Presence::Absent,
        Presence::Absent,
    )];
    let roots = [NodeLocalId::new(0)];
    let nodes = if unchanged_row.is_some() {
        NodeAuthoringBatch::new(Presence::Present(&roots), &translated)
    } else {
        single_trs_batch()
    };
    let appearance = AppearanceAuthoringBatch::empty();
    let mut attributes: Vec<_> = (0..count)
        .map(|index| {
            GeometryAttributeAuthoring::f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                if unchanged_row == Some(index) {
                    &[0.0; 9]
                } else {
                    &[-0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
                },
            )
        })
        .collect();
    let primitives: Vec<_> = (0..count)
        .map(|index| {
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Present(&[0, 1, 2]),
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(index as u32, 1),
            )
        })
        .collect();
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
        0,
        count as u32,
    ))];
    let geometry = if count != 0 {
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[])
    } else {
        GeometryAuthoringBatch::empty()
    };
    let deformation = DeformationAuthoringBatch::empty();
    let animations = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        nodes,
        appearance,
        &geometry,
        deformation,
        animations,
    );
    let input = SceneAuthoringBatch::new(
        spatial,
        nodes,
        appearance,
        geometry,
        deformation,
        animations,
        profile.batch(),
    );
    let build =
        NodeSceneTestTransaction::try_new(test_limits(), input, SceneValidationLimits::default())
            .ok()?
            .finish_draft()
            .ok()?;
    let terminal = build
        .complete_with_generation_source_for_test(reserve_generation)
        .ok()?;
    match terminal {
        super::super::NodeSceneConstructionTerminal::Success(parts) => Some(parts),
        terminal => {
            drop(terminal);
            None
        }
    }
}

fn build_spatial_scene(
    generation_source: &AtomicU64,
    projection: CameraProjection,
    light_kind: LightKind,
    emission: LightEmission,
) -> NodeSceneSuccessParts {
    let scene_space = SceneSpace::STANDARD_TARGET;
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Present(CameraLocalId::new(0)),
        Presence::Present(LightLocalId::new(0)),
    )];
    let cameras = [projection];
    let lights = [LightDefinition::new(
        light_kind,
        LocalAxes::STANDARD,
        emission,
    )];
    let spatial = SpatialAuthoringBatch::new(&scene_space, &cameras, &lights);
    let node_batch = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let appearance = AppearanceAuthoringBatch::empty();
    let geometry = GeometryAuthoringBatch::empty();
    let deformation = DeformationAuthoringBatch::empty();
    let animations = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        node_batch,
        appearance,
        &geometry,
        deformation,
        animations,
    );
    let input = SceneAuthoringBatch::new(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animations,
        profile.batch(),
    );
    let build =
        NodeSceneTestTransaction::try_new(test_limits(), input, SceneValidationLimits::default())
            .expect("spatial edit fixture admission")
            .finish_draft()
            .expect("spatial edit fixture construction");
    let terminal = build
        .complete_with_generation_source_for_test(|| {
            SceneGenerationId::reserve_from(generation_source)
        })
        .expect("spatial edit fixture publication");
    match terminal {
        super::super::NodeSceneConstructionTerminal::Success(parts) => parts,
        _ => panic!("spatial edit fixture must publish success"),
    }
}

fn spatial_fixture_values() -> (CameraProjection, LightKind, LightEmission) {
    (
        CameraProjection::perspective(LocalAxes::STANDARD, 1.0, Some(1.5), 0.1, Some(100.0))
            .expect("spatial edit camera"),
        LightKind::point(Some(50.0)).expect("spatial edit point light"),
        LightEmission::try_from_scaled_linear_srgb(Color::WHITE, 10.0)
            .expect("spatial edit emission"),
    )
}

pub(super) fn build_populated_spatial_scene(
    generation_source: &AtomicU64,
) -> NodeSceneSuccessParts {
    let (projection, light_kind, emission) = spatial_fixture_values();
    build_spatial_scene(generation_source, projection, light_kind, emission)
}

use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit, TestDimension,
    final_progress,
};
use baozi_operation::__retained_store_integration::authority::StoreExecutionPolicy;
use baozi_operation::{
    DimensionPolicy, LedgerLimits, OperationControl, StoreResourceUsage, StoreTerminalCause,
};

pub(super) type EditOperation<'scene> = super::transaction::SceneEditTransaction<
    'scene,
    SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
    TestDimension,
>;

pub(super) const DEFAULT_EDIT_WORK_LIMIT: u64 = 8 << 20;

pub(super) fn direct_scene_edit_operation<'scene>(
    input: &'scene mut crate::ValidatedScene,
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
) -> (EditOperation<'scene>, StoreExecutionPolicy, usize) {
    let (operation, policy, evidence) = direct_scene_edit_runtime(control, DEFAULT_EDIT_WORK_LIMIT);
    (
        EditOperation::from_operation(input, operation),
        policy,
        evidence,
    )
}

pub(super) fn direct_scene_edit_runtime(
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
    work_limit: u64,
) -> (
    crate::canonical_scene::store::construction::SceneDirectOperation,
    StoreExecutionPolicy,
    usize,
) {
    let dimensions = [
        TestDimension::ScratchBytes,
        TestDimension::SceneOutput,
        TestDimension::Work,
        TestDimension::OutcomeEvidence,
    ];
    let limits = LedgerLimits::with_evidence_byte_limit(
        8 << 20,
        baozi_operation::DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT,
        dimensions.into_iter().map(|dimension| {
            let limit = if dimension == TestDimension::Work {
                work_limit
            } else {
                DEFAULT_EDIT_WORK_LIMIT
            };
            (
                dimension,
                DimensionPolicy::reservable_bytes(limit, limit, 8 << 20),
            )
        }),
    )
    .unwrap();
    let policy = StoreExecutionPolicy {
        work_dimension: dimensions[2] as usize,
        scratch_dimension: dimensions[0] as usize,
        retained_dimension: dimensions[1] as usize,
        semantic_bytes_dimension: None,
    };
    let operation = crate::canonical_scene::store::construction::SceneDirectOperation::try_new(
        control, limits, policy,
    )
    .unwrap();
    (operation, policy, dimensions[3] as usize)
}

pub(super) struct PublishedEdit<E> {
    pub(super) evidence: E,
    pub(super) resources: StoreResourceUsage,
}

pub(super) fn publish_selected_edit(
    input: &mut crate::ValidatedScene,
    replacements: &[crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryReplacementFixture<'_>],
) -> PublishedEdit<super::transaction::SceneGeometrySelectionEvidence> {
    try_publish_selected_edit(input, replacements).unwrap()
}

pub(super) fn try_publish_selected_edit(
    input: &mut crate::ValidatedScene,
    replacements: &[crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryReplacementFixture<'_>],
) -> Result<
    PublishedEdit<super::transaction::SceneGeometrySelectionEvidence>,
    super::transaction::SceneEditRejection<TestDimension>,
> {
    use crate::canonical_scene::store::typed_storage::geometry::fixtures::capture_geometry_fixtures;

    let (mut operation, policy, evidence_dimension) =
        direct_scene_edit_operation(input, OperationControl::default());
    let mappings = operation
        .with_action_execution(|_, execution| {
            capture_geometry_fixtures(
                execution,
                policy.scratch_dimension,
                replacements.iter().copied(),
            )
        })
        .unwrap();
    let result = operation.build_geometry(mappings, evidence_dimension);
    match result {
        Ok(Some(candidate)) => Ok(finish_edit(
            operation
                .complete_geometry(candidate, final_progress())
                .unwrap(),
        )),
        Ok(None) => panic!("the publication fixture requires an effective edit"),
        Err(cause) => {
            drop(
                operation
                    .finish_without_output(Some(cause.stable_code()), final_progress())
                    .unwrap(),
            );
            Err(cause)
        }
    }
}

pub(super) fn publish_space_edit(
    input: &mut crate::ValidatedScene,
    target: crate::space_conversion::TargetSpace,
    assumptions: Option<crate::space_conversion::TargetSpace>,
) -> PublishedEdit<super::transaction::SceneSpaceConversionEvidence> {
    let (mut operation, _, _) = direct_scene_edit_operation(input, OperationControl::default());
    let candidate = operation
        .build_space(target, assumptions, crate::LengthRounding::Allow)
        .unwrap()
        .expect("the fixture requests a changed space declaration or conversion");
    finish_edit(
        operation
            .complete_space(candidate, final_progress())
            .unwrap(),
    )
}

fn finish_edit<E>(
    completion: super::transaction::SceneEditDirectCompletion<TestDimension, E>,
) -> PublishedEdit<E> {
    assert_eq!(completion.terminal_cause, StoreTerminalCause::Success);
    let evidence = completion
        .evidence
        .expect("the accepted edit returns evidence");
    PublishedEdit {
        evidence,
        resources: completion.resources,
    }
}
