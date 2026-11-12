#![allow(
    clippy::result_large_err,
    reason = "deformation regressions inspect complete terminal import evidence"
)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use baozi_core::{
    AttributeData, DigestAlgorithm, EntityMetadataOwner, MorphDeltaData, ProvenanceKindRef,
    SCENE_VALIDATION_POLL_INTERVAL, SceneSnapshot, SceneSnapshotLimits, SourceObjectLocatorRef,
    ValidatedScene,
};
use baozi_import::authoring::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AttributeDomain, AttributeSemantic,
    AuthoredTransform, AuthoringRange, ContentDigest, DeformationAuthoringBatch, FormatId,
    GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    InfluenceAuthoring, InfluenceRowsAuthoring, LineageAuthoringBatch, LogicalMeshLocalId,
    LogicalMorphAuthoring, Mat4, MaterialAssignment, MeshInstanceDeformationAuthoring,
    MetadataAuthoringBatch, MorphDeltaAuthoring, MorphDeltaPayloadAuthoring, MorphDeltaSemantic,
    MorphTargetDefinitionAuthoring, MorphTargetIdentity, NodeAuthoringBatch, NodeAuthoringNode,
    NodeLocalId, OwnerProvenanceAuthoring, Presence, PrimitiveDeformationAuthoring,
    PrimitiveMorphTargetAuthoring, ProfileAuthoringBatch, ProfileOwner, ProvenanceLocalId,
    ProvenanceNodeAuthoring, ResourceIdentityLocalId, SceneAuthoringBatch, SceneSpace,
    SkinAuthoring, SkinLocalId, SkinMatrixSpaces, SourceIdentityAuthoring, SourceIdentityLocalId,
    SourceObjectKind, SourceObjectLocator, SpatialAuthoringBatch, StaticSceneBuilder,
};
use baozi_import::{
    CapabilityStatus, CauseOwner, CompiledOptions, DetectionOutcome, DetectionResult,
    DetectionScope, Format, FormatCapability, FormatDescriptor, FormatEncoding, ImportCause,
    ImportDimension, ImportFailure, ImportOperationControl, ImportPhase, ImportPlan,
    ImportProgressPhase, ImportProgressUnit, ImportReport, ImportRequest, NoFormatOptions,
    OptionCompileError, OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint,
    RegistryBuildLimits, RegistryBuildScope, RegistryBuilder, SceneValidationDomain,
    SceneValidationError, ScopeAbortCause,
};
use baozi_io::AssetPath;
use baozi_operation::{
    CancellationOrigin, CancellationSignal, ControlCause, ProgressDecision, ProgressEvent,
};
use sha2::{Digest, Sha256};

const FORMAT: &str = "dev.baozi.test.checked-deformation";
const PATH: &str = "models/mesh.checked-deformation";
const SOURCE: &[u8] = b"independent deformation authoring";
const OBJECT_DIGEST: [u8; 32] = [0x5a; 32];
const VALIDATION_INFLUENCES: u32 = SCENE_VALIDATION_POLL_INTERVAL as u32 * 8;
const CANCEL_DURING_VALIDATION_POLL: usize = 12;

#[derive(Debug, Clone, Copy)]
enum Table {
    Logical,
    Primitive,
    Instance,
}

#[derive(Debug, Clone, Copy)]
enum Input {
    Omitted,
    ExplicitDefaults,
    StaticOmitted,
    Mixed(u8),
    SkinOnly,
    Sparse(MorphDeltaSemantic),
    WrongCardinality(Table, usize),
    InvalidSkin,
    InvalidJoint,
    UnownedDefinition,
    NonFiniteOverride,
    PaletteJoint,
    DuplicateSourceOrder,
    ValidationWork,
}

struct IndependentFormat(Input);

