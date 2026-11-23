//! Actual profile facts, malformed input, metadata precision and storage lifetime.
use super::*;
use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit,
};
use crate::canonical_scene::store::production::*;
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::canonical_scene::store::typed_storage::profile::{
    ProfileStorage, StoredMetadataValue, StoredResourceStability,
};
use crate::extension::{ExtensionArrayRef, ExtensionMediaType, ExtensionValueRef};
use crate::math::{Color, Mat4, Vec2, Vec3, Vec4};
use crate::provenance::{ContentDigest, ResourceIdentity, SourceDisplayName, SourceObjectLocator};
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, StoreBuiltOutput, StoreExecutionPolicy,
};
use baozi_operation::{
    CancellationSignal, DimensionPolicy, FinalProgress, LedgerLimits, OperationControl,
    StoreRuntimeError,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn with_input<R>(body: impl FnOnce(ProfileAuthoringBatch<'_>) -> R) -> R {
    let identity = ResourceIdentity::new("fixtures/profile/model.glb").unwrap();
    let resources = [ObservedResourceAuthoring::session_opaque(
        &identity,
        SessionOpaqueReason::CallerLabel,
    )];
    let format = FormatId::new("org.baozi.gltf").unwrap();
    let locator = SourceObjectLocator::indexed(SourceObjectKind::Document, u64::MAX);
    let display = SourceDisplayName::new("profile fixture").unwrap();
    let sources =
        [
            SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, &locator)
                .with_display_name(&display)
                .with_content_digest(ContentDigest::sha256([7; 32])),
        ];
    let origins = [SourceOriginAuthoring::new(
        ProfileOwner::Node(NodeLocalId::new(0)),
        SourceIdentityLocalId::new(0),
    )];
    body(
        ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::empty())
            .with_source_origins(&origins),
    )
}

