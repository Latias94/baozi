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
use baozi_operation::PhysicalStorageAccount;
use std::sync::atomic::AtomicU64;
pub(super) fn build_single_trs_scene(
    account: PhysicalStorageAccount,
    generation_source: &AtomicU64,
) -> NodeSceneSuccessParts {
    try_build_single_trs_scene(account, || {
        SceneGenerationId::reserve_from(generation_source)
    })
    .expect("single-node edit fixture must publish success")
}

pub(super) fn try_build_single_trs_scene(
    account: PhysicalStorageAccount,
    reserve_generation: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
) -> Option<NodeSceneSuccessParts> {
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = single_trs_batch();
    let appearance = AppearanceAuthoringBatch::empty();
    let geometry = GeometryAuthoringBatch::empty();
    let deformation = DeformationAuthoringBatch::empty();
    let animations = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        nodes,
        appearance,
        geometry,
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
    let build = NodeSceneTestTransaction::with_account(
        account,
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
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
    account: PhysicalStorageAccount,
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
        geometry,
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
    let build = NodeSceneTestTransaction::with_account(
        account,
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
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
    account: PhysicalStorageAccount,
    generation_source: &AtomicU64,
) -> NodeSceneSuccessParts {
    let (projection, light_kind, emission) = spatial_fixture_values();
    build_spatial_scene(account, generation_source, projection, light_kind, emission)
}

use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit, final_progress,
};
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStorage, RetainedStoreSharePlan, StoreExecutionPolicy,
};
use baozi_operation::{
    DimensionPolicy, LedgerLimits, LedgerSnapshot, OperationControl, StoreDimensionKey,
    StoreDimensionSemanticId, StoreKeyDomain, StorePhaseKey, StorePhaseSemanticId,
    StoreSemanticCatalogId, StoreTerminalCause,
};

pub(super) type EditOperation =
    DirectStoreOperation<SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit>;

pub(super) fn direct_scene_edit_operation(
    input: &crate::ValidatedScene,
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
) -> (
    EditOperation,
    StoreExecutionPolicy<StorePhaseKey, StoreDimensionKey>,
    StoreDimensionKey,
) {
    use std::num::{NonZeroU32, NonZeroU64};

    let catalog = StoreSemanticCatalogId::new(*b"baozi-unit-edit-", NonZeroU32::MIN);
    let domain = StoreKeyDomain::try_new(catalog).unwrap();
    let dimensions = [1, 2, 3, 4, 5].map(|local| {
        domain
            .try_admit_dimension(StoreDimensionSemanticId::new(
                catalog,
                NonZeroU64::new(local).unwrap(),
            ))
            .unwrap()
    });
    let phases = [1, 2].map(|local| {
        domain
            .try_admit_phase(StorePhaseSemanticId::new(
                catalog,
                NonZeroU64::new(local).unwrap(),
            ))
            .unwrap()
    });
    let limits = LedgerLimits::new(
        8 << 20,
        dimensions.map(|dimension| {
            (
                dimension,
                DimensionPolicy::reservable_bytes(8 << 20, 8 << 20, 0, 8 << 20),
            )
        }),
    )
    .unwrap();
    let policy = StoreExecutionPolicy {
        phase: phases[0],
        work_dimension: dimensions[2],
        scratch_dimension: dimensions[0],
        retained_dimension: dimensions[1],
        semantic_bytes_dimension: None,
    };
    let operation = EditOperation::try_new_derived(
        control,
        limits,
        &phases,
        input.as_node_scene().lineage(),
        RetainedStoreSharePlan::new(dimensions[4], dimensions[4]),
        policy,
        phases[1],
    )
    .unwrap();
    (operation, policy, dimensions[3])
}

pub(super) struct PublishedEdit {
    pub(super) scene: crate::ValidatedScene,
    pub(super) evidence: super::transaction::SceneEditEvidence,
    pub(super) snapshot: RetainedStorage<LedgerSnapshot<StorePhaseKey, StoreDimensionKey>>,
}

impl PublishedEdit {
    pub(super) fn output(&self) -> &crate::canonical_scene::store::typed_storage::SceneTables {
        &self.scene.as_node_scene().tables
    }
}

pub(super) fn publish_selected_edit(
    input: &crate::ValidatedScene,
    replacements: &[super::transaction::SceneGeometryReplacement<'_>],
    digest: crate::provenance::OptionsDigest,
) -> PublishedEdit {
    try_publish_selected_edit(input, replacements, digest).unwrap()
}

pub(super) fn try_publish_selected_edit(
    input: &crate::ValidatedScene,
    replacements: &[super::transaction::SceneGeometryReplacement<'_>],
    digest: crate::provenance::OptionsDigest,
) -> Result<PublishedEdit, super::transaction::SceneEditRejection> {
    use super::transaction::{
        SceneEditTransaction, SceneGeometryPlanStorage, build_direct_scene_edit,
    };

    let (mut operation, policy, evidence_dimension) =
        direct_scene_edit_operation(input, OperationControl::default());
    let mut mappings = operation
        .with_action_execution(|execution| {
            SceneGeometryPlanStorage::try_new(
                execution,
                policy.phase,
                policy.scratch_dimension,
                replacements.len(),
            )
        })
        .unwrap();
    let result = build_direct_scene_edit(
        SceneEditTransaction::geometry(
            input,
            replacements,
            mappings.scratch(),
            digest,
            SceneValidationLimits::default(),
        ),
        &mut operation,
        policy.phase,
        evidence_dimension,
    );
    drop(mappings);
    match result {
        Ok(candidate) => Ok(finish_edit(candidate, operation)),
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
    input: &crate::ValidatedScene,
    target: crate::space_conversion::TargetSpace,
    assumptions: Option<crate::space_conversion::TargetSpace>,
) -> PublishedEdit {
    use super::transaction::{
        SceneEditTransaction, build_direct_scene_edit, resolve_scene_space_conversion,
    };

    let resolved = resolve_scene_space_conversion(input, target, assumptions).unwrap();
    let (mut operation, policy, evidence_dimension) =
        direct_scene_edit_operation(input, OperationControl::default());
    let candidate = build_direct_scene_edit(
        SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
        &mut operation,
        policy.phase,
        evidence_dimension,
    )
    .unwrap();
    finish_edit(candidate, operation)
}

fn finish_edit(
    candidate: super::transaction::SceneEditCandidate,
    operation: EditOperation,
) -> PublishedEdit {
    let completion = candidate
        .complete_direct(operation, final_progress())
        .unwrap();
    assert_eq!(completion.terminal_cause, StoreTerminalCause::Success);
    let (scene, evidence) = completion
        .output
        .expect("the changed edit returns one Scene");
    PublishedEdit {
        scene,
        evidence,
        snapshot: completion.snapshot,
    }
}