impl Format for IndependentFormat {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new(FORMAT).unwrap(),
            "Checked deformation fixture",
        )
        .extensions(["checked-deformation"])
        .encoding(FormatEncoding::Binary)
        .capabilities([
            (FormatCapability::Geometry, CapabilityStatus::Supported),
            (FormatCapability::Skinning, CapabilityStatus::Supported),
            (FormatCapability::MorphTargets, CapabilityStatus::Supported),
        ])
        .build()
        .unwrap()
    }

    fn detect(
        &self,
        _probe: &baozi_import::Probe<'_>,
        _hint: &ReadHint,
        _scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(&self, _options: &Self::Options, scope: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        let roots = [
            NodeLocalId::new(2),
            NodeLocalId::new(0),
            NodeLocalId::new(1),
        ];
        let nodes = ["zero", "one", "two"].map(|name| {
            NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            )
            .with_name(name)
        });
        let positions = [-0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let attributes = std::array::from_fn::<_, 3, _>(|_| {
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
                Presence::Absent,
            )
        });
        let primitives = std::array::from_fn::<_, 3, _>(|index| {
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Absent,
                MaterialAssignment::Unspecified,
                AuthoringRange::new(index as u32, 1),
            )
        });
        let meshes = [
            GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1)),
            GeometryLogicalMeshAuthoring::new(AuthoringRange::new(1, 2)),
        ];
        let instances = std::array::from_fn::<_, 3, _>(|index| {
            GeometryMeshInstanceAuthoring::new(
                NodeLocalId::new(index as u32),
                LogicalMeshLocalId::new(u32::from(index != 0)),
            )
        });
        if matches!(self.0, Input::StaticOmitted) {
            return scope.submit(
                StaticSceneBuilder::new(Presence::Present(&roots), &nodes).with_geometry(
                    &meshes,
                    &primitives,
                    &attributes,
                    &instances,
                ),
            );
        }

        let joints = [
            NodeLocalId::new(2),
            NodeLocalId::new(if matches!(self.0, Input::InvalidJoint) {
                5
            } else {
                0
            }),
        ];
        let matrices = [Mat4::IDENTITY; 2];
        let skins = [SkinAuthoring::new(
            Presence::Present("palette"),
            &joints,
            &matrices,
            Presence::Present(NodeLocalId::new(2)),
            SkinMatrixSpaces::canonical(),
        )];
        let definitions = [MorphTargetDefinitionAuthoring::new(
            MorphTargetIdentity::new(0),
            Presence::Present(""),
        )];
        let defaults = [-0.0_f32];
        let mut logical = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]); 3];
        let mut primitive_deformation =
            [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 4];
        let mut instance_deformation =
            [MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent); 4];
        let empty_offsets = [0, 0, 0, 0];
        let nonfinite = [f32::NAN];
        let palette_offsets = [0, 1, 1, 2];
        let palette_influences = [
            InfluenceAuthoring::new(0, 1.0, 0),
            InfluenceAuthoring::new(7, 0.0, 0),
        ];
        let duplicate_offsets = [0, 1, 1, 3];
        let duplicate_influences = [
            InfluenceAuthoring::new(0, 1.0, 0),
            InfluenceAuthoring::new(0, 1.0, 1),
            InfluenceAuthoring::new(0, 1.0, 1),
        ];
        let validation_offsets = [
            0,
            VALIDATION_INFLUENCES,
            VALIDATION_INFLUENCES,
            VALIDATION_INFLUENCES,
        ];
        let validation_influences: Vec<_> = if matches!(self.0, Input::ValidationWork) {
            (0..VALIDATION_INFLUENCES)
                .map(|order| InfluenceAuthoring::new(0, 1.0, order))
                .collect()
        } else {
            Vec::new()
        };
        let semantic = match self.0 {
            Input::Sparse(semantic) => semantic,
            _ => MorphDeltaSemantic::Position,
        };
        let deltas = [MorphDeltaAuthoring::new(
            semantic,
            MorphDeltaPayloadAuthoring::Sparse {
                logical_count: 3,
                indices: &[],
                values: &[],
            },
        )];
        let empty_target = [PrimitiveMorphTargetAuthoring::new(&[])];
        let sparse_target = [PrimitiveMorphTargetAuthoring::new(&deltas)];
        let mut logical_count = 0;
        let mut primitive_count = 0;
        let mut instance_count = 0;
        match self.0 {
            Input::ExplicitDefaults => {
                logical_count = 2;
                primitive_count = 3;
                instance_count = 3;
            }
            Input::Mixed(mask) => {
                logical_count = if mask & 1 != 0 { 2 } else { 0 };
                primitive_count = if mask & 2 != 0 { 3 } else { 0 };
                instance_count = if mask & 4 != 0 { 3 } else { 0 };
                primitive_deformation[2] = PrimitiveDeformationAuthoring::new(
                    Presence::Present(InfluenceRowsAuthoring::new(&empty_offsets, &[])),
                    &[],
                );
                instance_deformation[2] =
                    MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Present(&[]));
            }
            Input::Sparse(_) => {
                logical_count = 2;
                primitive_count = 3;
                logical[1] = LogicalMorphAuthoring::new(AuthoringRange::new(0, 1), &defaults);
                primitive_deformation[1] =
                    PrimitiveDeformationAuthoring::new(Presence::Absent, &empty_target);
                primitive_deformation[2] =
                    PrimitiveDeformationAuthoring::new(Presence::Absent, &sparse_target);
            }
            Input::WrongCardinality(table, count) => match table {
                Table::Logical => logical_count = count,
                Table::Primitive => primitive_count = count,
                Table::Instance => instance_count = count,
            },
            Input::InvalidSkin => {
                instance_count = 3;
                instance_deformation[2] = MeshInstanceDeformationAuthoring::new(
                    Presence::Present(SkinLocalId::new(0)),
                    Presence::Absent,
                );
            }
            Input::NonFiniteOverride => {
                instance_count = 3;
                instance_deformation[2] = MeshInstanceDeformationAuthoring::new(
                    Presence::Absent,
                    Presence::Present(&nonfinite),
                );
            }
            Input::PaletteJoint => {
                primitive_count = 3;
                instance_count = 3;
                primitive_deformation[2] = PrimitiveDeformationAuthoring::new(
                    Presence::Present(InfluenceRowsAuthoring::new(
                        &palette_offsets,
                        &palette_influences,
                    )),
                    &[],
                );
                instance_deformation[2] = MeshInstanceDeformationAuthoring::new(
                    Presence::Present(SkinLocalId::new(0)),
                    Presence::Absent,
                );
            }
            Input::DuplicateSourceOrder => {
                primitive_count = 3;
                primitive_deformation[2] = PrimitiveDeformationAuthoring::new(
                    Presence::Present(InfluenceRowsAuthoring::new(
                        &duplicate_offsets,
                        &duplicate_influences,
                    )),
                    &[],
                );
            }
            Input::ValidationWork => {
                primitive_count = 3;
                primitive_deformation[2] = PrimitiveDeformationAuthoring::new(
                    Presence::Present(InfluenceRowsAuthoring::new(
                        &validation_offsets,
                        &validation_influences,
                    )),
                    &[],
                );
            }
            _ => {}
        }
        let deformation = DeformationAuthoringBatch::new(
            if matches!(
                self.0,
                Input::SkinOnly | Input::Sparse(_) | Input::InvalidJoint | Input::PaletteJoint
            ) {
                &skins
            } else {
                &[]
            },
            if matches!(self.0, Input::Sparse(_) | Input::UnownedDefinition) {
                &definitions
            } else {
                &[]
            },
            &logical[..logical_count],
            &primitive_deformation[..primitive_count],
            &instance_deformation[..instance_count],
        );
        let format = FormatId::new(FORMAT).unwrap();
        let locator = SourceObjectLocator::indexed(SourceObjectKind::Primitive, 77);
        let sources =
            [
                SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, &locator)
                    .with_content_digest(ContentDigest::sha256(OBJECT_DIGEST)),
            ];
        let provenance = [ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(
            0,
        ))];
        let source = [ProvenanceLocalId::new(0)];
        let owners = [OwnerProvenanceAuthoring::new(
            ProfileOwner::MorphDelta(0),
            &source,
        )];
        let profile = if matches!(self.0, Input::Sparse(_)) {
            ProfileAuthoringBatch::new(
                LineageAuthoringBatch::new(&[], &sources, &provenance, &owners),
                MetadataAuthoringBatch::empty(),
            )
        } else {
            ProfileAuthoringBatch::empty()
        };
        scope.submit_complete(SceneAuthoringBatch::new(
            SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            AppearanceAuthoringBatch::empty(),
            GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &instances),
            deformation,
            AnimationAuthoringBatch::empty(),
            profile,
        ))
    }
}