fn with_source_inventory<R>(body: impl FnOnce(ProfileAuthoringBatch<'_>) -> R) -> R {
    with_input(|input| {
        let original = input.source_identities()[0];
        let locators = [
            SourceObjectLocator::indexed(SourceObjectKind::BufferView, 4),
            SourceObjectLocator::indexed(SourceObjectKind::Accessor, 7),
        ];
        let sources = [
            original,
            SourceIdentityAuthoring::new(original.resource(), original.format(), &locators[0]),
            SourceIdentityAuthoring::new(original.resource(), original.format(), &locators[1]),
        ];
        body(
            ProfileAuthoringBatch::new(input.resources(), &sources, input.metadata())
                .with_source_origins(input.source_origins()),
        )
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Dimension {
    Work,
    Scratch,
    Retained,
}

type Operation = DirectStoreOperation<
    SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
    Dimension,
>;
type RuntimeError = StoreRuntimeError<Dimension>;
type Rejection = NodeSceneConstructionRejection<RuntimeError>;

fn operation(
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
    work: u64,
) -> Operation {
    let limits = LedgerLimits::new(
        u64::MAX,
        &[
            (Dimension::Work, DimensionPolicy::counter(work, work)),
            (
                Dimension::Scratch,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
            ),
            (
                Dimension::Retained,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
            ),
        ],
    )
    .unwrap();
    DirectStoreOperation::try_new(
        control,
        limits,
        StoreExecutionPolicy {
            work_dimension: Dimension::Work as usize,
            scratch_dimension: Dimension::Scratch as usize,
            retained_dimension: Dimension::Retained as usize,
            semantic_bytes_dimension: None,
        },
    )
    .unwrap()
}

fn counts(nodes: usize) -> ProfileOwnerCounts {
    ProfileOwnerCounts {
        nodes,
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
    }
}

fn retain(
    operation: &mut Operation,
    input: ProfileAuthoringBatch<'_>,
    authored_node_count: usize,
    limits: SceneValidationLimits,
) -> Result<StoreBuiltOutput<ProfileStorage>, Rejection> {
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
    operation
        .with_output_execution(|execution| {
            let construction = match ProfileConstruction::measure(
                input,
                ProfileOwnerCatalog::new(&geometry, counts(authored_node_count)),
                limits,
                execution,
            ) {
                Ok(construction) => construction,
                Err(error) => return Ok(Err(Rejection::ProfileAuthoring(error))),
            };
            Ok::<_, RuntimeError>(
                execution.with_output_storage(|storage| {
                    crate::canonical_scene::store::construction::node_scene::profile::retain_profile(
                        storage,
                        construction,
                    )
                })
                .map_err(|rejection| rejection.into_inner()),
            )
        })
        .map_err(Rejection::Materialization)?
}

fn finish_profile(
    mut operation: Operation,
    profile: StoreBuiltOutput<ProfileStorage>,
) -> ProfileStorage {
    let origin = operation
        .with_output_execution::<_, RuntimeError>(|execution| Ok(execution.origin()))
        .unwrap();
    let finished = operation
        .finish_output(
            Some((origin, profile)),
            None,
            FinalProgress::new(
                SceneConstructionPhase::Validation,
                SceneConstructionUnit::WorkUnits,
                1,
            ),
            || Ok(()),
        )
        .unwrap();
    finished
        .output
        .expect("valid profile storage publishes")
        .0
        .into_inner()
}

fn with_retained<R>(
    input: ProfileAuthoringBatch<'_>,
    authored_node_count: usize,
    body: impl FnOnce(&ProfileStorage) -> R,
) -> R {
    let mut operation = operation(OperationControl::default(), u64::MAX);
    let storage = retain(
        &mut operation,
        input,
        authored_node_count,
        SceneValidationLimits::default(),
    )
    .expect("the real profile writer must accept the fixture");
    let storage = finish_profile(operation, storage);
    body(&storage)
}

fn rejection(
    input: ProfileAuthoringBatch<'_>,
    authored_node_count: usize,
    limits: SceneValidationLimits,
) -> ProfileAuthoringSemanticError {
    let mut operation = operation(OperationControl::default(), u64::MAX);
    let error = match retain(&mut operation, input, authored_node_count, limits) {
        Err(Rejection::ProfileAuthoring(ProfileAuthoringFailure::Semantic(error))) => error,
        Err(error) => panic!("expected original profile semantic rejection: {error:?}"),
        Ok(storage) => {
            drop(storage);
            panic!("invalid authored profile was retained")
        }
    };
    drop(operation);

    error
}

#[test]
fn stable_resource_authority_survives_the_actual_writer() {
    with_input(|input| {
        let resources = [ObservedResourceAuthoring::stable(
            classify_stable_resource_identity_fixture(
                StableResourceIdentityFixture::ProfileModelV1,
            ),
        )];
        assert!(matches!(
            resources[0].stability(),
            ResourceIdentityStability::Stable { .. }
        ));
        let lineage = input;
        let input =
            ProfileAuthoringBatch::new(&resources, lineage.source_identities(), input.metadata());
        with_retained(input, 1, |profile| {
            let lineage = &profile.sources;
            assert_eq!(
                lineage.resources[0].identity.get_str(&lineage.text),
                Some("fixtures/profile/stable-model.glb")
            );
            let StoredResourceStability::Stable {
                owner,
                schema,
                version,
            } = lineage.resources[0].stability
            else {
                panic!("lost stable authority")
            };
            assert_eq!(
                owner.get_str(&lineage.text).unwrap(),
                "baozi-tests:profile-authority"
            );
            assert_eq!(
                schema.get_str(&lineage.text).unwrap(),
                "baozi-tests:profile-resource"
            );
            assert_eq!(version.get(), 1);
        });
    });
}

#[test]
fn interleaved_entity_and_source_metadata_keep_independent_ordered_buckets_and_values() {
    with_input(|input| {
        let a = NamespacedName::new("test:a").unwrap();
        let z = NamespacedName::new("test:z").unwrap();
        let entries = [
            MetadataAuthoringEntry::for_source(
                SourceIdentityLocalId::new(0),
                &a,
                ExtensionValueRef::String("source-a"),
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Node(NodeLocalId::new(0)),
                &a,
                ExtensionValueRef::String("node-a"),
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Scene,
                &a,
                ExtensionValueRef::String("scene-a"),
            ),
            MetadataAuthoringEntry::for_source(
                SourceIdentityLocalId::new(0),
                &z,
                ExtensionValueRef::String("source-z"),
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Scene,
                &z,
                ExtensionValueRef::String("scene-z"),
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Node(NodeLocalId::new(0)),
                &z,
                ExtensionValueRef::String("node-z"),
            ),
        ];
        with_retained(
            input.with_metadata(MetadataAuthoringBatch::new(&entries)),
            1,
            |profile| {
                let state = &profile.state;
                let payload = &profile.metadata;
                let actual: Vec<_> = state
                    .metadata_entries
                    .iter()
                    .map(|entry| {
                        let StoredMetadataValue::String(value) = entry.value else {
                            panic!("string tag changed")
                        };
                        (
                            entry.owner,
                            entry.key.get_str(&payload.text).unwrap(),
                            value.get_str(&payload.text).unwrap(),
                        )
                    })
                    .collect();
                assert_eq!(
                    actual,
                    [
                        (
                            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                            "test:a",
                            "scene-a"
                        ),
                        (
                            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                            "test:z",
                            "scene-z"
                        ),
                        (
                            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(1)),
                            "test:a",
                            "node-a"
                        ),
                        (
                            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(1)),
                            "test:z",
                            "node-z"
                        ),
                        (
                            CanonicalMetadataOwner::SourceObject(0),
                            "test:a",
                            "source-a"
                        ),
                        (
                            CanonicalMetadataOwner::SourceObject(0),
                            "test:z",
                            "source-z"
                        ),
                    ]
                );
                assert_eq!(state.source_origins.len(), 1);
                assert!(
                    state.metadata_entries[1].key.0.start()
                        > state.metadata_entries[2].key.0.start(),
                    "the fixture must exercise canonical descriptors over nonmonotone physical pools"
                );
            },
        );
        for (bad_entry, expected) in [
            (
                MetadataAuthoringEntry::for_source(
                    SourceIdentityLocalId::new(0),
                    &a,
                    ExtensionValueRef::Bool(true),
                ),
                "source-duplicate",
            ),
            (
                MetadataAuthoringEntry::for_source(
                    SourceIdentityLocalId::new(1),
                    &a,
                    ExtensionValueRef::Bool(true),
                ),
                "source-bounds",
            ),
            (
                MetadataAuthoringEntry::new(
                    ProfileOwner::Node(NodeLocalId::new(1)),
                    &a,
                    ExtensionValueRef::Bool(true),
                ),
                "entity-bounds",
            ),
        ] {
            let entries = [entries[0], entries[2], entries[1], bad_entry];
            let error = rejection(
                input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                1,
                SceneValidationLimits::default(),
            );
            match (expected, error) {
                (
                    "source-duplicate",
                    ProfileAuthoringSemanticError::DuplicateMetadataKey {
                        first: 0,
                        duplicate: 3,
                    },
                )
                | (
                    "source-bounds",
                    ProfileAuthoringSemanticError::MetadataSourceOutOfRange {
                        entry: 3,
                        source_index: 1,
                        source_count: 1,
                    },
                ) => {}
                (
                    "entity-bounds",
                    ProfileAuthoringSemanticError::OwnerOutOfRange {
                        owner: ProfileOwner::Node(local),
                    },
                ) if local == NodeLocalId::new(1) => {}
                pair => panic!("lost original interleaved metadata coordinates: {pair:?}"),
            }
        }
        for owner in [None, Some(ProfileOwner::Scene)] {
            let (first, last) = match owner {
                Some(owner) => (
                    MetadataAuthoringEntry::new(owner, &z, ExtensionValueRef::U64(1)),
                    MetadataAuthoringEntry::new(owner, &a, ExtensionValueRef::U64(2)),
                ),
                None => (
                    MetadataAuthoringEntry::for_source(
                        SourceIdentityLocalId::new(0),
                        &z,
                        ExtensionValueRef::U64(1),
                    ),
                    MetadataAuthoringEntry::for_source(
                        SourceIdentityLocalId::new(0),
                        &a,
                        ExtensionValueRef::U64(2),
                    ),
                ),
            };
            let entries = [
                first,
                MetadataAuthoringEntry::new(
                    ProfileOwner::SyntheticRoot,
                    &a,
                    ExtensionValueRef::Bool(true),
                ),
                last,
            ];
            let error = rejection(
                input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                1,
                SceneValidationLimits::default(),
            );
            assert!(
                matches!(error, ProfileAuthoringSemanticError::MetadataKeyOrder { previous: 0, entry: 2, owner: actual }
                if actual == owner.map_or(CanonicalMetadataOwner::SourceObject(0), |_| CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene)))
            );
        }
        let duplicate = [entries[1], entries[2], entries[0], entries[2], entries[3]];
        assert!(matches!(
            rejection(
                input.with_metadata(MetadataAuthoringBatch::new(&duplicate)),
                1,
                SceneValidationLimits::default()
            ),
            ProfileAuthoringSemanticError::DuplicateMetadataKey {
                first: 1,
                duplicate: 3
            }
        ));
    });
}

#[test]
fn ordered_duplicate_metadata_keeps_its_ordinals_at_the_valid_work_budget() {
    with_input(|input| {
        let keys: Vec<_> = (0..4096)
            .map(|index| NamespacedName::new(format!("test:key-{index:04}")).unwrap())
            .collect();
        let entry = |key| {
            MetadataAuthoringEntry::new(ProfileOwner::Scene, key, ExtensionValueRef::Bool(true))
        };
        let mut entries: Vec<_> = keys.iter().map(entry).collect();
        let limits = SceneValidationLimits::default();
        let mut valid = operation(OperationControl::default(), u64::MAX);
        let storage = retain(
            &mut valid,
            input.with_metadata(MetadataAuthoringBatch::new(&entries)),
            1,
            limits,
        )
        .unwrap();
        drop(storage);
        let work = valid
            .with_output_execution(|execution| execution.consumed_work())
            .unwrap();

        entries[4095] = entry(&keys[4094]);
        let mut duplicate = operation(OperationControl::default(), work);
        assert!(matches!(
            retain(
                &mut duplicate,
                input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                1,
                limits,
            ),
            Err(Rejection::ProfileAuthoring(
                ProfileAuthoringFailure::Semantic(
                    ProfileAuthoringSemanticError::DuplicateMetadataKey {
                        first: 4094,
                        duplicate: 4095,
                    }
                )
            ))
        ));
    });
}

#[test]
fn every_nonfinite_metadata_shape_reports_the_original_interleaved_entry() {
    with_input(|input| {
        let a = NamespacedName::new("test:a").unwrap();
        let z = NamespacedName::new("test:z").unwrap();
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let v2 = [Vec2::new(1.0, invalid)];
            let v3 = [Vec3::new(1.0, invalid, 3.0)];
            let v4 = [Vec4::new(1.0, 2.0, invalid, 4.0)];
            let colors = [Color::linear_rgba(1.0, 2.0, 3.0, invalid)];
            let matrices = [Mat4 {
                cols: [[invalid, 0.0, 0.0, 0.0]; 4],
            }];
            let f64s = [f64::from(invalid)];
            for value in [
                ExtensionValueRef::F64(f64::from(invalid)),
                ExtensionValueRef::Vec2(v2[0]),
                ExtensionValueRef::Vec3(v3[0]),
                ExtensionValueRef::Vec4(v4[0]),
                ExtensionValueRef::Color(colors[0]),
                ExtensionValueRef::Mat4(matrices[0]),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&f64s)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec2(&v2)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&v3)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec4(&v4)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Color(&colors)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Mat4(&matrices)),
            ] {
                let entries = [
                    MetadataAuthoringEntry::new(
                        ProfileOwner::Scene,
                        &a,
                        ExtensionValueRef::Bool(true),
                    ),
                    MetadataAuthoringEntry::for_source(
                        SourceIdentityLocalId::new(0),
                        &a,
                        ExtensionValueRef::U64(1),
                    ),
                    MetadataAuthoringEntry::new(
                        ProfileOwner::Node(NodeLocalId::new(0)),
                        &a,
                        ExtensionValueRef::I64(-1),
                    ),
                    MetadataAuthoringEntry::new(ProfileOwner::Scene, &z, value),
                ];
                assert!(matches!(
                    rejection(
                        input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                        1,
                        SceneValidationLimits::default()
                    ),
                    ProfileAuthoringSemanticError::MetadataNonFinite { entry: 3 }
                ));
            }
        }
    });
}

