#![allow(
    clippy::result_large_err,
    reason = "submission regressions preserve complete terminal evidence for their assertions"
)]

mod support;

use baozi_core::{EntityNameError, FormatId, SceneSpaceValidationError};
use baozi_import::authoring::{
    AlphaMode, AnimationAuthoringBatch, AnimationChannelAuthoring, AnimationClipAuthoring,
    AnimationCurveAuthoring, AnimationCurveKind, AnimationExtrapolation, AnimationInterpolation,
    AnimationTargetAuthoring, AnimationTimeDomain, AppearanceAuthoringBatch, AttributeDomain,
    AttributeSemantic, AuthoredTransform, AuthoringRange, CameraLocalId, ColorInterpretation,
    DeformationAuthoringBatch, ExtensionValueRef, GeometryAttributeAuthoring,
    GeometryAuthoringBatch, GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, ImageAuthoring, ImageLocalId,
    LogicalMeshLocalId, LogicalMorphAuthoring, Mat4, MaterialAuthoring, MaterialBindingAuthoring,
    MaterialFactors, MeshInstanceDeformationAuthoring, MetadataAuthoringBatch,
    MetadataAuthoringEntry, NamespacedName, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId,
    Presence, PrimitiveDeformationAuthoring, ProfileAuthoringBatch, ProfileOwner, SamplerAuthoring,
    SamplerLocalId, SamplerState, SceneAuthoringBatch, SceneSpace, ShadingModel, SkinAuthoring,
    SkinMatrixSpaces, SpatialAuthoringBatch, StaticSceneBuilder, TextureAuthoring,
    TextureBlendOperation, TextureChannelSwizzle, TextureLocalId, TextureRole, TextureStrength,
    TextureTransform,
};
use baozi_import::{
    CapabilityStatus, CauseOwner, CompiledOptions, DetectionOutcome, DetectionResult,
    DetectionScope, Format, FormatCapability, FormatDescriptor, FormatEncoding,
    FormatFailureDetailSink, FormatFailureDetailValue, FormatFailureEvidenceProducer, ImportCause,
    ImportConfigOverlay, ImportFailure, ImportOperationControl, ImportPhase, ImportRequest,
    ImportRequestLayer, ImportTerminalCause, ImportTerminalFailureClass, NoFormatOptions,
    OptionCompileError, OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint,
    RegistryBuildLimits, RegistryBuildScope, RegistryBuilder, ResourceLimitsOverlay,
    SceneValidationDomain, SceneValidationError, SceneValidationLimit,
};
use baozi_io::AssetPath;
use baozi_operation::{CancellationToken, ControlCause};
use std::error::Error;

#[derive(Debug, Clone, Copy)]
enum Input {
    Triangle,
    InvalidParent,
    InvalidVertexIndex,
    InvalidPrimitiveMaterial,
    InvalidInstanceOwner,
    InvalidInstanceMesh,
    InvalidVertexIndexPastChunk,
    InvalidAttributeCardinality,
    InvalidTextureImage,
    InvalidMaterialName,
    InvalidBindingAuthority,
    InvalidSkinJoint,
    InvalidInverseBindCount,
    InvalidAnimationTarget,
    InvalidAnimationValues,
    MatrixAnimationTarget,
    DuplicateAnimationTarget,
    InvalidAnimationName,
    InvalidAnimationTime,
    InvalidCameraReference,
    InvalidSceneSpace,
    InvalidProfileOwner,
    InvalidMetadataValue,
    NumericalSourceFailure,
    OwnedBeforeNumericalSourceFailure,
    NumericalSourcePanic,
}

struct CustomImporter {
    input: Input,
    cancel_after_rejection: Option<CancellationToken>,
}

impl Format for CustomImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("dev.baozi.test.submission-errors").unwrap(),
            "Submission validation fixture",
        )
        .extensions(["submission"])
        .encoding(FormatEncoding::Binary)
        .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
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
        let result = match self.input {
            Input::InvalidParent => support::submit_invalid_parent_scene(scope),
            Input::NumericalSourceFailure
            | Input::OwnedBeforeNumericalSourceFailure
            | Input::NumericalSourcePanic => submit_numerical_source(scope, self.input),
            _ => submit_triangle(scope, self.input),
        };
        if result.is_err()
            && let Some(cancellation) = &self.cancel_after_rejection
        {
            cancellation.cancel();
        }
        result
    }
}

