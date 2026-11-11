//! Retained Store fixtures over the production materializer and central validator.
//!
//! These test-only owners preserve borrowed-account and retained-publication fault coverage.
//! Ordinary import completes its candidate through the direct operation.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use baozi_operation::__retained_store_integration::authority::{
    PreparedStoreFallback, StoreOutputAssembly, StoreOutputOpenFailure, StoreOutputOrigin,
    StoreOutputPolicy,
};
use baozi_operation::{
    OperationControl, PhysicalStorageAccount, PublishedStoreFallbackOutput, StoreLedgerEvidence,
};

use crate::SceneValidationLimits;
use crate::identity::{ReservedSceneGeneration, SceneGenerationError, SceneGenerationId};

use super::super::super::production::SceneAuthoringBatch;
use super::super::{
    GENERATION_EXHAUSTED_CODE, SceneConstructionError, SceneConstructionLimits,
    SceneConstructionPhase, SceneConstructionStartError, SceneConstructionUnit,
    SceneFailureEvidenceWork, SceneInvocationRoot, SceneOperationStart, SceneStoreOperation,
    final_progress, try_plan_scene_operation,
};
use super::{
    NodeSceneBuildFaults, NodeSceneCandidate, NodeSceneConstruction,
    NodeSceneConstructionRejection, SceneStorage,
};

/// Corrupts retained appearance rows or bytes after authoring admission.
#[derive(Debug, Clone, Copy)]
pub(super) enum AppearanceBuildFault {
    ImageCount,
    EmptyImage,
    ImagePartition,
    InvalidMediaType,
    TextureImage,
    TextureSampler,
    BindingTexture,
    BindingPartition,
    BindingColor,
    BindingChannels,
    BindingStrength,
    DuplicateRole,
    MaterialWorkflow,
    SourceKeyOverlap,
}

impl AppearanceBuildFault {
    pub(super) const ALL: [Self; 14] = [
        Self::ImageCount,
        Self::EmptyImage,
        Self::ImagePartition,
        Self::InvalidMediaType,
        Self::TextureImage,
        Self::TextureSampler,
        Self::BindingTexture,
        Self::BindingPartition,
        Self::BindingColor,
        Self::BindingChannels,
        Self::BindingStrength,
        Self::DuplicateRole,
        Self::MaterialWorkflow,
        Self::SourceKeyOverlap,
    ];

    pub(super) fn corrupt(
        self,
        storage: &mut crate::canonical_scene::store::typed_storage::appearance::AppearanceRows,
    ) {
        use crate::appearance::{
            ColorInterpretation, ShadingModel, TextureChannelSwizzle, TextureStrength,
        };
        use crate::canonical_scene::store::typed_storage::TableRange;
        use crate::canonical_scene::store::typed_storage::appearance::{
            StoredImageIndex, StoredSamplerIndex, StoredTextureIndex,
        };

        match self {
            Self::ImageCount => storage.images.clear(),
            Self::EmptyImage => storage.images[0].payload = TableRange::new(0, 0),
            Self::ImagePartition => {
                let range = storage.images[0].payload;
                storage.images[0].payload = TableRange::new(1, range.len());
            }
            Self::InvalidMediaType => {}
            Self::TextureImage => {
                storage.textures[0].image = StoredImageIndex(storage.images.len() as u32);
            }
            Self::TextureSampler => {
                storage.textures[0].sampler = StoredSamplerIndex(storage.samplers.len() as u32);
            }
            Self::BindingTexture => {
                storage.bindings[0].texture = StoredTextureIndex(storage.textures.len() as u32);
            }
            Self::BindingPartition => storage.materials[0].bindings = TableRange::new(1, 2),
            Self::BindingColor => storage.bindings[0].color = ColorInterpretation::Data,
            Self::BindingChannels => storage.bindings[0].channels = TextureChannelSwizzle::RED,
            Self::BindingStrength => {
                storage.bindings[0].strength = TextureStrength::try_new(2.0).unwrap();
            }
            Self::DuplicateRole => storage.bindings[1] = storage.bindings[0],
            Self::MaterialWorkflow => {
                storage.materials[0].shading = ShadingModel::PbrSpecularGlossiness
            }
            Self::SourceKeyOverlap => storage.bindings[0].source_key = storage.images[0].media_type,
        }
    }
    pub(super) fn corrupt_payloads(
        self,
        payloads: &mut crate::canonical_scene::store::typed_storage::appearance::AppearancePayloads,
    ) {
        if matches!(self, Self::InvalidMediaType) {
            payloads.text[0] = 0xff;
        }
    }
}