#[test]
fn retained_profile_outlives_source_storage_and_releases_in_both_drop_orders() {
    for storage_first in [false, true] {
        let mut operation = operation(OperationControl::default(), u64::MAX);

        let profile = with_source_inventory(|input| {
            let key = NamespacedName::new("test:owned").unwrap();
            let value = String::from("retained 世界 😀");
            let entries = [MetadataAuthoringEntry::new(
                ProfileOwner::Scene,
                &key,
                ExtensionValueRef::String(&value),
            )];
            retain(
                &mut operation,
                input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                1,
                SceneValidationLimits::default(),
            )
            .unwrap()
        });

        let inspect = |profile: &ProfileStorage| {
            let lineage = &profile.sources;

            assert_eq!(
                lineage.resources[0].identity.get_str(&lineage.text),
                Some("fixtures/profile/model.glb")
            );
            let entry = profile.state.metadata_entries[0];
            assert_eq!(
                entry.key.get_str(&profile.metadata.text),
                Some("test:owned")
            );
            let StoredMetadataValue::String(range) = entry.value else {
                panic!("string tag changed")
            };
            assert_eq!(
                range.get_str(&profile.metadata.text),
                Some("retained 世界 😀")
            );
        };
        inspect(profile.as_ref());
        if storage_first {
            drop(profile);

            drop(operation);
        } else {
            let profile = finish_profile(operation, profile);
            inspect(&profile);
            drop(profile);
        }
    }
}