fn plan(input: Input) -> ImportPlan {
    let mut builder = RegistryBuilder::new();
    builder.register(IndependentFormat(input)).unwrap();
    builder
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(&ImportRequest::default(), OptionCompileLimits::default())
        .unwrap()
}

fn import_with(
    input: Input,
    control: ImportOperationControl,
) -> Result<ImportReport, ImportFailure> {
    plan(input)
        .read_bytes(AssetPath::new(PATH).unwrap(), SOURCE, control)
        .map_err(|error| error.into_operation_failure().unwrap())
}

fn import(input: Input) -> ImportReport {
    import_with(input, ImportOperationControl::default()).unwrap()
}

fn snapshot(report: &ImportReport) -> SceneSnapshot {
    report
        .scene()
        .capture_snapshot(SceneSnapshotLimits::try_new(128 * 1024, 256, 100_000).unwrap())
        .unwrap()
}

fn assert_document_source(scene: &ValidatedScene, owner: EntityMetadataOwner) {
    let mut provenance = scene.owner_provenance(owner).unwrap();
    let ProvenanceKindRef::Source(source) = provenance.next().unwrap().kind() else {
        panic!("expected original document source");
    };
    assert!(provenance.next().is_none());
    assert_eq!(source.resource().identity(), PATH);
    assert_eq!(source.format(), FORMAT);
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Document,
            index: 0,
        }
    );
    let expected: [u8; 32] = Sha256::digest(SOURCE).into();
    assert_eq!(
        source.content_digest(),
        Some((DigestAlgorithm::Sha256, &expected[..]))
    );
}