/// Corrupts retained animation values after authoring admission has succeeded.
#[derive(Debug, Clone, Copy)]
pub(super) enum AnimationBuildFault {
    ClipCount,
    ChannelPartition,
    SyntheticNodeTarget,
    DuplicateTarget,
    UnorderedTimes,
    NonUnitRotation,
    MorphWidth,
    MissingCubicTangent,
    NonFiniteTangent,
    NegativeDuration,
}

impl AnimationBuildFault {
    pub(super) const ALL: [Self; 10] = [
        Self::ClipCount,
        Self::ChannelPartition,
        Self::SyntheticNodeTarget,
        Self::DuplicateTarget,
        Self::UnorderedTimes,
        Self::NonUnitRotation,
        Self::MorphWidth,
        Self::MissingCubicTangent,
        Self::NonFiniteTangent,
        Self::NegativeDuration,
    ];

    pub(super) fn corrupt(
        self,
        storage: &mut crate::canonical_scene::store::typed_storage::animation::AnimationStorage,
    ) {
        use crate::canonical_scene::store::typed_storage::animation::StoredAnimationTarget;
        use crate::canonical_scene::store::typed_storage::{StoredNodeIndex, TableRange};

        match self {
            Self::ClipCount => storage.clips.clear(),
            Self::ChannelPartition => storage.clips[0].channels = TableRange::new(0, 2),
            Self::SyntheticNodeTarget => {
                storage.channels[0].target =
                    StoredAnimationTarget::NodeTranslation(StoredNodeIndex(0));
            }
            Self::DuplicateTarget => storage.channels[1].target = storage.channels[0].target,
            Self::UnorderedTimes => storage.times[1] = storage.times[0],
            Self::NonUnitRotation => {
                let start = storage.channels[1].values.start();
                storage.values[start + 3] = 0.0;
            }
            Self::MorphWidth => {
                let range = storage.channels[2].values;
                storage.channels[2].values = TableRange::new(range.start(), range.len() - 1);
            }
            Self::MissingCubicTangent => storage.channels[2].in_tangents = None,
            Self::NonFiniteTangent => storage.in_tangents[0] = f32::NAN,
            Self::NegativeDuration => storage.clips[0].duration = -1.0,
        }
    }
}

/// Corrupts real deformation rows and payloads before the central validator observes them.
#[derive(Debug, Clone, Copy)]
pub(super) enum DeformationBuildFault {
    SkinCount,
    SyntheticJoint,
    ProjectiveInverseBind,
    DefinitionRange,
    InfluenceSourceOrder,
    NonFiniteWeight,
    SparseIndex,
    InstanceSkin,
}

impl DeformationBuildFault {
    pub(super) const ALL: [Self; 8] = [
        Self::SkinCount,
        Self::SyntheticJoint,
        Self::ProjectiveInverseBind,
        Self::DefinitionRange,
        Self::InfluenceSourceOrder,
        Self::NonFiniteWeight,
        Self::SparseIndex,
        Self::InstanceSkin,
    ];

    pub(super) fn corrupt(
        self,
        storage: &mut crate::canonical_scene::store::typed_storage::deformation::DeformationStorage,
    ) {
        use crate::canonical_scene::store::typed_storage::TableRange;
        use crate::canonical_scene::store::typed_storage::deformation::StoredSkinIndex;

        match self {
            Self::SkinCount => storage.skins.clear(),
            Self::SyntheticJoint => storage.joints[0].0 = 0,
            Self::ProjectiveInverseBind => storage.inverse_bind_matrices[0].cols[0][3] = 0.5,
            Self::DefinitionRange => {
                let logical = &mut storage.logical_morphs[0];
                logical.definitions = TableRange::new(1, logical.definitions.len());
            }
            Self::InfluenceSourceOrder => storage.influence_source_orders[0] = u32::MAX,
            Self::NonFiniteWeight => storage.influence_weights[0] = f32::NAN,
            Self::SparseIndex => storage.morph_sparse_indices[0] = u32::MAX,
            Self::InstanceSkin => {
                storage.mesh_instances[0].skin = Some(StoredSkinIndex(storage.skins.len() as u32));
            }
        }
    }
}