#[derive(Clone)]
struct CancelOnPoll {
    polls: Arc<AtomicUsize>,
    at: Arc<AtomicUsize>,
}

impl CancellationSignal for CancelOnPoll {
    fn is_cancelled(&self) -> bool {
        self.polls.fetch_add(1, Ordering::SeqCst) + 1 >= self.at.load(Ordering::SeqCst)
    }
}

#[test]
fn actual_normalization_initialization_is_cancellable_and_releases_partial_owners() {
    const NODES: usize = 300;
    with_source_inventory(|input| {
        let key = NamespacedName::new("test:value").unwrap();
        let values = [0.0_f64; 1024];
        let entries = [MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &key,
            ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&values)),
        )];
        let input = input.with_metadata(MetadataAuthoringBatch::new(&entries));
        let polls = Arc::new(AtomicUsize::new(0));
        let signal = CancelOnPoll {
            polls: Arc::clone(&polls),
            at: Arc::new(AtomicUsize::new(usize::MAX)),
        };
        let mut baseline = operation(
            OperationControl::default().with_cancellation(signal),
            u64::MAX,
        );
        let before_polls = polls.load(Ordering::SeqCst);
        let profile = retain(
            &mut baseline,
            input,
            NODES,
            SceneValidationLimits::default(),
        )
        .unwrap();
        let total = polls.load(Ordering::SeqCst) - before_polls;
        assert!(
            total > 2,
            "actual metadata payload writes must poll during work"
        );
        drop(profile);
        drop(baseline);

        for at in [1, total / 2, total - 1] {
            let polls = Arc::new(AtomicUsize::new(0));
            let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
            let signal = CancelOnPoll {
                polls: Arc::clone(&polls),
                at: Arc::clone(&cancel_at),
            };
            let mut cancelled = operation(
                OperationControl::default().with_cancellation(signal),
                u64::MAX,
            );

            cancel_at.store(polls.load(Ordering::SeqCst) + at, Ordering::SeqCst);
            assert!(
                matches!(
                    retain(
                        &mut cancelled,
                        input,
                        NODES,
                        SceneValidationLimits::default()
                    ),
                    Err(Rejection::ProfileAuthoring(
                        ProfileAuthoringFailure::Control(RuntimeError::Control(_))
                    )) | Err(Rejection::Materialization(RuntimeError::Control(_)))
                ),
                "the real writer must preserve cancellation at poll {at}"
            );

            drop(cancelled);
        }
    });
}

fn assert_f32_bits(actual: &[f32], expected: impl IntoIterator<Item = f32>) {
    assert_eq!(
        actual
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        expected.into_iter().map(f32::to_bits).collect::<Vec<_>>()
    );
}