#[derive(Clone, Copy)]
struct NumericalFailure {
    scalar: usize,
}

impl FormatFailureEvidenceProducer for NumericalFailure {
    fn code(&self) -> &str {
        "test.numerical_source"
    }

    fn visit_details(&self, sink: &mut dyn FormatFailureDetailSink) {
        sink.unsigned("scalar", self.scalar as u64);
    }
}

fn submit_numerical_source(scope: &mut ParseContext<'_, '_>, input: Input) -> ParseResult<()> {
    let values = [0.0_f32; 96];
    let source = |offset: usize, destination: &mut [f32]| -> Result<usize, NumericalFailure> {
        if (offset..offset + destination.len()).contains(&73) {
            if matches!(input, Input::NumericalSourcePanic) {
                panic!("format numerical reader panicked at scalar 73");
            }
            return Err(NumericalFailure { scalar: 73 });
        }
        destination.copy_from_slice(&values[offset..offset + destination.len()]);
        Ok(destination.len())
    };
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    let owned_first = matches!(input, Input::OwnedBeforeNumericalSourceFailure);
    let mut attributes = [
        if owned_first {
            let mut completed = scope.vec("completed-position-before-source-error");
            scope.extend(&mut completed, &values)?;
            scope.geometry_f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                completed,
            )?
        } else {
            GeometryAttributeAuthoring::f32_source(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                32,
                &source,
            )
        },
        GeometryAttributeAuthoring::f32_source(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            32,
            &source,
        ),
    ];
    let attribute_count = if owned_first { 2 } else { 1 };
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        baozi_import::authoring::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, attribute_count),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    scope.submit(
        StaticSceneBuilder::new(Presence::Present(&roots), &nodes).with_geometry(
            &meshes,
            &primitives,
            &mut attributes[..attribute_count as usize],
            &instances,
        ),
    )
}