/// Mutates actual admitted values after trusted construction and before central validation.
#[derive(Debug, Clone, Copy)]
pub(super) enum SpatialBuildFault {
    CameraCount,
    LightCount,
    InvalidUnitScale,
    CoincidentAxes,
    NonFiniteLightTint,
    NonCanonicalZeroEmission,
    CameraAttachmentOutOfRange,
    LightAttachmentOutOfRange,
    OrphanCamera,
    OrphanLight,
}

impl SpatialBuildFault {
    pub(super) const ALL: [Self; 10] = [
        Self::CameraCount,
        Self::LightCount,
        Self::InvalidUnitScale,
        Self::CoincidentAxes,
        Self::NonFiniteLightTint,
        Self::NonCanonicalZeroEmission,
        Self::CameraAttachmentOutOfRange,
        Self::LightAttachmentOutOfRange,
        Self::OrphanCamera,
        Self::OrphanLight,
    ];

    pub(super) fn corrupt_spatial(
        self,
        storage: &mut crate::canonical_scene::store::typed_storage::spatial::SpatialStorage,
    ) {
        match self {
            Self::CameraCount => storage.cameras.clear(),
            Self::LightCount => storage.lights.clear(),
            Self::InvalidUnitScale => storage.space.unit_scale_to_meters = Some(0.0),
            Self::CoincidentAxes => storage.space.front_axis = storage.space.up_axis,
            Self::NonFiniteLightTint => {
                let light = storage.lights[0];
                let mut tint = light.tint();
                tint.x = f32::NAN;
                storage.lights[0] = light.with_emission_parts_for_test(tint, light.intensity());
            }
            Self::NonCanonicalZeroEmission => {
                let light = storage.lights[0];
                storage.lights[0] = light.with_emission_parts_for_test(light.tint(), -0.0);
            }
            _ => {}
        }
    }

    pub(super) fn corrupt_nodes(
        self,
        storage: &mut crate::canonical_scene::store::typed_storage::NodeStorage,
    ) {
        match self {
            Self::CameraAttachmentOutOfRange => storage.nodes[1].camera = Some(1),
            Self::LightAttachmentOutOfRange => storage.nodes[1].light = Some(1),
            Self::OrphanCamera => storage.nodes[1].camera = None,
            Self::OrphanLight => storage.nodes[1].light = None,
            _ => {}
        }
    }
}

type TestAssembly<'inv> = StoreOutputAssembly<
    'inv,
    super::super::SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
>;

#[must_use = "the admitted Scene input must be materialized or deliberately dropped"]
pub(in crate::canonical_scene::store) struct NodeSceneTestTransaction<'input, 'inv, 'account> {
    root: &'inv mut SceneInvocationRoot,
    account: &'account PhysicalStorageAccount,
    start: SceneOperationStart,
    construction: NodeSceneConstruction<'input>,
}

impl<'input, 'inv, 'account> NodeSceneTestTransaction<'input, 'inv, 'account> {
    pub(in crate::canonical_scene::store) fn with_account(
        root: &'inv mut SceneInvocationRoot,
        account: &'account PhysicalStorageAccount,
        limits: SceneConstructionLimits,
        input: SceneAuthoringBatch<'input>,
        validation_limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionStartError> {
        Self::with_account_and_control(
            root,
            account,
            limits,
            OperationControl::default(),
            input,
            validation_limits,
        )
    }

    fn with_account_and_control(
        root: &'inv mut SceneInvocationRoot,
        account: &'account PhysicalStorageAccount,
        limits: SceneConstructionLimits,
        control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
        input: SceneAuthoringBatch<'input>,
        validation_limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionStartError> {
        let construction = NodeSceneConstruction::try_new(input, validation_limits)?;
        let start =
            try_plan_scene_operation(limits, control, 8, SceneFailureEvidenceWork::minimal())?;
        Ok(Self {
            root,
            account,
            start,
            construction,
        })
    }

    pub(in crate::canonical_scene::store) fn with_account_and_cancellation(
        root: &'inv mut SceneInvocationRoot,
        account: &'account PhysicalStorageAccount,
        limits: SceneConstructionLimits,
        input: SceneAuthoringBatch<'input>,
        validation_limits: SceneValidationLimits,
        cancellation: impl baozi_operation::CancellationSignal,
    ) -> Result<Self, SceneConstructionStartError> {
        Self::with_account_and_control(
            root,
            account,
            limits,
            OperationControl::default().with_cancellation(cancellation),
            input,
            validation_limits,
        )
    }

    pub(in crate::canonical_scene::store) fn finish_draft(
        self,
    ) -> Result<NodeSceneDraftBuild<'inv>, SceneConstructionError> {
        self.finish_draft_with_faults_and_observer(None, || {})
    }

    pub(super) fn finish_draft_with_observer(
        self,
        before_preflight: impl FnOnce(),
    ) -> Result<NodeSceneDraftBuild<'inv>, SceneConstructionError> {
        self.finish_draft_with_faults_and_observer(None, before_preflight)
    }