fn assert_value(
    profile: &ProfileStorage,
    actual: StoredMetadataValue,
    expected: ExtensionValueRef<'_>,
) {
    let pools = &profile.metadata;
    match (actual, expected) {
        (StoredMetadataValue::Bool(range), ExtensionValueRef::Bool(value)) => {
            assert_eq!(range.get(&pools.bools), Some([u8::from(value)].as_slice()))
        }
        (StoredMetadataValue::I64(range), ExtensionValueRef::I64(value)) => {
            assert_eq!(range.get(&pools.i64s), Some([value].as_slice()))
        }
        (StoredMetadataValue::U64(range), ExtensionValueRef::U64(value)) => {
            assert_eq!(range.get(&pools.u64s), Some([value].as_slice()))
        }
        (StoredMetadataValue::F64(range), ExtensionValueRef::F64(value)) => assert_eq!(
            range.get(&pools.f64s).unwrap()[0].to_bits(),
            value.to_bits()
        ),
        (StoredMetadataValue::String(range), ExtensionValueRef::String(value)) => {
            assert_eq!(range.get_str(&pools.text), Some(value))
        }
        (
            StoredMetadataValue::Bytes {
                media_type,
                payload,
            },
            ExtensionValueRef::Bytes {
                media_type: expected_media,
                payload: expected,
            },
        ) => {
            assert_eq!(
                media_type.get_str(&pools.text),
                Some(expected_media.as_str())
            );
            assert_eq!(payload.get(&pools.bytes), Some(expected));
        }
        (StoredMetadataValue::Vec2(range), ExtensionValueRef::Vec2(v)) => {
            assert_f32_bits(range.get(&pools.f32s).unwrap(), [v.x, v.y])
        }
        (StoredMetadataValue::Vec3(range), ExtensionValueRef::Vec3(v)) => {
            assert_f32_bits(range.get(&pools.f32s).unwrap(), [v.x, v.y, v.z])
        }
        (StoredMetadataValue::Vec4(range), ExtensionValueRef::Vec4(v)) => {
            assert_f32_bits(range.get(&pools.f32s).unwrap(), [v.x, v.y, v.z, v.w])
        }
        (StoredMetadataValue::Color(range), ExtensionValueRef::Color(v)) => {
            assert_f32_bits(range.get(&pools.f32s).unwrap(), [v.r, v.g, v.b, v.a])
        }
        (StoredMetadataValue::Mat4(range), ExtensionValueRef::Mat4(v)) => assert_f32_bits(
            range.get(&pools.f32s).unwrap(),
            v.cols.into_iter().flatten(),
        ),
        (
            StoredMetadataValue::BoolArray(range),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Bool(v)),
        ) => assert_eq!(
            range.get(&pools.bools).unwrap(),
            v.iter().copied().map(u8::from).collect::<Vec<_>>()
        ),
        (
            StoredMetadataValue::I64Array(range),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::I64(v)),
        ) => assert_eq!(range.get(&pools.i64s), Some(v)),
        (
            StoredMetadataValue::U64Array(range),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::U64(v)),
        ) => assert_eq!(range.get(&pools.u64s), Some(v)),
        (
            StoredMetadataValue::F64Array(range),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(v)),
        ) => assert_eq!(
            range
                .get(&pools.f64s)
                .unwrap()
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            v.iter().map(|value| value.to_bits()).collect::<Vec<_>>()
        ),
        (
            StoredMetadataValue::Vec2Array(range),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec2(v)),
        ) => assert_f32_bits(
            range.get(&pools.f32s).unwrap(),
            v.iter().flat_map(|v| [v.x, v.y]),
        ),
        (
            StoredMetadataValue::Vec3Array(range),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(v)),
        ) => assert_f32_bits(
            range.get(&pools.f32s).unwrap(),
            v.iter().flat_map(|v| [v.x, v.y, v.z]),
        ),
        (
            StoredMetadataValue::Vec4Array(range),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec4(v)),
        ) => assert_f32_bits(
            range.get(&pools.f32s).unwrap(),
            v.iter().flat_map(|v| [v.x, v.y, v.z, v.w]),
        ),
        (
            StoredMetadataValue::ColorArray(range),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Color(v)),
        ) => assert_f32_bits(
            range.get(&pools.f32s).unwrap(),
            v.iter().flat_map(|v| [v.r, v.g, v.b, v.a]),
        ),
        (
            StoredMetadataValue::Mat4Array(range),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Mat4(v)),
        ) => assert_f32_bits(
            range.get(&pools.f32s).unwrap(),
            v.iter().flat_map(|v| v.cols.into_iter().flatten()),
        ),
        pair => panic!("metadata value tag changed: {pair:?}"),
    }
}

