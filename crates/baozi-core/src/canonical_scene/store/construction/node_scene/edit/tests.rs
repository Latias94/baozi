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
    account: &PhysicalStorageAccount,
    generation_source: &AtomicU64,
) -> NodeSceneSuccessParts {
    try_build_single_trs_scene(account, || {
        SceneGenerationId::reserve_from(generation_source)
    })
    .expect("single-node edit fixture must publish success")
}

pub(super) fn try_build_single_trs_scene(
    account: &PhysicalStorageAccount,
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
    let mut invocation_root_1 =
        crate::canonical_scene::store::construction::SceneInvocationRoot::new();
    let build = NodeSceneTestTransaction::with_account(
        &mut invocation_root_1,
        account,
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
    .ok()?
    .finish_draft()
    .ok()?;
    let terminal = build
        .publish_with_generation_source_for_test(reserve_generation)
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
    account: &PhysicalStorageAccount,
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
    let mut invocation_root_2 =
        crate::canonical_scene::store::construction::SceneInvocationRoot::new();
    let build = NodeSceneTestTransaction::with_account(
        &mut invocation_root_2,
        account,
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
    .expect("spatial edit fixture admission")
    .finish_draft()
    .expect("spatial edit fixture construction");
    let terminal = build
        .publish_with_generation_source_for_test(|| {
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
    account: &PhysicalStorageAccount,
    generation_source: &AtomicU64,
) -> NodeSceneSuccessParts {
    let (projection, light_kind, emission) = spatial_fixture_values();
    build_spatial_scene(account, generation_source, projection, light_kind, emission)
}

use baozi_operation::__retained_store_integration::authority::{
    FiniteRetainedStoreStartPlan, FiniteStoreLedgerPlan, StoreOutputPolicy,
};
use baozi_operation::{StoreDimensionKey, StorePhaseKey};

pub(super) fn finite_scene_edit_plans(
    reject_evidence: bool,
) -> (
    FiniteStoreLedgerPlan,
    FiniteRetainedStoreStartPlan,
    [StoreDimensionKey; 6],
    [StorePhaseKey; 3],
) {
    use baozi_operation::__retained_store_integration::authority::{
        RetainedStoreSharePlan, RetainedStoreWriterPlan,
    };
    use baozi_operation::{
        DimensionPolicy, RetainedStoreBatchLimits, RetainedStoreFailureTerminalWorkPlan,
        StoreDimensionSemanticId, StoreFallbackEnvelope, StoreKeyDomain, StorePhaseSemanticId,
        StoreSemanticCatalogId,
    };
    use std::num::{NonZeroU32, NonZeroU64};

    let catalog = StoreSemanticCatalogId::new(*b"baozi-unit-store", NonZeroU32::MIN);
    let domain = StoreKeyDomain::try_new(catalog).unwrap();
    let dimensions = [1, 2, 3, 4, 5, 6].map(|local| {
        domain
            .try_admit_dimension(StoreDimensionSemanticId::new(
                catalog,
                NonZeroU64::new(local).unwrap(),
            ))
            .unwrap()
    });
    let phases = [1, 2, 3].map(|local| {
        domain
            .try_admit_phase(StorePhaseSemanticId::new(
                catalog,
                NonZeroU64::new(local).unwrap(),
            ))
            .unwrap()
    });
    let requirement =
        RetainedStoreFailureTerminalWorkPlan::requirement_for_evidence_work(3, 4096, 4096).unwrap();
    let failure = RetainedStoreFailureTerminalWorkPlan::with_evidence_work(
        dimensions[5],
        3,
        4096,
        4096,
        (5 << 20) + requirement.attempted_work_limit(),
        (5 << 20) + requirement.consumed_work_limit(),
    )
    .unwrap();
    let mut policies = dimensions.map(|dimension| {
        (
            dimension,
            DimensionPolicy::reservable_bytes(1 << 20, 1 << 20, 1 << 20, 8 << 20)
                .with_published_outcome_evidence_limit(1 << 20),
        )
    });
    if reject_evidence {
        policies[4].1 = policies[4].1.with_published_outcome_evidence_limit(1);
    }
    policies[5].1 = requirement.dimension_policy();
    let ledger =
        FiniteStoreLedgerPlan::try_new(domain, 8 << 20, 8 << 20, policies, phases).unwrap();
    let plan = FiniteRetainedStoreStartPlan::new(
        RetainedStoreWriterPlan::new(
            phases[2],
            dimensions[0],
            dimensions[1],
            RetainedStoreBatchLimits::new(4, 4).unwrap(),
        ),
        RetainedStoreSharePlan::new(dimensions[2], dimensions[3]),
        StoreFallbackEnvelope::new(23),
        dimensions[4],
        1,
        failure,
    );
    (ledger, plan, dimensions, phases)
}

pub(super) fn finite_output_policy(
    dimensions: [StoreDimensionKey; 6],
    phases: [StorePhaseKey; 3],
) -> StoreOutputPolicy {
    StoreOutputPolicy {
        phase: phases[2],
        work_dimension: dimensions[2],
        scratch_dimension: dimensions[0],
        retained_dimension: dimensions[1],
        output_dimension: dimensions[3],
        evidence_dimension: dimensions[4],
        semantic_bytes_dimension: None,
    }
}

pub(super) struct PublishedEdit {
    pub(super) scene: crate::ValidatedScene,
    pub(super) evidence: super::transaction::SceneEditEvidence,
    pub(super) facts: baozi_operation::FiniteStoreFacts,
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
    use super::transaction::{SceneEditTransaction, SceneGeometryPlanStorage};
    use crate::canonical_scene::store::construction::{
        SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit,
    };
    use baozi_operation::__retained_store_integration::authority::FiniteStoreInvocationRoot;

    let (ledger, start, dimensions, phases) = finite_scene_edit_plans(false);
    let policy = finite_output_policy(dimensions, phases);
    FiniteStoreInvocationRoot::<
        SceneConstructionOwner,
        SceneConstructionPhase,
        SceneConstructionUnit,
    >::run_output_operation(
        baozi_operation::OperationControl::default(),
        ledger,
        input.as_node_scene().lineage().account(),
        start,
        |mut operation| {
            let mut mappings = operation
                .with_action_execution(policy.work_dimension, |execution| {
                    SceneGeometryPlanStorage::try_new(
                        execution,
                        policy.phase,
                        policy.scratch_dimension,
                        replacements.len(),
                    )
                })
                .unwrap();
            let mut assembly = operation
                .try_output_assembly(policy, Some(finite_evidence_plan(policy)))
                .unwrap();
            let candidate = match super::transaction::build_finite_scene_edit(
                SceneEditTransaction::geometry(
                    input,
                    replacements,
                    mappings.scratch(),
                    digest,
                    SceneValidationLimits::default(),
                ),
                &mut assembly,
                policy,
            ) {
                Ok(candidate) => candidate,
                Err(cause) => {
                    drop(mappings);
                    drop(assembly.reject(cause.stable_code()).unwrap().handoff());
                    return Err(cause);
                }
            };
            drop(mappings);
            Ok(finish_edit(candidate, assembly))
        },
    )
    .unwrap()
}

pub(super) fn publish_space_edit(
    input: &crate::ValidatedScene,
    target: crate::space_conversion::TargetSpace,
    assumptions: Option<crate::space_conversion::TargetSpace>,
) -> PublishedEdit {
    use super::transaction::{SceneEditTransaction, resolve_scene_space_conversion};
    use crate::canonical_scene::store::construction::{
        SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit,
    };
    use baozi_operation::__retained_store_integration::authority::FiniteStoreInvocationRoot;

    let resolved = resolve_scene_space_conversion(input, target, assumptions).unwrap();
    let (ledger, start, dimensions, phases) = finite_scene_edit_plans(false);
    let policy = finite_output_policy(dimensions, phases);
    FiniteStoreInvocationRoot::<
        SceneConstructionOwner,
        SceneConstructionPhase,
        SceneConstructionUnit,
    >::run_output_operation(
        baozi_operation::OperationControl::default(),
        ledger,
        input.as_node_scene().lineage().account(),
        start,
        |operation| {
            let mut assembly = operation
                .try_output_assembly(policy, Some(finite_evidence_plan(policy)))
                .unwrap();
            let candidate = super::transaction::build_finite_scene_edit(
                SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
                &mut assembly,
                policy,
            )
            .unwrap();
            finish_edit(candidate, assembly)
        },
    )
    .unwrap()
}

pub(super) fn finite_evidence_plan(
    policy: StoreOutputPolicy,
) -> baozi_operation::RetainedStoreBlockTablePlan {
    use baozi_operation::__retained_store_integration::authority::RetainedStoreWriterPlan;
    use baozi_operation::{RetainedStoreBatchLimits, RetainedStoreBlockTablePlan};

    let members = super::transaction::SceneEditTransaction::max_evidence_members();
    RetainedStoreBlockTablePlan::new(
        RetainedStoreWriterPlan::new(
            policy.phase,
            policy.scratch_dimension,
            policy.retained_dimension,
            RetainedStoreBatchLimits::new(members + 1, 4).unwrap(),
        ),
        members,
        members,
    )
    .unwrap()
}

fn finish_edit(
    candidate: super::transaction::SceneEditCandidate,
    assembly: baozi_operation::__retained_store_integration::authority::FiniteStoreOutputAssembly<
        '_,
        crate::canonical_scene::store::construction::SceneConstructionOwner,
        crate::canonical_scene::store::construction::SceneConstructionPhase,
        crate::canonical_scene::store::construction::SceneConstructionUnit,
    >,
) -> PublishedEdit {
    use super::transaction::{FiniteSceneEditPublication, publish_finite_scene_edit};
    use crate::canonical_scene::store::construction::final_progress;

    let FiniteSceneEditPublication::Success(prepared) =
        publish_finite_scene_edit(candidate, assembly, final_progress()).unwrap()
    else {
        panic!("the actual edit must publish success")
    };
    let (scene, evidence, facts) = prepared.into_parts();
    PublishedEdit {
        scene,
        evidence,
        facts,
    }
}