    pub(super) fn finish_draft_with_faults(
        self,
        faults: NodeSceneBuildFaults,
    ) -> Result<NodeSceneDraftBuild<'inv>, SceneConstructionError> {
        self.finish_draft_with_faults_and_observer(Some(faults), || {})
    }

    fn finish_draft_with_faults_and_observer(
        self,
        faults: Option<NodeSceneBuildFaults>,
        before_preflight: impl FnOnce(),
    ) -> Result<NodeSceneDraftBuild<'inv>, SceneConstructionError> {
        let Self {
            root,
            account,
            start,
            construction,
        } = self;
        let policy = output_policy(start.keys);
        let mut operation = SceneStoreOperation::try_start(
            root,
            start.control,
            start.ledger_plan,
            account,
            start.start_plan,
        )
        .map_err(SceneConstructionStartError::from)?;
        before_preflight();
        let result = operation.with_output_execution(policy, None, |execution| {
            let candidate = match faults {
                Some(faults) => construction.materialize_inner(
                    execution,
                    SceneConstructionPhase::Validation,
                    SceneConstructionUnit::WorkUnits,
                    faults,
                ),
                None => construction.materialize(
                    execution,
                    SceneConstructionPhase::Validation,
                    SceneConstructionUnit::WorkUnits,
                ),
            }?;
            Ok::<_, super::SceneConstructionRejection>((candidate, execution.origin()))
        });
        let (candidate, origin) = match result {
            Ok(built) => built,
            Err(rejection) => {
                let code = rejection.stable_code();
                let rejection = rejection.into_inner();
                let authoring_rejection = semantic_rejection(rejection);
                let store = operation.prepare_minimal_fallback(code)?;
                return Ok(NodeSceneDraftBuild::Failure {
                    authoring_rejection,
                    prepared: PreparedNodeSceneFailure { store },
                });
            }
        };
        operation.try_complete_phase(policy.phase)?;
        let assembly = match operation.try_output_assembly(policy, None) {
            Ok(assembly) => assembly,
            Err(error) => {
                return Ok(NodeSceneDraftBuild::Failure {
                    authoring_rejection: None,
                    prepared: PreparedNodeSceneFailure {
                        store: error
                            .reject(super::NODE_SCENE_STORAGE_REJECTION_CODE)
                            .map_err(|cause| match cause {
                                StoreOutputOpenFailure::Open(cause) => {
                                    SceneConstructionError::Store(cause)
                                }
                                StoreOutputOpenFailure::Prepare(cause) => {
                                    SceneConstructionError::Prepare(cause)
                                }
                            })?,
                    },
                });
            }
        };
        Ok(NodeSceneDraftBuild::Draft {
            owner: PendingNodeSceneDraft {
                candidate,
                origin,
                assembly,
            },
        })
    }
}

pub(super) fn output_policy(keys: super::super::SceneStoreKeys) -> StoreOutputPolicy {
    StoreOutputPolicy {
        phase: keys.phase,
        work_dimension: keys.dimension,
        scratch_dimension: keys.dimension,
        retained_dimension: keys.dimension,
        output_dimension: keys.dimension,
        evidence_dimension: keys.dimension,
        semantic_bytes_dimension: None,
    }
}

