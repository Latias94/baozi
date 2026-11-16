use std::sync::OnceLock;

use crate::canonical_scene::store::production::{
    CanonicalAuthoringControl, MetadataAuthoringBatch, MetadataAuthoringEntry,
    ObservedResourceAuthoring, ProfileAuthoringBatch, ProfileAuthoringFailure,
    ProfileAuthoringLimit, ProfileAuthoringSemanticError, ProfileOwner, ProfileOwnerCatalog,
    ProfileOwnerCounts, ProfileOwnerLayout, ResourceIdentityLocalId, ResourceIdentityStability,
    SessionOpaqueReason, SourceIdentityAuthoring, StableResourceIdentityFixture,
    classify_stable_resource_identity_fixture,
};

use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::extension::{ExtensionArrayRef, ExtensionValueRef};
use crate::math::Vec3;
use crate::namespaced::NamespacedName;
use crate::provenance::{ContentDigest, ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::{FormatId, SceneValidationLimits};

use super::cadence::{CancelAfterPoll, finish_cancelled};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("profile measurement interrupted")]
struct Interrupted;

#[derive(Default)]
struct MeasureControl {
    completed: u64,
    polls: u64,
    deny_before: Option<u64>,
    cancel_on_poll: Option<u64>,
}

impl CanonicalAuthoringControl for MeasureControl {
    type Error = Interrupted;
    type Reservation = ();

    fn poll(&mut self) -> Result<(), Self::Error> {
        self.polls += 1;
        if self.cancel_on_poll == Some(self.polls) {
            Err(Interrupted)
        } else {
            Ok(())
        }
    }

    fn run_unit<R>(&mut self, mut action: impl FnMut() -> R) -> Result<R, Self::Error> {
        if self.deny_before == Some(self.completed) {
            return Err(Interrupted);
        }
        let result = action();
        self.completed += 1;
        Ok(result)
    }

    fn reserve_scratch(&mut self, _: u64) -> Result<(), Self::Error> {
        panic!("descriptor measurement must not reserve scratch")
    }

    fn validate_scratch(&mut self, _: &()) -> Result<(), Self::Error> {
        panic!("descriptor measurement has no scratch reservation")
    }

    fn resize_scratch(&mut self, _: &mut (), _: u64) -> Result<(), Self::Error> {
        panic!("descriptor measurement must not resize scratch")
    }
}

const COUNTS: ProfileOwnerCounts = ProfileOwnerCounts {
    nodes: 0,
    cameras: 0,
    lights: 0,
    images: 0,
    samplers: 0,
    textures: 0,
    texture_bindings: 0,
    materials: 0,
    logical_meshes: 0,
    primitives: 0,

    mesh_instances: 0,
    skins: 0,
    morph_definitions: 0,
    morph_deltas: 0,
    animation_clips: 0,
    animation_channels: 0,
};

struct Vocabulary {
    resource: ResourceIdentity,
    format: FormatId,
    locator: SourceObjectLocator,
    key: NamespacedName,
}

fn vocabulary() -> &'static Vocabulary {
    static VALUES: OnceLock<Vocabulary> = OnceLock::new();
    VALUES.get_or_init(|| Vocabulary {
        resource: ResourceIdentity::new("fixtures/profile/model.glb").unwrap(),
        format: FormatId::new("org.baozi.gltf").unwrap(),
        locator: SourceObjectLocator::indexed(SourceObjectKind::Document, u64::MAX),
        key: NamespacedName::new("test:value").unwrap(),
    })
}