fn submit_triangle(scope: &mut ParseContext<'_, '_>, input: Input) -> ParseResult<()> {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        if matches!(input, Input::MatrixAnimationTarget) {
            AuthoredTransform::try_matrix(Mat4::IDENTITY).unwrap()
        } else {
            AuthoredTransform::identity_trs()
        },
        if matches!(input, Input::InvalidCameraReference) {
            Presence::Present(CameraLocalId::new(2))
        } else {
            Presence::Absent
        },
        Presence::Absent,
    )];
    let images = [ImageAuthoring::encoded(b"image", Presence::Absent)];
    let samplers = [SamplerAuthoring::new(SamplerState::CANONICAL_DEFAULT)];
    let textures = [TextureAuthoring::new(
        ImageLocalId::new(if matches!(input, Input::InvalidTextureImage) {
            2
        } else {
            0
        }),
        SamplerLocalId::new(0),
    )];
    let role = TextureRole::BaseColor;
    let channel_mapping = TextureChannelSwizzle::RGBA;
    let interpretation = ColorInterpretation::SrgbColor;
    let blend = TextureBlendOperation::Replace;
    let binding = MaterialBindingAuthoring::try_from_parts(
        TextureLocalId::new(0),
        role,
        0,
        channel_mapping,
        interpretation,
        TextureTransform::IDENTITY,
        TextureStrength::ONE,
        blend,
        None,
    )
    .unwrap();
    let bindings = [binding, binding];
    let shading = ShadingModel::Unspecified;
    let alpha = AlphaMode::Opaque;
    let materials = [MaterialAuthoring::try_from_parts(
        AuthoringRange::new(
            0,
            if matches!(input, Input::InvalidBindingAuthority) {
                2
            } else {
                0
            },
        ),
        shading,
        alpha,
        false,
        MaterialFactors::default(),
    )
    .unwrap()
    .with_name(if matches!(input, Input::InvalidMaterialName) {
        "bad\nname"
    } else {
        "material"
    })];
    let appearance = match input {
        Input::InvalidTextureImage => {
            AppearanceAuthoringBatch::new(&images, &samplers, &textures, &[], &[])
        }
        Input::InvalidMaterialName | Input::InvalidPrimitiveMaterial => {
            AppearanceAuthoringBatch::new(&[], &[], &[], &[], &materials)
        }
        Input::InvalidBindingAuthority => {
            AppearanceAuthoringBatch::new(&images, &samplers, &textures, &bindings, &materials)
        }
        _ => AppearanceAuthoringBatch::empty(),
    };
    let positions = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals = [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let normal_values = if matches!(input, Input::InvalidAttributeCardinality) {
        &normals[..6]
    } else {
        &normals[..]
    };
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            normal_values,
            Presence::Absent,
        ),
    ];
    let indices = [
        0,
        1,
        if matches!(input, Input::InvalidVertexIndex) {
            3
        } else {
            2
        },
    ];
    let mut long_indices = [0_u32; 33];
    long_indices[32] = 3;
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Present(if matches!(input, Input::InvalidVertexIndexPastChunk) {
            &long_indices[..]
        } else {
            &indices[..]
        }),
        if matches!(input, Input::InvalidPrimitiveMaterial) {
            baozi_import::authoring::MaterialAssignment::Authored(
                baozi_import::authoring::MaterialLocalId::new(1),
            )
        } else {
            baozi_import::authoring::MaterialAssignment::Unspecified
        },
        AuthoringRange::new(0, 2),
    )];
    let logical_meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let mesh_instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(if matches!(input, Input::InvalidInstanceOwner) {
            2
        } else {
            0
        }),
        LogicalMeshLocalId::new(if matches!(input, Input::InvalidInstanceMesh) {
            2
        } else {
            0
        }),
    )];
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[])];
    let instance_deformations = [MeshInstanceDeformationAuthoring::new(
        Presence::Absent,
        Presence::Absent,
    )];
    let joints = [NodeLocalId::new(
        if matches!(input, Input::InvalidSkinJoint) {
            2
        } else {
            0
        },
    )];
    let inverse_binds = [Mat4::IDENTITY];
    let skins = [SkinAuthoring::new(
        Presence::Absent,
        &joints,
        if matches!(input, Input::InvalidInverseBindCount) {
            &[]
        } else {
            &inverse_binds
        },
        Presence::Absent,
        SkinMatrixSpaces::canonical(),
    )];
    let skin_rows = if matches!(
        input,
        Input::InvalidSkinJoint | Input::InvalidInverseBindCount
    ) {
        &skins[..]
    } else {
        &[]
    };
    let samples = [0.0_f32; 6];
    let time_tracks: [&[f64]; 2] = [&[0.0, 1.0], &[0.0, 0.0]];
    let curves = [
        AnimationCurveAuthoring::new(
            0,
            AnimationCurveKind::Translation,
            AnimationInterpolation::Linear,
            if matches!(input, Input::InvalidAnimationValues) {
                &samples[..3]
            } else {
                &samples
            },
            Presence::Absent,
            Presence::Absent,
        ),
        AnimationCurveAuthoring::new(
            1,
            AnimationCurveKind::Scale,
            AnimationInterpolation::Linear,
            &samples,
            Presence::Absent,
            Presence::Absent,
        ),
    ];
    let first_channel = AnimationChannelAuthoring::new(
        7,
        AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(
            if matches!(input, Input::InvalidAnimationTarget) {
                2
            } else {
                0
            },
        )),
        0,
        AnimationExtrapolation::Constant,
        AnimationExtrapolation::Constant,
    );
    let channels = [
        first_channel,
        AnimationChannelAuthoring::new(
            11,
            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
            0,
            AnimationExtrapolation::Constant,
            AnimationExtrapolation::Constant,
        ),
        AnimationChannelAuthoring::new(
            12,
            AnimationTargetAuthoring::NodeScale(NodeLocalId::new(0)),
            1,
            AnimationExtrapolation::Constant,
            AnimationExtrapolation::Constant,
        ),
    ];
    let clips = [
        AnimationClipAuthoring::new(
            5,
            1.0,
            AnimationTimeDomain::Seconds,
            AuthoringRange::new(
                0,
                if matches!(input, Input::DuplicateAnimationTarget) {
                    2
                } else {
                    1
                },
            ),
        )
        .with_name(if matches!(input, Input::InvalidAnimationName) {
            "bad\nclip"
        } else {
            "clip"
        }),
        AnimationClipAuthoring::new(
            9,
            1.0,
            AnimationTimeDomain::Seconds,
            AuthoringRange::new(1, 2),
        ),
    ];
    let animation = if matches!(
        input,
        Input::InvalidAnimationTarget
            | Input::InvalidAnimationValues
            | Input::MatrixAnimationTarget
            | Input::DuplicateAnimationTarget
            | Input::InvalidAnimationName
            | Input::InvalidAnimationTime
    ) {
        if matches!(input, Input::InvalidAnimationTime) {
            AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks)
        } else {
            let count = if matches!(input, Input::DuplicateAnimationTarget) {
                2
            } else {
                1
            };
            AnimationAuthoringBatch::new(
                &clips[..1],
                &channels[..count],
                &curves[..1],
                &time_tracks[..1],
            )
        }
    } else {
        AnimationAuthoringBatch::empty()
    };
    let metadata_key = NamespacedName::new("fixture:value").unwrap();
    let metadata = [MetadataAuthoringEntry::new(
        if matches!(input, Input::InvalidProfileOwner) {
            ProfileOwner::Node(NodeLocalId::new(2))
        } else {
            ProfileOwner::Scene
        },
        &metadata_key,
        ExtensionValueRef::F64(if matches!(input, Input::InvalidMetadataValue) {
            f64::NAN
        } else {
            23.5
        }),
    )];
    let mut scene_space = SceneSpace::UNKNOWN;
    if matches!(input, Input::InvalidSceneSpace) {
        scene_space.unit_scale_to_meters = Some(0.0);
    }
    scope.submit_complete(SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&scene_space, &[], &[]),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        appearance,
        GeometryAuthoringBatch::new(
            &logical_meshes,
            &primitives,
            &mut attributes,
            &mesh_instances,
        ),
        DeformationAuthoringBatch::new(
            skin_rows,
            &[],
            &logical_morphs,
            &primitive_deformations,
            &instance_deformations,
        ),
        animation,
        ProfileAuthoringBatch::new(
            &[],
            &[],
            if matches!(
                input,
                Input::InvalidProfileOwner | Input::InvalidMetadataValue
            ) {
                MetadataAuthoringBatch::new(&metadata)
            } else {
                MetadataAuthoringBatch::empty()
            },
        ),
    ))
}