fn semantic_rejection(
    rejection: NodeSceneConstructionRejection,
) -> Option<NodeSceneConstructionRejection> {
    use super::super::super::production::{
        AnimationAuthoringFailure, AppearanceAuthoringFailure, DeformationAuthoringFailure,
        GeometryAuthoringFailure, NodeAuthoringFailure, ProfileAuthoringFailure,
        SpatialAuthoringFailure,
    };
    match rejection {
        NodeSceneConstructionRejection::Materialization(_)
        | NodeSceneConstructionRejection::CentralValidation
        | NodeSceneConstructionRejection::CentralValidationInterrupted(_)
        | NodeSceneConstructionRejection::SpatialAuthoring(SpatialAuthoringFailure::Control(_))
        | NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Control(_))
        | NodeSceneConstructionRejection::AppearanceAuthoring(
            AppearanceAuthoringFailure::Control(_),
        )
        | NodeSceneConstructionRejection::GeometryAuthoring(GeometryAuthoringFailure::Control(_))
        | NodeSceneConstructionRejection::DeformationAuthoring(
            DeformationAuthoringFailure::Control(_),
        )
        | NodeSceneConstructionRejection::AnimationAuthoring(AnimationAuthoringFailure::Control(
            _,
        ))
        | NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Control(_)) => {
            None
        }
        rejection => Some(rejection),
    }
}

#[must_use = "a test draft owns its actual typed candidate or numeric fallback"]
#[allow(
    clippy::large_enum_variant,
    reason = "test outcomes retain the actual bounded numeric and typed owners inline"
)]
pub(in crate::canonical_scene::store) enum NodeSceneDraftBuild<'inv> {
    Draft {
        owner: PendingNodeSceneDraft<'inv>,
    },
    Failure {
        authoring_rejection: Option<NodeSceneConstructionRejection>,
        prepared: PreparedNodeSceneFailure,
    },
}

pub(in crate::canonical_scene::store) struct PendingNodeSceneDraft<'inv> {
    pub(super) candidate: NodeSceneCandidate,
    pub(super) origin: StoreOutputOrigin,
    pub(super) assembly: TestAssembly<'inv>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum SceneParseOutcome {
    Accepted,
    Rejected,
}

impl PendingNodeSceneDraft<'_> {
    pub(in crate::canonical_scene::store) fn prepare_with_generation_source(
        self,
        parse_outcome: SceneParseOutcome,
        reserve_generation: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    ) -> Result<PreparedNodeSceneConstruction, SceneConstructionError> {
        let Self {
            candidate,
            origin,
            assembly,
        } = self;
        if parse_outcome == SceneParseOutcome::Rejected {
            drop(candidate);
            drop(reserve_generation);
            let store = assembly.reject(super::NODE_SCENE_BUILD_INVARIANT_CODE)?;
            return Ok(PreparedNodeSceneConstruction::Failure(
                PreparedNodeSceneFailure { store },
            ));
        }
        let permit = match assembly.issue_finalization(origin, None, final_progress()) {
            Ok(permit) => permit,
            Err(rejection) => {
                drop(candidate);
                let store = rejection.reject(super::NODE_SCENE_BUILD_INVARIANT_CODE)?;
                return Ok(PreparedNodeSceneConstruction::Failure(
                    PreparedNodeSceneFailure { store },
                ));
            }
        };
        let generation = match catch_unwind(AssertUnwindSafe(reserve_generation)) {
            Ok(Ok(generation)) => generation,
            Ok(Err(SceneGenerationError::Exhausted)) => {
                drop(candidate);
                let store = permit.reject(GENERATION_EXHAUSTED_CODE)?;
                return Ok(PreparedNodeSceneConstruction::Failure(
                    PreparedNodeSceneFailure { store },
                ));
            }
            Err(payload) => {
                drop(candidate);
                let _ = permit.contain();
                resume_unwind(payload);
            }
        };
        let publication = match permit.commit() {
            Ok(publication) => publication,
            Err(cause) => {
                drop(candidate);
                return Err(cause.into());
            }
        };
        let scene = candidate.into_scene(generation.into_id(), publication.lineage);
        Ok(PreparedNodeSceneConstruction::Success(
            NodeSceneSuccessParts {
                scene,
                report: NodeSceneSuccessReport {
                    ledger_evidence: publication.ledger_evidence,
                },
            },
        ))
    }
}