#[test]
fn completed_profile_semantic_error_precedes_unobserved_cancellation() {
    use baozi_operation::OperationControl;

    use crate::canonical_scene::store::construction::node_scene::{
        NodeSceneConstructionRejection, SceneConstructionRejection,
    };
    use crate::canonical_scene::store::production::control::ScopedAuthoringControl;
    use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
        Dimension, fixture_operation_with_control,
    };

    with_input(|_, owners| {
        let vocabulary = vocabulary();
        // One collection descriptor and 255 entries put the rejection on completed action 256.
        let mut entries = vec![
            MetadataAuthoringEntry::new(
                ProfileOwner::Scene,
                &vocabulary.key,
                ExtensionValueRef::String("x"),
            );
            255
        ];
        entries[254] = MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &vocabulary.key,
            ExtensionValueRef::String("xx"),
        );
        let input = ProfileAuthoringBatch::new(&[], &[], MetadataAuthoringBatch::new(&entries));
        let signal = CancelAfterPoll::new();
        let mut operation = fixture_operation_with_control(
            OperationControl::default().with_cancellation(signal.clone()),
        );
        let mut consumed = 0;
        let rejection = operation
            .with_output_execution::<(), SceneConstructionRejection<Dimension>>(|execution| {
                signal.arm_after_polls(1);
                let result = ProfileConstruction::measure(
                    input,
                    owners,
                    SceneValidationLimits::default().with_max_metadata_string_bytes(1),
                    &mut ScopedAuthoringControl::new(execution),
                );
                assert!(matches!(
                    &result,
                    Err(ProfileAuthoringFailure::Semantic(
                        ProfileAuthoringSemanticError::LimitExceeded {
                            limit: ProfileAuthoringLimit::MetadataStringBytes,
                            actual: 2,
                            maximum: 1,
                        }
                    ))
                ));
                consumed = execution.consumed_work().unwrap();
                result
                    .map(drop)
                    .map_err(NodeSceneConstructionRejection::ProfileAuthoring)
                    .map_err(Into::into)
            })
            .unwrap_err();
        assert_eq!(consumed, 256);
        assert!(signal.is_requested());
        assert!(rejection.control_cause().is_none());
        assert!(rejection.scene_validation_error().is_some());
        finish_cancelled(operation, rejection.stable_code(), 256);
    });
}

fn with_input<R>(body: impl FnOnce(ProfileAuthoringBatch<'_>, ProfileOwnerCatalog<'_>) -> R) -> R {
    let vocabulary = vocabulary();
    let resources = [ObservedResourceAuthoring::session_opaque(
        &vocabulary.resource,
        SessionOpaqueReason::CallerLabel,
    )];
    let sources = [SourceIdentityAuthoring::new(
        ResourceIdentityLocalId::new(0),
        &vocabulary.format,
        &vocabulary.locator,
    )
    .with_content_digest(ContentDigest::sha256([7; 32]))];
    let entries = [MetadataAuthoringEntry::new(
        ProfileOwner::Scene,
        &vocabulary.key,
        ExtensionValueRef::String("profile 世界"),
    )];
    let geometry =
        crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtures::new()
            .finish(
            crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtureData {
                logical_meshes: Vec::new(),
                primitives: Vec::new(),
                mesh_instances: Vec::new(),
                names: Vec::new(),
            },
        );
    body(
        ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::new(&entries)),
        ProfileOwnerCatalog::new(&[], &geometry, ProfileOwnerLayout::try_new(COUNTS).unwrap()),
    )
}

#[test]
fn stable_resource_identity_requires_fixture_authority_and_binds_exact_identity() {
    let evidence =
        classify_stable_resource_identity_fixture(StableResourceIdentityFixture::ProfileModelV1);
    let observed = ObservedResourceAuthoring::stable(evidence);
    assert_eq!(
        observed.identity().as_str(),
        "fixtures/profile/stable-model.glb"
    );
    match observed.stability() {
        ResourceIdentityStability::Stable {
            owner,
            schema,
            version,
        } => {
            assert_eq!(owner.as_str(), "baozi-tests:profile-authority");
            assert_eq!(schema.as_str(), "baozi-tests:profile-resource");
            assert_eq!(version.get(), 1);
        }
        ResourceIdentityStability::SessionOpaque(reason) => {
            panic!("lost stable authority: {reason:?}")
        }
    }
}