#[test]
fn all_twenty_metadata_tags_empty_arrays_and_exact_numeric_bits_survive_interleaved_writes() {
    with_input(|input| {
        let media = ExtensionMediaType::new("application/octet-stream").unwrap();
        let bools = [true, false, true];
        let i64s = [i64::MIN, -1, 0, i64::MAX];
        let u64s = [0, 1, u64::MAX];
        let f64s = [
            f64::from_bits(1),
            -0.0,
            f64::from_bits(0x3ff0_0000_0000_0001),
            f64::MAX,
        ];
        let v2 = [Vec2::new(-0.0, f32::from_bits(1))];
        let v3 = [Vec3::new(f32::from_bits(1), -0.0, f32::MAX)];
        let v4 = [Vec4::new(-0.0, f32::from_bits(1), -1.0, f32::MAX)];
        let colors = [Color::linear_rgba(-0.0, f32::from_bits(1), 0.5, 1.0)];
        let matrices = [Mat4 {
            cols: [[-0.0, f32::from_bits(1), f32::MAX, -1.0]; 4],
        }];
        let values = [
            ExtensionValueRef::Bool(true),
            ExtensionValueRef::I64(i64::MIN),
            ExtensionValueRef::U64(u64::MAX),
            ExtensionValueRef::F64(-0.0),
            ExtensionValueRef::String("retained 世界 😀\0"),
            ExtensionValueRef::Bytes {
                media_type: &media,
                payload: &[0, 255, 19, 128],
            },
            ExtensionValueRef::Vec2(v2[0]),
            ExtensionValueRef::Vec3(v3[0]),
            ExtensionValueRef::Vec4(v4[0]),
            ExtensionValueRef::Color(colors[0]),
            ExtensionValueRef::Mat4(matrices[0]),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Bool(&bools)),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::I64(&i64s)),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::U64(&u64s)),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&f64s)),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec2(&v2)),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&v3)),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec4(&v4)),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Color(&colors)),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Mat4(&matrices)),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Bool(&[])),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::I64(&[])),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::U64(&[])),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&[])),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec2(&[])),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&[])),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec4(&[])),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Color(&[])),
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Mat4(&[])),
        ];
        let keys: Vec<_> = (0..values.len())
            .map(|index| NamespacedName::new(format!("test:{index:02}")).unwrap())
            .collect();
        let entries: Vec<_> = keys
            .iter()
            .zip(values)
            .flat_map(|(key, value)| {
                [
                    MetadataAuthoringEntry::for_source(SourceIdentityLocalId::new(0), key, value),
                    MetadataAuthoringEntry::new(ProfileOwner::Scene, key, value),
                ]
            })
            .collect();
        with_retained(
            input.with_metadata(MetadataAuthoringBatch::new(&entries)),
            1,
            |profile| {
                let state = &profile.state;
                assert_eq!(state.metadata_entries.len(), 2 * values.len());
                for (index, entry) in state.metadata_entries.iter().enumerate() {
                    assert_eq!(
                        entry.owner,
                        if index < values.len() {
                            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene)
                        } else {
                            CanonicalMetadataOwner::SourceObject(0)
                        }
                    );
                    assert_eq!(
                        entry.key.get_str(&profile.metadata.text),
                        Some(keys[index % values.len()].as_str())
                    );
                    assert_value(profile, entry.value, values[index % values.len()]);
                }
            },
        );
    });
}

#[test]
fn actual_retention_work_accepts_exact_cost_and_stops_at_the_next_unaffordable_action() {
    with_source_inventory(|input| {
        let key = NamespacedName::new("test:budget").unwrap();
        let values = [Vec3::new(-0.0, f32::from_bits(1), 1.0); 128];
        let entries = [MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &key,
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&values)),
        )];
        let input = input.with_metadata(MetadataAuthoringBatch::new(&entries));
        let counters = |operation: &mut Operation| {
            operation
                .with_exclusive_execution(|execution| {
                    execution.work_counters(Dimension::Work as usize)
                })
                .unwrap()
        };
        let mut baseline = operation(OperationControl::default(), u64::MAX);
        let before = counters(&mut baseline);
        let profile = retain(&mut baseline, input, 1, SceneValidationLimits::default()).unwrap();
        let after = counters(&mut baseline);
        let attempted = after.0 - before.0;
        let consumed = after.1 - before.1;
        assert_eq!(
            attempted, consumed,
            "healthy profile work must report its actual completed actions"
        );
        assert!(
            consumed > 128 * 3,
            "real dense scalar copies are charged in addition to descriptors"
        );
        drop(profile);
        drop(baseline);

        for allowed in [consumed, consumed - 1, 0] {
            let mut operation = operation(OperationControl::default(), u64::MAX);
            let before = counters(&mut operation);

            operation
                .with_exclusive_execution(|execution| {
                    execution.tighten_dimension_policy(
                        Dimension::Work as usize,
                        DimensionPolicy::counter(before.0 + allowed, before.1 + allowed),
                    )
                })
                .unwrap();
            let result = retain(&mut operation, input, 1, SceneValidationLimits::default());
            if allowed == consumed {
                let profile = result.expect("the exact real operation budget must be inclusive");
                assert_eq!(counters(&mut operation).1 - before.1, consumed);
                drop(profile);
            } else {
                assert!(matches!(
                    result,
                    Err(Rejection::ProfileAuthoring(
                        ProfileAuthoringFailure::Control(RuntimeError::Ledger(_))
                    )) | Err(Rejection::Materialization(RuntimeError::Ledger(_)))
                ));
            }

            let finished = operation
                .finish_without_output(
                    None,
                    FinalProgress::new(
                        SceneConstructionPhase::Publication,
                        SceneConstructionUnit::Scene,
                        1,
                    ),
                )
                .unwrap();
            assert!(finished.output.is_none());
            if allowed == 0 {
                assert_eq!(finished.resources.attempted_work(), before.0 + 1);
                assert_eq!(finished.resources.consumed_work(), before.1);
            }
        }
    });
}