fn assert_no_publication_and_released(failure: &ImportFailure) {
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
}

fn assert_semantic_rejection(input: Input, detail: SceneValidationError, phase: ImportPhase) {
    let failure = import_with(input, ImportOperationControl::default()).unwrap_err();
    assert_eq!(failure.scene_validation_error(), Some(&detail), "{input:?}");
    assert_eq!(failure.cause().owner(), CauseOwner::Core);
    assert_eq!(detail.domain(), SceneValidationDomain::Deformation);
    assert_eq!(failure.last_completed().phase(), phase, "{input:?}");
    assert!(failure.terminal_control_cause().is_none());
    assert_no_publication_and_released(&failure);
}

#[test]
fn omitted_tables_keep_logical_defaults_through_both_submission_entries() {
    let explicit = snapshot(&import(Input::ExplicitDefaults));
    for input in [Input::Omitted, Input::StaticOmitted] {
        let report = import(input);
        let scene = report.scene();
        assert_eq!(
            (
                scene.mesh_count(),
                scene.primitive_count(),
                scene.mesh_instance_count()
            ),
            (2, 3, 3)
        );
        assert_eq!(scene.skin_count(), 0);
        assert_eq!(scene.morph_target_definition_count(), 0);
        for mesh in scene.meshes() {
            assert_eq!(mesh.morph_target_count(), 0);
            assert!(mesh.default_morph_weights().is_empty());
            assert_document_source(scene, mesh.metadata_owner());
            for primitive in mesh.primitives() {
                assert!(primitive.influences().is_none());
                assert_eq!(primitive.morph_target_count(), 0);
                assert_document_source(scene, primitive.metadata_owner());
                let position = primitive.positions().unwrap();
                let AttributeData::DenseF32 { values, .. } = position.data() else {
                    panic!("expected unchanged dense positions");
                };
                assert_eq!(values[0].to_bits(), (-0.0_f32).to_bits());
                assert_document_source(scene, position.metadata_owner());
            }
        }
        for instance in scene.mesh_instances() {
            assert!(instance.skin().is_none());
            assert!(instance.morph_weights().is_none());
            assert_document_source(scene, instance.metadata_owner());
        }
        let snapshot = snapshot(&report);
        assert_eq!(snapshot.digest(), explicit.digest());
        assert_eq!(snapshot.preview(), explicit.preview());
        for (prefix, count) in [
            ("logical_morph[", 2),
            ("primitive_deformation[", 3),
            ("deformation_mesh_instance[", 3),
        ] {
            assert_eq!(
                snapshot
                    .preview()
                    .lines()
                    .filter(|line| line.trim_start().starts_with(prefix))
                    .count(),
                count
            );
        }
        assert_eq!(snapshot.profile_owner_count(), 16);
        assert_eq!(snapshot.profile_attachment_count(), 16);
        assert_eq!(report.ledger().committed_scene_publications(), 1);
        assert_eq!(report.ledger().current_live_bytes(), 0);
        assert_eq!(report.ledger().active_reservations(), 0);
    }
}