impl NodeSceneDraftBuild<'_> {
    pub(in crate::canonical_scene::store) fn publish_for_test(
        self,
    ) -> Result<NodeSceneConstructionTerminal, SceneConstructionError> {
        self.publish_with_generation_source_for_test(SceneGenerationId::reserve)
    }

    pub(in crate::canonical_scene::store) fn publish_with_generation_source_for_test(
        self,
        reserve_generation: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    ) -> Result<NodeSceneConstructionTerminal, SceneConstructionError> {
        match self {
            Self::Draft { owner } => owner
                .prepare_with_generation_source(SceneParseOutcome::Accepted, reserve_generation)
                .map(PreparedNodeSceneConstruction::handoff),
            Self::Failure { prepared, .. } => {
                drop(reserve_generation);
                Ok(prepared.handoff_for_test())
            }
        }
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "test handoff preserves the actual bounded owners without boxing"
)]
pub(in crate::canonical_scene::store) enum PreparedNodeSceneConstruction {
    Success(NodeSceneSuccessParts),
    Failure(PreparedNodeSceneFailure),
}

impl PreparedNodeSceneConstruction {
    pub(in crate::canonical_scene::store) fn handoff(self) -> NodeSceneConstructionTerminal {
        match self {
            Self::Success(parts) => NodeSceneConstructionTerminal::Success(parts),
            Self::Failure(failure) => failure.handoff_for_test(),
        }
    }
}

pub(in crate::canonical_scene::store) struct PreparedNodeSceneFailure {
    store: PreparedStoreFallback,
}

impl PreparedNodeSceneFailure {
    pub(in crate::canonical_scene::store) fn handoff_for_test(
        self,
    ) -> NodeSceneConstructionTerminal {
        let published = self.store.handoff();
        NodeSceneConstructionTerminal::Rejected(NodeSceneFailure {
            fallback: published.fallback,
            ledger_evidence: published.ledger_evidence,
        })
    }
}

pub(in crate::canonical_scene::store) struct NodeSceneSuccessReport {
    ledger_evidence: StoreLedgerEvidence,
}

impl NodeSceneSuccessReport {
    pub(in crate::canonical_scene::store) fn ledger_evidence(&self) -> &StoreLedgerEvidence {
        &self.ledger_evidence
    }
}

pub(in crate::canonical_scene::store) struct NodeSceneSuccessParts {
    pub(in crate::canonical_scene::store) scene: SceneStorage,
    pub(in crate::canonical_scene::store) report: NodeSceneSuccessReport,
}

/// An actual numeric fallback owner. Rejected Scenes never retain synthetic evidence rows.
pub(in crate::canonical_scene::store) struct NodeSceneFailure {
    fallback: PublishedStoreFallbackOutput,
    ledger_evidence: StoreLedgerEvidence,
}

impl NodeSceneFailure {
    pub(in crate::canonical_scene::store) fn account(&self) -> &PhysicalStorageAccount {
        self.fallback.account()
    }

    pub(in crate::canonical_scene::store) fn ledger_evidence(&self) -> &StoreLedgerEvidence {
        &self.ledger_evidence
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "test terminals move the complete real Scene or fallback owners inline"
)]
pub(in crate::canonical_scene::store) enum NodeSceneConstructionTerminal {
    Success(NodeSceneSuccessParts),
    Rejected(NodeSceneFailure),
}

/// Uses the full typed-domain fixture to exercise the central boundary independently.
pub(in crate::canonical_scene::store) fn central_validation_fixture_for_test()
-> (NodeSceneSuccessParts, PhysicalStorageAccount) {
    let factory = super::tests::test_factory();
    let account = super::tests::test_account(&factory, 512);
    let parts = super::tests::build_gltf_capability_scene_for_probe(
        &account,
        &std::sync::atomic::AtomicU64::new(0),
    );
    (parts, account)
}

#[derive(Default)]
pub(in crate::canonical_scene::store) struct NodeSceneValidationTestControl {
    pub(in crate::canonical_scene::store) completed: usize,
    pub(in crate::canonical_scene::store) stop_before: Option<usize>,
}

impl super::super::super::typed_storage::validation::TypedStorageValidationControl
    for NodeSceneValidationTestControl
{
    type Error = baozi_operation::StoreWorkError;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        if self.stop_before == Some(self.completed) {
            return Ok(None);
        }
        let result = action();
        self.completed += 1;
        Ok(Some(result))
    }
}