#[test]
fn missing_origins_are_valid_and_local_nodes_keep_their_actual_direct_sources() {
    with_retained(ProfileAuthoringBatch::empty(), 2, |profile| {
        assert!(profile.state.source_origins.is_empty());
        let metadata = &profile.metadata;
        assert_eq!(profile.state.metadata_entries.capacity(), 0);
        assert_eq!(metadata.text.capacity(), 0);
        assert_eq!(metadata.bytes.capacity(), 0);
        assert_eq!(metadata.bools.capacity(), 0);
        assert_eq!(metadata.i64s.capacity(), 0);
        assert_eq!(metadata.u64s.capacity(), 0);
        assert_eq!(metadata.f64s.capacity(), 0);
        assert_eq!(metadata.f32s.capacity(), 0);
    });
    with_source_inventory(|input| {
        let origins = [
            SourceOriginAuthoring::new(
                ProfileOwner::Node(NodeLocalId::new(0)),
                SourceIdentityLocalId::new(2),
            ),
            SourceOriginAuthoring::new(ProfileOwner::Scene, SourceIdentityLocalId::new(0)),
            SourceOriginAuthoring::new(
                ProfileOwner::Node(NodeLocalId::new(1)),
                SourceIdentityLocalId::new(1),
            ),
        ];
        with_retained(input.with_source_origins(&origins), 2, |profile| {
            use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
                GeometryFixtureData, GeometryFixtures,
            };
            let geometry = GeometryFixtures::new().finish(GeometryFixtureData {
                logical_meshes: Vec::new(),
                primitives: Vec::new(),
                mesh_instances: Vec::new(),
                names: Vec::new(),
            });
            let tables = crate::canonical_scene::store::construction::node_scene::semantic::profile::NodeSceneProfileTables::try_new(profile, &geometry).unwrap();
            assert_eq!(
                tables.source_origin(CanonicalProfileOwner::SyntheticRoot),
                None
            );
            assert_eq!(
                tables.source_origin(CanonicalProfileOwner::Node(1)),
                Some(2)
            );
            assert_eq!(
                tables.source_origin(CanonicalProfileOwner::Node(2)),
                Some(1)
            );
            assert_eq!(
                tables
                    .source_at(0)
                    .unwrap()
                    .content_digest()
                    .unwrap()
                    .bytes(),
                &[7; 32]
            );
            assert_eq!(
                tables.source_at(2).unwrap().locator(),
                crate::SourceObjectLocatorRef::Indexed {
                    kind: SourceObjectKind::Accessor,
                    index: 7
                }
            );
        });
    });
}

#[test]
fn synthetic_root_origin_is_readable_without_metadata() {
    with_source_inventory(|input| {
        let roots = [NodeLocalId::new(1), NodeLocalId::new(0)];
        let nodes = [SINGLE_TRS_NODES[0]; 2];
        let publish = |roots, nodes, source| {
            let origins = [SourceOriginAuthoring::new(
                ProfileOwner::SyntheticRoot,
                SourceIdentityLocalId::new(source),
            )];
            let batch = SceneAuthoringBatch::from_nodes(Presence::Present(roots), nodes)
                .with_profile(input.with_source_origins(&origins));
            let parts = successful_parts(
                NodeSceneTestTransaction::try_new(
                    test_limits(),
                    batch,
                    SceneValidationLimits::default(),
                )
                .unwrap()
                .finish_draft()
                .unwrap()
                .complete_for_test()
                .unwrap(),
            );
            crate::ValidatedScene::from_node_scene(parts.scene)
        };
        let empty = publish(&[][..], &[][..], 1);
        let forest = publish(&roots, &nodes, 2);
        for (scene, source) in [(&empty, 1), (&forest, 2)] {
            assert_eq!(scene.metadata_count(), 0);
            let owner = scene.synthetic_root_metadata_owner();
            assert_eq!(owner.generation(), scene.generation());
            assert_eq!(
                scene.source_origin(owner).unwrap(),
                scene.source_identities().nth(source)
            );
            assert_eq!(scene.source_origin(scene.metadata_owner()).unwrap(), None);
        }
        assert_eq!(empty.node_count(), 0);
        assert_eq!(forest.root_count(), 2);
        assert_eq!(
            forest.source_origin(empty.synthetic_root_metadata_owner()),
            Err(crate::SourceOriginLookupError::GenerationMismatch {
                expected: forest.generation(),
                actual: empty.generation(),
            }),
        );
    });
}