#[test]
fn omission_is_independent_per_table_and_preserves_present_empty_payloads() {
    for mask in 1..=7 {
        let report = import(Input::Mixed(mask));
        let scene = report.scene();
        for (mesh_index, mesh) in scene.meshes().enumerate() {
            assert!(mesh.default_morph_weights().is_empty());
            for (primitive_index, primitive) in mesh.primitives().enumerate() {
                if mesh_index == 1 && primitive_index == 1 && mask & 2 != 0 {
                    let rows = primitive
                        .influences()
                        .expect("authored empty influence rows");
                    assert_eq!(rows.len(), 3);
                    assert!(rows.iter().all(|row| row.is_empty()));
                } else {
                    assert!(primitive.influences().is_none());
                }
                assert_eq!(primitive.morph_target_count(), 0);
            }
        }
        for (index, instance) in scene.mesh_instances().enumerate() {
            assert!(instance.skin().is_none());
            assert_eq!(
                instance.morph_weights(),
                if index == 2 && mask & 4 != 0 {
                    Some(&[][..])
                } else {
                    None
                }
            );
        }
        assert_eq!(snapshot(&report).profile_owner_count(), 16);
        assert_eq!(report.ledger().current_live_bytes(), 0);
        assert_eq!(report.ledger().active_reservations(), 0);
    }
}

#[test]
fn skin_only_input_survives_omitted_alignment_tables_and_original_node_projection() {
    let report = import(Input::SkinOnly);
    let scene = report.scene();
    let skin = scene.skins().next().unwrap();
    assert_eq!(skin.name(), Some("palette"));
    assert_eq!(skin.skeleton_root().unwrap().name(), Some("two"));
    let names: Vec<_> = skin
        .joints()
        .map(|id| scene.node(id).unwrap().name())
        .collect();
    assert_eq!(names, [Some("two"), Some("zero")]);
    assert_eq!(
        skin.inverse_bind_matrices().collect::<Vec<_>>(),
        [Mat4::IDENTITY; 2]
    );
    assert!(
        scene
            .mesh_instances()
            .all(|instance| instance.skin().is_none())
    );
    assert_document_source(scene, skin.metadata_owner());
    assert_eq!(snapshot(&report).profile_owner_count(), 17);
}