#[test]
fn profile_measurement_accepts_exact_limits_and_rejects_each_one_short_without_retention() {
    with_input(|input, owners| {
        let mut control = MeasureControl::default();
        let baseline = ProfileConstruction::measure(
            input,
            owners,
            SceneValidationLimits::default(),
            &mut control,
        )
        .expect("the actual input descriptors are representable");
        let entities = baseline.entity_count();
        let edges = baseline.edge_count();
        let references = baseline.reference_count();
        let cells = baseline.payload_cell_count();
        let bytes = baseline.canonical_bytes();
        let scratch = baseline.scratch_bytes();
        assert!(
            [entities, edges, references, cells, bytes]
                .into_iter()
                .all(|n| n > 0)
        );
        let exact = SceneValidationLimits::default()
            .with_max_entities(entities)
            .with_max_edges(edges)
            .with_max_references(references)
            .with_max_payload_cells(cells)
            .with_max_canonical_bytes(bytes)
            .with_max_scratch_bytes(scratch);
        ProfileConstruction::measure(input, owners, exact, &mut MeasureControl::default())
            .expect("every exact descriptor limit is inclusive");
        for (limits, expected, count) in [
            (
                exact.with_max_entities(entities - 1),
                ProfileAuthoringLimit::Entities,
                entities,
            ),
            (
                exact.with_max_edges(edges - 1),
                ProfileAuthoringLimit::Edges,
                edges,
            ),
            (
                exact.with_max_references(references - 1),
                ProfileAuthoringLimit::References,
                references,
            ),
            (
                exact.with_max_payload_cells(cells - 1),
                ProfileAuthoringLimit::PayloadCells,
                cells,
            ),
            (
                exact.with_max_canonical_bytes(bytes - 1),
                ProfileAuthoringLimit::CanonicalBytes,
                bytes,
            ),
        ] {
            assert!(matches!(
                ProfileConstruction::measure(input, owners, limits, &mut MeasureControl::default()),
                Err(ProfileAuthoringFailure::Semantic(ProfileAuthoringSemanticError::LimitExceeded { limit, actual, maximum }))
                    if limit == expected && actual == count && maximum == count - 1
            ));
        }
    });
}

#[test]
fn measurement_is_allocation_free_and_payload_cardinality_does_not_walk_values() {
    with_input(|input, owners| {
        let values = [Vec3::new(1.0, 2.0, 3.0); 1024];
        let small = [MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &vocabulary().key,
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&values[..1])),
        )];
        let large = [MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &vocabulary().key,
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&values)),
        )];
        let mut small_control = MeasureControl::default();
        let small = ProfileConstruction::measure(
            input.with_metadata(MetadataAuthoringBatch::new(&small)),
            owners,
            SceneValidationLimits::default(),
            &mut small_control,
        )
        .unwrap();
        let mut large_control = MeasureControl::default();
        let mut measured = None;
        let allocation = allocation_counter::measure(|| {
            measured = Some(
                ProfileConstruction::measure(
                    input.with_metadata(MetadataAuthoringBatch::new(&large)),
                    owners,
                    SceneValidationLimits::default(),
                    &mut large_control,
                )
                .unwrap(),
            );
        });
        let large = measured.unwrap();
        assert_eq!(allocation.count_total, 0);
        assert_eq!(
            large_control.completed, small_control.completed,
            "descriptor measurement must not visit each dense scalar"
        );
        assert_eq!(
            large.payload_cell_count() - small.payload_cell_count(),
            1023 * 3
        );
        assert_eq!(
            large.canonical_bytes() - small.canonical_bytes(),
            1023 * 3 * 4
        );
        assert!(
            large.metadata_plan().work().unwrap() > small.metadata_plan().work().unwrap(),
            "the consuming writer must still admit the actual dense copy and finite checks"
        );
    });
}

#[test]
fn inline_digests_and_wide_locator_values_are_charged_once() {
    with_input(|input, owners| {
        let source = input.source_identities()[0];
        let without_digest = [SourceIdentityAuthoring::new(
            source.resource(),
            &vocabulary().format,
            &vocabulary().locator,
        )];
        let source_profile = input;
        let without = ProfileConstruction::measure(
            ProfileAuthoringBatch::new(
                source_profile.resources(),
                &without_digest,
                input.metadata(),
            ),
            owners,
            SceneValidationLimits::default(),
            &mut MeasureControl::default(),
        )
        .unwrap();
        let with = ProfileConstruction::measure(
            input,
            owners,
            SceneValidationLimits::default(),
            &mut MeasureControl::default(),
        )
        .unwrap();
        assert_eq!(
            with.canonical_bytes(),
            without.canonical_bytes(),
            "an inline optional digest has no second payload allocation"
        );
    });
}