fn import(input: Input) -> baozi_import::ImportResult<baozi_import::ImportReport> {
    import_with(input, None, ResourceLimitsOverlay::default())
}

fn import_with(
    input: Input,
    cancellation: Option<CancellationToken>,
    limits: ResourceLimitsOverlay,
) -> baozi_import::ImportResult<baozi_import::ImportReport> {
    let mut builder = RegistryBuilder::new();
    builder
        .register(CustomImporter {
            input,
            cancel_after_rejection: cancellation.clone(),
        })
        .unwrap();
    let registry = builder.freeze(RegistryBuildLimits::default()).unwrap();
    let request = registry
        .plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(
                    ImportConfigOverlay::default().with_resource_limits(limits),
                ),
            ),
            OptionCompileLimits::default(),
        )
        .unwrap();
    let control = match cancellation {
        Some(cancellation) => ImportOperationControl::default().with_cancellation(cancellation),
        None => ImportOperationControl::default(),
    };
    request.read_bytes(
        AssetPath::new("asset.submission").unwrap(),
        b"input",
        control,
    )
}

fn failure(input: Input) -> ImportFailure {
    import(input).unwrap_err().into_operation_failure().unwrap()
}

fn assert_requested_failure(failure: &ImportFailure) {
    let ImportTerminalCause::Failure(terminal) = failure.resource_usage().terminal_cause() else {
        panic!("invalid producer input cannot publish success");
    };
    assert_eq!(terminal.class(), ImportTerminalFailureClass::Requested);
    assert_eq!(failure.cause().owner(), CauseOwner::Core);
    assert!(failure.terminal_control_cause().is_none());
}

#[test]
fn valid_custom_triangle_is_accepted() {
    import(Input::Triangle).expect("the same fixture with valid source data must publish");
}

#[test]
fn numerical_source_failure_keeps_original_format_detail_without_a_built_draft() {
    for input in [
        Input::NumericalSourceFailure,
        Input::OwnedBeforeNumericalSourceFailure,
    ] {
        let failure = failure(input);
        let ImportCause::Format(envelope) = failure.cause() else {
            panic!("the source must keep its format error: {failure}");
        };
        assert_eq!(envelope.code(), "test.numerical_source");
        assert_eq!(envelope.details().len(), 1);
        assert_eq!(envelope.details().get(0).unwrap().key(), "scalar");
        assert!(matches!(
            envelope.details().get(0).unwrap().value(),
            FormatFailureDetailValue::Unsigned(73)
        ));
        assert_eq!(
            failure.cause().owner(),
            CauseOwner::Format(envelope.format().clone())
        );
        assert!(failure.scene_validation_error().is_none());
        assert_eq!(
            failure.last_completed().phase(),
            ImportPhase::SelectionCompleted
        );
        assert!(matches!(
            failure.resource_usage().terminal_cause(),
            ImportTerminalCause::Failure(terminal)
                if terminal.class() == ImportTerminalFailureClass::Requested
                    && terminal.code() == 0x5343_1110
        ));
        assert!(failure.terminal_control_cause().is_none());
    }
}