#[test]
fn authored_empty_sparse_projection_and_all_real_profile_owners_survive_completion() {
    let report = import(Input::Sparse(MorphDeltaSemantic::Position));
    let scene = report.scene();
    let mesh = scene.meshes().nth(1).unwrap();
    assert_eq!(
        mesh.default_morph_weights()[0].to_bits(),
        (-0.0_f32).to_bits()
    );
    let definition = mesh.morph_target_definitions().next().unwrap();
    assert_eq!(definition.stable_identity(), 0);
    assert_eq!(definition.name(), Some(""));
    assert_document_source(scene, definition.metadata_owner());
    assert_document_source(scene, scene.skins().next().unwrap().metadata_owner());
    let primitive = mesh.primitives().nth(1).unwrap();
    let delta = primitive
        .morph_targets()
        .next()
        .unwrap()
        .deltas()
        .next()
        .unwrap();
    assert_eq!(
        delta.data(),
        MorphDeltaData::Sparse {
            logical_count: 3,
            indices: &[],
            values: &[],
        }
    );
    let mut provenance = scene.owner_provenance(delta.metadata_owner()).unwrap();
    let ProvenanceKindRef::Source(source) = provenance.next().unwrap().kind() else {
        panic!("authored delta retains its finer source");
    };
    assert!(provenance.next().is_none());
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Primitive,
            index: 77,
        }
    );
    assert_eq!(source.resource().identity(), PATH);
    assert_eq!(source.format(), FORMAT);
    assert_eq!(
        source.content_digest(),
        Some((DigestAlgorithm::Sha256, &OBJECT_DIGEST[..]))
    );
    assert!(
        scene
            .mesh_instances()
            .all(|instance| instance.morph_weights().is_none())
    );
    let snapshot = snapshot(&report);
    assert_eq!(snapshot.profile_owner_count(), 19);
    assert_eq!(snapshot.profile_attachment_count(), 19);
    assert_eq!(snapshot.profile_source_count(), 2);
    assert_eq!(report.ledger().current_live_bytes(), 0);
    assert_eq!(report.ledger().active_reservations(), 0);
}

#[test]
fn explicit_skin_zero_does_not_create_a_default_skin() {
    assert_semantic_rejection(
        Input::InvalidSkin,
        SceneValidationError::InstanceSkinOutOfRange {
            instance: 2,
            skin: 0,
            skin_count: 0,
        },
        ImportPhase::DraftBuilt,
    );
}

#[test]
fn nonempty_wrong_cardinality_is_never_padded_or_truncated() {
    for (table, name, expected, actual) in [
        (Table::Logical, "logical morphs", 2, 1),
        (Table::Logical, "logical morphs", 2, 3),
        (Table::Primitive, "primitive deformation", 3, 2),
        (Table::Primitive, "primitive deformation", 3, 4),
        (Table::Instance, "mesh instance deformation", 3, 2),
        (Table::Instance, "mesh instance deformation", 3, 4),
    ] {
        assert_semantic_rejection(
            Input::WrongCardinality(table, actual),
            SceneValidationError::GeometryTableCardinality {
                table: name,
                expected,
                actual,
            },
            ImportPhase::SelectionCompleted,
        );
    }
}

#[test]
fn empty_sparse_deltas_still_require_their_geometry_base_semantic() {
    for semantic in [MorphDeltaSemantic::Normal, MorphDeltaSemantic::Tangent] {
        assert_semantic_rejection(
            Input::Sparse(semantic),
            SceneValidationError::MorphBaseAttributeMissing {
                primitive: 2,
                target: 0,
                delta: 0,
                semantic,
            },
            ImportPhase::DraftBuilt,
        );
    }
}

#[test]
fn omitted_logical_rows_do_not_discard_unowned_authored_definitions() {
    assert_semantic_rejection(
        Input::UnownedDefinition,
        SceneValidationError::UnownedMorphDefinitions {
            owned: 0,
            definition_count: 1,
        },
        ImportPhase::SelectionCompleted,
    );
}

#[test]
fn unused_override_payloads_still_receive_local_scalar_checks() {
    assert_semantic_rejection(
        Input::NonFiniteOverride,
        SceneValidationError::NonFiniteInstanceMorphWeight {
            instance: 2,
            target: 0,
        },
        ImportPhase::SelectionCompleted,
    );
}

#[test]
fn invalid_joint_retains_original_producer_node_before_canonical_projection() {
    assert_semantic_rejection(
        Input::InvalidJoint,
        SceneValidationError::JointNodeOutOfRange {
            skin: 0,
            joint: 1,
            node: 5,
            node_count: 3,
        },
        ImportPhase::SelectionCompleted,
    );
}

#[test]
fn zero_weight_palette_errors_retain_original_instance_primitive_and_influence() {
    assert_semantic_rejection(
        Input::PaletteJoint,
        SceneValidationError::PaletteJointOutOfRange {
            instance: 2,
            logical_mesh: 1,
            skin: 0,
            joint_count: 2,
            primitive: 2,
            influence: 1,
            palette_joint: 7,
        },
        ImportPhase::DraftBuilt,
    );
}