#[test]
fn canonical_origin_order_avoids_reordering_work() {
    with_source_inventory(|input| {
        const COUNT: u32 = 256;
        let mut origins: Vec<_> = (0..COUNT)
            .map(|node| {
                SourceOriginAuthoring::new(
                    ProfileOwner::Node(NodeLocalId::new(node)),
                    SourceIdentityLocalId::new(node % 3),
                )
            })
            .collect();
        let build = |origins: &[SourceOriginAuthoring]| {
            let mut operation = operation(OperationControl::default(), u64::MAX);
            let output = retain(
                &mut operation,
                input.with_source_origins(origins),
                COUNT as usize,
                SceneValidationLimits::default(),
            )
            .unwrap();
            let work = operation
                .with_output_execution(|execution| execution.consumed_work())
                .unwrap();
            let rows: Vec<_> = finish_profile(operation, output)
                .state
                .source_origins
                .iter()
                .map(|row| (row.owner, row.source))
                .collect();
            (work, rows)
        };
        let (ordered_work, ordered_rows) = build(&origins);
        origins.reverse();
        let (reordered_work, reordered_rows) = build(&origins);
        assert_eq!(ordered_rows, reordered_rows);
        assert_eq!(ordered_rows.len(), COUNT as usize);
        for (index, (owner, source)) in ordered_rows.into_iter().enumerate() {
            assert_eq!(owner, CanonicalProfileOwner::Node(index as u32 + 1));
            assert_eq!(source, index as u32 % 3);
        }
        assert!(
            ordered_work < reordered_work,
            "{ordered_work} versus {reordered_work} actions"
        );
    });
}

#[test]
fn canonical_metadata_owner_order_avoids_reordering_work() {
    with_input(|input| {
        const COUNT: u32 = 256;
        let keys = ["test:a", "test:z"].map(|key| NamespacedName::new(key).unwrap());
        let build = |nodes: Vec<u32>| {
            let entries: Vec<_> = nodes
                .into_iter()
                .flat_map(|node| {
                    keys.iter().map(move |key| {
                        MetadataAuthoringEntry::new(
                            ProfileOwner::Node(NodeLocalId::new(node)),
                            key,
                            ExtensionValueRef::U64(u64::from(node)),
                        )
                    })
                })
                .collect();
            let mut operation = operation(OperationControl::default(), u64::MAX);
            let output = retain(
                &mut operation,
                input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                COUNT as usize,
                SceneValidationLimits::default(),
            )
            .unwrap();
            let work = operation
                .with_output_execution(|execution| execution.consumed_work())
                .unwrap();
            let profile = finish_profile(operation, output);
            let rows: Vec<_> = profile
                .state
                .metadata_entries
                .iter()
                .map(|row| {
                    let StoredMetadataValue::U64(value) = row.value else {
                        panic!("expected unsigned metadata");
                    };
                    (
                        row.owner,
                        row.key.get_str(&profile.metadata.text).unwrap().to_owned(),
                        profile.metadata.u64s[value.start()],
                    )
                })
                .collect();
            (work, rows)
        };
        let (ordered_work, ordered) = build((0..COUNT).collect());
        let (reordered_work, reordered) = build((0..COUNT).rev().collect());
        assert_eq!(ordered, reordered);
        assert_eq!(ordered.len(), 2 * COUNT as usize);
        assert!(
            ordered_work < reordered_work,
            "{ordered_work} versus {reordered_work} actions"
        );
    });
}

#[test]
fn invalid_supplied_origins_and_unused_source_resources_are_rejected_without_fallback() {
    with_input(|input| {
        let retired_attribute = [SourceOriginAuthoring::new(
            ProfileOwner::Attribute {
                primitive: 0,
                local: 0,
            },
            SourceIdentityLocalId::new(0),
        )];
        assert!(matches!(
            rejection(
                input.with_source_origins(&retired_attribute),
                1,
                SceneValidationLimits::default()
            ),
            ProfileAuthoringSemanticError::AttributeSourceOriginInProfile {
                primitive: 0,
                local: 0
            }
        ));
        let duplicate =
            [SourceOriginAuthoring::new(ProfileOwner::Scene, SourceIdentityLocalId::new(0)); 2];
        assert!(matches!(
            rejection(
                input.with_source_origins(&duplicate),
                1,
                SceneValidationLimits::default()
            ),
            ProfileAuthoringSemanticError::DuplicateSourceOrigin {
                owner: CanonicalProfileOwner::Scene
            }
        ));
        let bad_owner = [SourceOriginAuthoring::new(
            ProfileOwner::Node(NodeLocalId::new(2)),
            SourceIdentityLocalId::new(0),
        )];
        assert!(
            matches!(rejection(input.with_source_origins(&bad_owner), 2, SceneValidationLimits::default()), ProfileAuthoringSemanticError::OwnerOutOfRange { owner: ProfileOwner::Node(local) } if local == NodeLocalId::new(2))
        );
        let bad_source = [SourceOriginAuthoring::new(
            ProfileOwner::Scene,
            SourceIdentityLocalId::new(1),
        )];
        let cause = rejection(
            input.with_source_origins(&bad_source),
            1,
            SceneValidationLimits::default(),
        );
        assert!(matches!(
            cause,
            ProfileAuthoringSemanticError::SourceOriginOutOfRange {
                owner: CanonicalProfileOwner::Scene,
                source_index: 1,
                source_count: 1
            }
        ));
        let source = input.source_identities()[0];
        let invalid = [SourceIdentityAuthoring::new(
            ResourceIdentityLocalId::new(1),
            source.format(),
            source.locator(),
        )];
        let batch = ProfileAuthoringBatch::new(input.resources(), &invalid, input.metadata());
        assert!(matches!(
            rejection(batch, 1, SceneValidationLimits::default()),
            ProfileAuthoringSemanticError::ResourceOutOfRange {
                source_index: 0,
                resource: 1,
                resource_count: 1
            }
        ));
    });
}