#[test]
fn numerical_source_panic_is_contained_before_any_scene_is_published() {
    let failure = failure(Input::NumericalSourcePanic);
    assert!(
        matches!(
            failure.cause(),
            ImportCause::OperationTerminal(terminal)
                if terminal.class() == ImportTerminalFailureClass::ProductGraph
                    && terminal.code() == 0x544f_5554
        ),
        "the closed factory must retain its panic rejection: {failure:?}"
    );
    assert!(failure.scene_validation_error().is_none());
    assert_eq!(
        failure.last_completed().phase(),
        ImportPhase::SelectionCompleted
    );
}

#[test]
fn custom_parent_rejection_retains_producer_local_node_and_parent() {
    let failure = failure(Input::InvalidParent);
    let detail = SceneValidationError::ParentOutOfRange {
        node: 1,
        parent: 2,
        node_count: 2,
    };
    assert!(matches!(failure.cause(), ImportCause::SceneValidation(error) if *error == detail));
    assert_eq!(failure.scene_validation_error(), Some(&detail));
    assert_eq!(detail.domain(), SceneValidationDomain::Node);
    assert_eq!(detail.code(), "node.parent-out-of-range");
    assert!(failure.to_string().contains("node 1"));
    assert!(failure.to_string().contains("parent reference 2"));
    assert!(
        Error::source(failure.cause())
            .unwrap()
            .is::<SceneValidationError>()
    );
    assert_requested_failure(&failure);
}

#[test]
fn custom_index_rejection_retains_primitive_corner_and_needed_vertex_count() {
    let failure = failure(Input::InvalidVertexIndex);
    let detail = SceneValidationError::VertexIndexOutOfRange {
        primitive: 0,
        corner: 2,
        index: 3,
        vertex_count: 3,
    };
    assert_eq!(failure.scene_validation_error(), Some(&detail));
    assert_eq!(detail.domain(), SceneValidationDomain::Geometry);
    assert_eq!(detail.code(), "geometry.vertex-index-out-of-range");
    assert!(failure.to_string().contains("primitive 0"));
    assert!(failure.to_string().contains("corner 2"));
    assert_requested_failure(&failure);
}

#[test]
fn custom_index_rejection_past_a_source_chunk_retains_literal_coordinates() {
    let failure = failure(Input::InvalidVertexIndexPastChunk);
    let detail = SceneValidationError::VertexIndexOutOfRange {
        primitive: 0,
        corner: 32,
        index: 3,
        vertex_count: 3,
    };
    assert_eq!(failure.scene_validation_error(), Some(&detail));
    assert_eq!(detail.code(), "geometry.vertex-index-out-of-range");
    assert!(failure.to_string().contains("primitive 0"));
    assert!(failure.to_string().contains("corner 32"));
    assert_requested_failure(&failure);
}

#[test]
fn custom_cardinality_rejection_retains_attribute_domain_expected_and_actual() {
    let failure = failure(Input::InvalidAttributeCardinality);
    let detail = SceneValidationError::AttributeCardinality {
        attribute: 1,
        domain: AttributeDomain::Vertex,
        expected: 3,
        actual: 2,
    };
    assert_eq!(failure.scene_validation_error(), Some(&detail));
    assert_eq!(detail.code(), "geometry.attribute-cardinality");
    assert!(failure.to_string().contains("attribute 1"));
    assert!(failure.to_string().contains("requires 3"));
    assert_requested_failure(&failure);
}