#[test]
fn descriptor_measurement_preserves_admitted_prefix_and_cancellation() {
    with_input(|input, owners| {
        let mut baseline_control = MeasureControl::default();
        ProfileConstruction::measure(
            input,
            owners,
            SceneValidationLimits::default(),
            &mut baseline_control,
        )
        .unwrap();
        assert!(baseline_control.completed > 0);
        for denied in [
            0,
            baseline_control.completed / 2,
            baseline_control.completed - 1,
        ] {
            let mut control = MeasureControl {
                deny_before: Some(denied),
                ..MeasureControl::default()
            };
            assert!(matches!(
                ProfileConstruction::measure(
                    input,
                    owners,
                    SceneValidationLimits::default(),
                    &mut control
                ),
                Err(ProfileAuthoringFailure::Control(Interrupted))
            ));
            assert_eq!(
                control.completed, denied,
                "a denied descriptor action must not complete"
            );
        }
        let mut cancelled = MeasureControl {
            cancel_on_poll: Some(1),
            ..MeasureControl::default()
        };
        assert!(matches!(
            ProfileConstruction::measure(
                input,
                owners,
                SceneValidationLimits::default(),
                &mut cancelled
            ),
            Err(ProfileAuthoringFailure::Control(Interrupted))
        ));
        assert_eq!(cancelled.completed, 0);
    });
}

#[test]
fn metadata_limits_are_inclusive_and_reject_the_original_descriptor() {
    with_input(|input, owners| {
        let entry = input.metadata().entries()[0];
        let key_bytes = entry.key().as_str().len();
        let ExtensionValueRef::String(value) = entry.value() else {
            unreachable!()
        };
        let string_bytes = value.len();
        let payload_bytes = (key_bytes + string_bytes) as u64;
        let exact = SceneValidationLimits::default()
            .with_max_metadata_entries(1)
            .with_max_metadata_key_bytes(key_bytes)
            .with_max_metadata_string_bytes(string_bytes)
            .with_max_metadata_bytes(payload_bytes);
        ProfileConstruction::measure(input, owners, exact, &mut MeasureControl::default()).unwrap();
        for (limits, expected_limit, expected_actual) in [
            (
                exact.with_max_metadata_entries(0),
                ProfileAuthoringLimit::MetadataEntries,
                1,
            ),
            (
                exact.with_max_metadata_key_bytes(key_bytes - 1),
                ProfileAuthoringLimit::MetadataKeyBytes,
                key_bytes as u64,
            ),
            (
                exact.with_max_metadata_string_bytes(string_bytes - 1),
                ProfileAuthoringLimit::MetadataStringBytes,
                string_bytes as u64,
            ),
            (
                exact.with_max_metadata_bytes(payload_bytes - 1),
                ProfileAuthoringLimit::MetadataBytes,
                payload_bytes,
            ),
        ] {
            assert!(
                matches!(ProfileConstruction::measure(input, owners, limits, &mut MeasureControl::default()),
                Err(ProfileAuthoringFailure::Semantic(ProfileAuthoringSemanticError::LimitExceeded { limit, actual, maximum }))
                    if limit == expected_limit && actual == expected_actual && maximum == expected_actual - 1)
            );
        }
    });
}

#[test]
fn sparse_profile_does_not_allocate_for_unannotated_owner_domains() {
    let layout = ProfileOwnerLayout::try_new(ProfileOwnerCounts {
        nodes: u32::MAX,
        ..COUNTS
    })
    .unwrap();
    let geometry =
        crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtures::new()
            .finish(
            crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtureData {
                logical_meshes: Vec::new(),
                primitives: Vec::new(),
                mesh_instances: Vec::new(),
                names: Vec::new(),
            },
        );
    let mut result = None;
    let allocation = allocation_counter::measure(|| {
        result = Some(
            ProfileConstruction::measure(
                ProfileAuthoringBatch::empty(),
                ProfileOwnerCatalog::new(&[], &geometry, layout),
                SceneValidationLimits::default().with_max_scratch_bytes(0),
                &mut MeasureControl::default(),
            )
            .unwrap(),
        );
    });
    assert_eq!(allocation.count_total, 0);
    let plan = result.unwrap();
    assert_eq!(plan.scratch_bytes(), 0);
    assert_eq!(plan.entity_count(), 0);
    assert!(
        plan.state_plan()
            .capacities()
            .iter()
            .all(|plan| plan.desired_capacity() == 0)
    );
}