pub(in crate::canonical_scene::store) fn revalidate_scene_for_test(
    scene: &SceneStorage,
    control: &mut NodeSceneValidationTestControl,
    counts: super::SceneEvidenceCounts,
    source_roots: usize,
) -> Option<super::NodeSceneValidationProof> {
    use super::super::super::validation::{
        AnimationValidationScratch, AnimationValidationScratchRequirements,
        DeformationValidationScratch, ProfileMeteredScratch, validate_scene_tables_metered,
    };
    let plan = scene.read_proof().central_validation_plan();
    let scratch_plan = plan.scratch_plan();
    let deformation = scratch_plan.deformation_requirements();
    let animation = AnimationValidationScratchRequirements::try_new(
        scratch_plan.animation_counts(),
        counts.node_count as usize,
        counts.mesh_instance_count as usize,
    )
    .expect("fixture animation scratch requirements");
    let mut cameras = vec![0; counts.camera_count as usize];
    let mut lights = vec![0; counts.light_count as usize];
    let mut palette_maxima = vec![None; deformation.palette_maxima];
    let mut uniqueness_marks = vec![0; deformation.uniqueness_marks];
    let mut target_marks = vec![0; animation.target_marks];
    let mut provenance_depths = vec![0; scratch_plan.profile_counts().provenance_count as usize];
    let mut scratch = super::NodeSceneMeteredValidationScratch {
        camera_placement_counts: &mut cameras,
        light_placement_counts: &mut lights,
        deformation: DeformationValidationScratch::new(&mut palette_maxima, &mut uniqueness_marks),
        animation: AnimationValidationScratch::new(&mut target_marks),
        profile: ProfileMeteredScratch::new(&mut provenance_depths),
    };
    validate_scene_tables_metered(
        control,
        counts,
        source_roots,
        &scene.tables,
        plan,
        &mut scratch,
    )
    .expect("fixture validation control does not fail")
}

pub(in crate::canonical_scene::store) fn replace_scene_proof_for_test(
    scene: &mut SceneStorage,
    proof: super::NodeSceneValidationProof,
) {
    scene.proof = proof;
}

#[derive(Debug)]
pub(super) struct GenerationSourceFault(pub(super) u32);

pub(in crate::canonical_scene::store) struct SceneSpaceEditTestParts {
    pub(in crate::canonical_scene::store) scene: crate::ValidatedScene,
    pub(in crate::canonical_scene::store) report: SceneSpaceEditTestReport,
}

pub(in crate::canonical_scene::store) struct SceneSpaceEditTestReport {
    pub(in crate::canonical_scene::store) facts: baozi_operation::FiniteStoreFacts,
    pub(in crate::canonical_scene::store) work_dimension: baozi_operation::StoreDimensionKey,
    pub(in crate::canonical_scene::store) output_dimension: baozi_operation::StoreDimensionKey,
    pub(in crate::canonical_scene::store) evidence: super::edit::transaction::SceneEditEvidence,
}