#[test]
fn custom_semantic_rejections_retain_domain_rule_and_original_values() {
    let cases = [
        (
            Input::InvalidTextureImage,
            SceneValidationError::TextureImageOutOfRange {
                texture: 0,
                image: 2,
                image_count: 1,
            },
            SceneValidationDomain::Appearance,
            "appearance.texture-image-out-of-range",
        ),
        (
            Input::InvalidMaterialName,
            SceneValidationError::InvalidMaterialName {
                material: 0,
                source: EntityNameError::ControlCharacter { offset: 3 },
            },
            SceneValidationDomain::Appearance,
            "appearance.invalid-material-name",
        ),
        (
            Input::InvalidSkinJoint,
            SceneValidationError::JointNodeOutOfRange {
                skin: 0,
                joint: 0,
                node: 2,
                node_count: 1,
            },
            SceneValidationDomain::Deformation,
            "deformation.joint-node-out-of-range",
        ),
        (
            Input::InvalidInverseBindCount,
            SceneValidationError::InverseBindCountMismatch {
                skin: 0,
                joint_count: 1,
                inverse_bind_count: 0,
            },
            SceneValidationDomain::Deformation,
            "deformation.inverse-bind-count-mismatch",
        ),
        (
            Input::InvalidAnimationTarget,
            SceneValidationError::NodeTargetOutOfRange {
                clip: 0,
                channel: 0,
                node: 2,
                node_count: 1,
            },
            SceneValidationDomain::Animation,
            "animation.node-target-out-of-range",
        ),
        (
            Input::InvalidAnimationValues,
            SceneValidationError::ValueShape {
                clip: 0,
                channel: 0,
                expected: 6,
                actual: 3,
            },
            SceneValidationDomain::Animation,
            "animation.value-shape",
        ),
        (
            Input::InvalidAnimationName,
            SceneValidationError::InvalidClipName {
                clip: 0,
                source: EntityNameError::ControlCharacter { offset: 3 },
            },
            SceneValidationDomain::Animation,
            "animation.invalid-clip-name",
        ),
        (
            Input::InvalidAnimationTime,
            SceneValidationError::TimesNotStrictlyIncreasing {
                clip: 1,
                channel: 1,
                previous_key: 0,
                key: 1,
            },
            SceneValidationDomain::Animation,
            "animation.times-not-strictly-increasing",
        ),
        (
            Input::InvalidCameraReference,
            SceneValidationError::CameraOutOfRange {
                node: 0,
                camera: 2,
                camera_count: 0,
            },
            SceneValidationDomain::Spatial,
            "spatial.camera-out-of-range",
        ),
        (
            Input::InvalidSceneSpace,
            SceneValidationError::InvalidSceneSpace(
                SceneSpaceValidationError::NonPositiveUnitScale,
            ),
            SceneValidationDomain::Spatial,
            "spatial.invalid-scene-space",
        ),
        (
            Input::InvalidProfileOwner,
            SceneValidationError::OwnerOutOfRange {
                owner: ProfileOwner::Node(NodeLocalId::new(2)),
            },
            SceneValidationDomain::Profile,
            "profile.owner-out-of-range",
        ),
        (
            Input::InvalidMetadataValue,
            SceneValidationError::MetadataNonFinite { entry: 0 },
            SceneValidationDomain::Profile,
            "profile.metadata-non-finite",
        ),
    ];
    for (input, expected, domain, code) in cases {
        let failure = failure(input);
        assert_eq!(
            failure.scene_validation_error(),
            Some(&expected),
            "{input:?}"
        );
        assert_eq!(expected.domain(), domain);
        assert_eq!(expected.code(), code);
        assert!(
            matches!(failure.cause(), ImportCause::SceneValidation(error) if *error == expected)
        );
        if domain == SceneValidationDomain::Appearance {
            assert_eq!(
                failure.last_completed().phase(),
                ImportPhase::SelectionCompleted
            );
        }
        assert_requested_failure(&failure);
    }
}

#[test]
fn custom_material_conflict_retains_the_nested_authority_rule() {
    let failure = failure(Input::InvalidBindingAuthority);
    let Some(SceneValidationError::InvalidMaterialBindingSemantics { material, source }) =
        failure.scene_validation_error()
    else {
        panic!("the material conflict must retain its semantic source: {failure}");
    };
    assert_eq!(*material, 0);
    assert_eq!(
        source.to_string(),
        "texture binding at index 1 duplicates authority at 0"
    );
    let detail = failure.scene_validation_error().unwrap();
    assert_eq!(detail.domain(), SceneValidationDomain::Appearance);
    assert_eq!(
        detail.code(),
        "appearance.invalid-material-binding-semantics"
    );
    assert!(Error::source(detail).is_some());
    assert!(failure.to_string().contains("duplicates authority at 0"));
    assert_eq!(
        failure.last_completed().phase(),
        ImportPhase::SelectionCompleted
    );
    assert_requested_failure(&failure);
}