#[test]
fn source_order_relations_retain_primitive_local_vertex_coordinates() {
    assert_semantic_rejection(
        Input::DuplicateSourceOrder,
        SceneValidationError::DuplicateInfluenceSourceOrder {
            primitive: 2,
            vertex: 2,
            source_order: 1,
        },
        ImportPhase::DraftBuilt,
    );
}

#[test]
fn omitted_input_enters_real_validate_before_one_scene_publication() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&events);
    let control = ImportOperationControl::default().with_progress_observer(
        move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
            if event.phase() == ImportProgressPhase::Validate {
                assert_eq!(event.unit(), ImportProgressUnit::WorkUnits);
                observed
                    .lock()
                    .unwrap()
                    .push((event.completed(), event.total()));
            }
            ProgressDecision::Continue
        },
    );
    let report = import_with(Input::Omitted, control).unwrap();
    assert_eq!(events.lock().unwrap().first(), Some(&(0, None)));
    assert_eq!(report.ledger().committed_scene_publications(), 1);
    assert_eq!(report.ledger().current_live_bytes(), 0);
    assert_eq!(report.ledger().active_reservations(), 0);
}

#[test]
fn validate_entry_cancellation_keeps_draft_built_and_releases_every_owner() {
    let events = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&events);
    let control = ImportOperationControl::default().with_progress_observer(
        move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
            if event.phase() == ImportProgressPhase::Validate {
                assert_eq!(event.completed(), 0);
                assert_eq!(event.total(), None);
                observed.fetch_add(1, Ordering::AcqRel);
                ProgressDecision::Cancel
            } else {
                ProgressDecision::Continue
            }
        },
    );
    let failure = import_with(Input::Omitted, control).unwrap_err();
    let ImportCause::Scope(abort) = failure.cause() else {
        panic!("expected observer cancellation");
    };
    assert!(matches!(
        abort.cause(),
        ScopeAbortCause::Control(ControlCause::Cancelled {
            origin: CancellationOrigin::Observer,
        })
    ));
    assert_eq!(events.load(Ordering::Acquire), 1);
    assert_eq!(failure.last_completed().phase(), ImportPhase::DraftBuilt);
    assert_no_publication_and_released(&failure);
}

#[derive(Debug, Default)]
struct ValidateSignal {
    armed: AtomicBool,
    polls: AtomicUsize,
}

#[derive(Debug)]
struct DuringValidate(Arc<ValidateSignal>);

impl CancellationSignal for DuringValidate {
    fn is_cancelled(&self) -> bool {
        self.0.armed.load(Ordering::Acquire)
            && self.0.polls.fetch_add(1, Ordering::AcqRel) + 1 >= CANCEL_DURING_VALIDATION_POLL
    }
}

#[test]
fn cancellation_during_actual_validation_keeps_no_scene_and_releases_scratch() {
    let state = Arc::new(ValidateSignal::default());
    let observed = Arc::clone(&state);
    let control = ImportOperationControl::default()
        .with_cancellation(DuringValidate(Arc::clone(&state)))
        .with_progress_observer(
            move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                if event.phase() == ImportProgressPhase::Validate {
                    observed.armed.store(true, Ordering::Release);
                }
                ProgressDecision::Continue
            },
        );
    let failure = import_with(Input::ValidationWork, control).unwrap_err();
    let ImportCause::Scope(abort) = failure.cause() else {
        panic!("expected validation signal cancellation");
    };
    assert!(matches!(
        abort.cause(),
        ScopeAbortCause::Control(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal,
        })
    ));
    assert!(state.armed.load(Ordering::Acquire));
    assert!(state.polls.load(Ordering::Acquire) >= CANCEL_DURING_VALIDATION_POLL);
    assert_eq!(failure.last_completed().phase(), ImportPhase::DraftBuilt);
    assert_no_publication_and_released(&failure);
    assert_eq!(
        failure
            .ledger()
            .dimension(ImportDimension::ScratchBytes)
            .unwrap()
            .current_live_bytes(),
        0
    );
}