/// Runs the actual finite space transaction and returns its independent published owners.
pub(in crate::canonical_scene::store) fn publish_space_edit_for_test(
    input: &crate::ValidatedScene,
    target: crate::space_conversion::TargetSpace,
    assumptions: Option<crate::space_conversion::TargetSpace>,
) -> SceneSpaceEditTestParts {
    use std::num::{NonZeroU32, NonZeroU64};

    use baozi_operation::__retained_store_integration::authority::{
        FiniteRetainedStoreStartPlan, FiniteStoreEntry, FiniteStoreInvocationRoot,
        FiniteStoreLedgerPlan, RetainedStoreSharePlan, RetainedStoreWriterPlan,
    };
    use baozi_operation::{
        DimensionPolicy, RetainedStoreBatchLimits, RetainedStoreBlockTablePlan,
        RetainedStoreFailureTerminalWorkPlan, StoreDimensionSemanticId, StoreFallbackEnvelope,
        StoreKeyDomain, StorePhaseSemanticId, StoreSemanticCatalogId,
    };

    use super::edit::transaction::{
        FiniteSceneEditPublication, SceneEditTransaction, build_finite_scene_edit,
        publish_finite_scene_edit, resolve_scene_space_conversion,
    };

    let catalog = StoreSemanticCatalogId::new(*b"baozi-core-edits", NonZeroU32::MIN);
    let domain = StoreKeyDomain::try_new(catalog).expect("finite edit key domain");
    let dimensions = [1, 2, 3, 4, 5, 6].map(|local| {
        domain
            .try_admit_dimension(StoreDimensionSemanticId::new(
                catalog,
                NonZeroU64::new(local).unwrap(),
            ))
            .expect("finite edit dimension")
    });
    let phases = [1, 2, 3].map(|local| {
        domain
            .try_admit_phase(StorePhaseSemanticId::new(
                catalog,
                NonZeroU64::new(local).unwrap(),
            ))
            .expect("finite edit phase")
    });
    let members = SceneEditTransaction::max_evidence_members();
    let requirement = RetainedStoreFailureTerminalWorkPlan::requirement_for_evidence_work(
        members,
        SceneEditTransaction::failure_field_work(),
        SceneEditTransaction::failure_field_work(),
    )
    .expect("finite edit terminal requirement");
    const WORK_PER_DIMENSION: u64 = 1 << 50;
    const LIVE_BYTES: u64 = 1 << 40;
    let failure = RetainedStoreFailureTerminalWorkPlan::with_evidence_work(
        dimensions[5],
        members,
        SceneEditTransaction::failure_field_work(),
        SceneEditTransaction::failure_field_work(),
        5 * WORK_PER_DIMENSION + requirement.attempted_work_limit(),
        5 * WORK_PER_DIMENSION + requirement.consumed_work_limit(),
    )
    .expect("finite edit terminal reserve");
    let mut policies = dimensions.map(|dimension| {
        (
            dimension,
            DimensionPolicy::reservable_bytes(
                WORK_PER_DIMENSION,
                WORK_PER_DIMENSION,
                u64::MAX,
                LIVE_BYTES,
            )
            .with_published_outcome_evidence_limit(u64::MAX),
        )
    });
    policies[5].1 = requirement.dimension_policy();
    let ledger = FiniteStoreLedgerPlan::try_new(domain, LIVE_BYTES, LIVE_BYTES, policies, phases)
        .expect("finite edit ledger plan");
    let writer = RetainedStoreWriterPlan::new(
        phases[2],
        dimensions[1],
        dimensions[2],
        RetainedStoreBatchLimits::new(8, 4).unwrap(),
    );
    let start = FiniteRetainedStoreStartPlan::new(
        writer,
        RetainedStoreSharePlan::new(dimensions[0], dimensions[0]),
        StoreFallbackEnvelope::new(0x5343_1201),
        dimensions[4],
        1,
        failure,
    );
    let policy = StoreOutputPolicy {
        phase: phases[2],
        work_dimension: dimensions[0],
        scratch_dimension: dimensions[1],
        retained_dimension: dimensions[2],
        output_dimension: dimensions[3],
        evidence_dimension: dimensions[4],
        semantic_bytes_dimension: None,
    };
    let mut root = FiniteStoreInvocationRoot::<
        super::super::SceneConstructionOwner,
        SceneConstructionPhase,
        SceneConstructionUnit,
    >::new();
    let mut entry = FiniteStoreEntry::new(input.as_node_scene().account());
    let operation = root
        .bind_output(&mut entry, OperationControl::default(), ledger, start)
        .expect("finite space edit startup")
        .attach()
        .expect("finite space edit attachment");
    let evidence = RetainedStoreBlockTablePlan::new(writer, members, members)
        .expect("finite space evidence plan");
    let mut assembly = operation
        .try_output_assembly(policy, Some(evidence))
        .expect("finite space publication assembly");
    let resolved = resolve_scene_space_conversion(input, target, assumptions)
        .expect("finite space source resolution");
    assert!(
        !resolved.is_unchanged(),
        "the fixture must request a real space edit"
    );
    let candidate = build_finite_scene_edit(
        SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
        &mut assembly,
        policy,
    )
    .expect("finite space materialization and central validation");
    let FiniteSceneEditPublication::Success(published) =
        publish_finite_scene_edit(candidate, assembly, final_progress())
            .expect("finite space publication")
    else {
        panic!("valid finite space fixture must publish its actual Scene")
    };
    let (scene, evidence, facts) = published.into_parts();
    drop(root);
    SceneSpaceEditTestParts {
        scene,
        report: SceneSpaceEditTestReport {
            facts,
            evidence,
            work_dimension: dimensions[0],
            output_dimension: dimensions[3],
        },
    }
}