#[test]
fn initial_admission_retains_the_limit_actual_and_maximum() {
    let mut limits = ResourceLimitsOverlay::default();
    limits.max_graph_nodes = Some(2);
    let failure = import_with(Input::InvalidParent, None, limits)
        .unwrap_err()
        .into_operation_failure()
        .unwrap();
    assert_eq!(
        failure.scene_validation_error(),
        Some(&SceneValidationError::LimitExceeded {
            domain: SceneValidationDomain::Scene,
            limit: SceneValidationLimit::Nodes,
            actual: 3,
            maximum: 2,
        })
    );
}

#[test]
fn terminal_cancellation_preserves_the_primary_semantic_rule() {
    let failure = import_with(
        Input::InvalidVertexIndex,
        Some(CancellationToken::new()),
        ResourceLimitsOverlay::default(),
    )
    .unwrap_err()
    .into_operation_failure()
    .unwrap();
    assert_eq!(
        failure.scene_validation_error(),
        Some(&SceneValidationError::VertexIndexOutOfRange {
            primitive: 0,
            corner: 2,
            index: 3,
            vertex_count: 3,
        })
    );
    assert!(matches!(
        failure.terminal_control_cause(),
        Some(ControlCause::Cancelled { .. })
    ));
}

#[test]
fn animation_relation_rejections_keep_original_coordinates_and_built_draft() {
    for (input, detail) in [
        (
            Input::InvalidAnimationValues,
            SceneValidationError::ValueShape {
                clip: 0,
                channel: 0,
                expected: 6,
                actual: 3,
            },
        ),
        (
            Input::MatrixAnimationTarget,
            SceneValidationError::MatrixAuthoredNodeTarget {
                clip: 0,
                channel: 0,
                node: 0,
            },
        ),
        (
            Input::DuplicateAnimationTarget,
            SceneValidationError::DuplicateTarget {
                clip: 0,
                target: AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
                first_channel: 0,
                duplicate_channel: 1,
            },
        ),
    ] {
        let failure = failure(input);
        assert_eq!(failure.scene_validation_error(), Some(&detail), "{input:?}");
        assert_eq!(
            failure.last_completed().phase(),
            ImportPhase::DraftBuilt,
            "{input:?}"
        );
        assert!(failure.resource_usage().peak_staging_bytes() > 0);
        assert_requested_failure(&failure);
    }
}

#[test]
fn animation_local_write_rejection_cannot_claim_a_built_draft() {
    for input in [
        Input::InvalidAnimationName,
        Input::InvalidAnimationTime,
        Input::InvalidAnimationTarget,
    ] {
        let failure = failure(input);
        assert_eq!(
            failure.last_completed().phase(),
            ImportPhase::SelectionCompleted,
            "{input:?}"
        );
        assert!(failure.scene_validation_error().is_some());
        assert_requested_failure(&failure);
    }
}

#[test]
fn geometry_material_is_rejected_by_its_primitive_writer() {
    let failure = failure(Input::InvalidPrimitiveMaterial);
    assert_eq!(
        failure.scene_validation_error(),
        Some(&SceneValidationError::MaterialOutOfRange {
            primitive: 0,
            material: 1,
            appearance_material_count: 1,
        })
    );
    assert_eq!(
        failure.last_completed().phase(),
        ImportPhase::SelectionCompleted
    );
    assert_requested_failure(&failure);
}

#[test]
fn geometry_instance_owner_is_rejected_by_its_writer() {
    let failure = failure(Input::InvalidInstanceOwner);
    assert_eq!(
        failure.scene_validation_error(),
        Some(&SceneValidationError::InstanceOwnerOutOfRange {
            instance: 0,
            owner: 2,
            node_count: 1,
        })
    );
    assert_eq!(
        failure.last_completed().phase(),
        ImportPhase::SelectionCompleted
    );
    assert_requested_failure(&failure);
}

#[test]
fn geometry_instance_mesh_is_rejected_by_its_writer() {
    let failure = failure(Input::InvalidInstanceMesh);
    assert_eq!(
        failure.scene_validation_error(),
        Some(&SceneValidationError::InstanceMeshOutOfRange {
            instance: 0,
            logical_mesh: 2,
            logical_mesh_count: 1,
        })
    );
    assert_eq!(
        failure.last_completed().phase(),
        ImportPhase::SelectionCompleted
    );
    assert_requested_failure(&failure);
}
