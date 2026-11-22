mod common;

use baozi_core::{
    AttributeData, AttributeDomain, AttributeSemanticRef, Axis, FormatId, FrontFaceWinding,
    Handedness, TangentBasisRef, TangentEncodingRef, TargetSpace, ValidatedScene,
};
use baozi_import::authoring::{
    AttributeSemantic, AuthoredTransform, AuthoringRange, CustomAttributeSemantic,
    GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring, GeometryPrimitiveAuthoring,
    GeometryTopologyAuthoring, NodeAuthoringNode, NodeLocalId, Presence, Quat, SceneAuthoringBatch,
    SceneSpace, TangentBasisConvention, TangentConventions, TangentHandednessEncoding, UvOrigin,
    Vec3,
};
use baozi_import::{
    CapabilityStatus, CompiledOptions, DetectionOutcome, DetectionResult, DetectionScope, Format,
    FormatCapability, FormatDescriptor, FormatEncoding, FormatSelection, ImportConfigOverlay,
    ImportOperationControl, ImportRequest, ImportRequestLayer, NoFormatOptions, OptionCompileError,
    OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint, RegistryBuildLimits,
    RegistryBuildScope, RegistryBuilder,
};
use baozi_io::AssetPath;
use baozi_postprocess::{
    LengthRounding, PostProcessCause, PostProcessControl, PostProcessOperation,
    PostProcessRunError, SpaceConversionIssue, SpaceConversionOptions, convert_scene_space,
};

#[derive(Clone, Copy)]
enum Fixture {
    Supported,
    Custom,
    UnknownEncoding,
    UnknownCornerEncoding,
}

struct DomainImporter(Fixture);

impl Format for DomainImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("org.baozi.space-domain").unwrap(),
            "Space domain fixture",
        )
        .encoding(FormatEncoding::Binary)
        .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
        .build()
        .unwrap()
    }
    fn detect(
        &self,
        _: &baozi_import::Probe<'_>,
        _: &ReadHint,
        _: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }
    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> ParseResult<()> {
        let positions = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let normals = [1.0, 2.0, 3.0, 1.0, 2.0, 3.0, 1.0, 2.0, 3.0];
        let tangents = [1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 1.0, 1.0];
        let known_conventions = TangentConventions {
            basis: TangentBasisConvention::MikkTspace,
            encoding: TangentHandednessEncoding::SignInW,
        };
        let mut attributes = vec![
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
                &normals,
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::sparse_f32(
                AttributeSemantic::Normal,
                AttributeDomain::Corner,
                3,
                3,
                &[1, 2],
                &[0.0, 2.0, 0.0, 0.0, 0.0, 3.0],
                &[1.0, 0.0, 0.0],
            ),
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Tangent,
                AttributeDomain::Vertex,
                4,
                &tangents,
                Presence::Absent,
            )
            .with_tangent_conventions(if matches!(self.0, Fixture::UnknownEncoding) {
                TangentConventions::UNKNOWN
            } else {
                known_conventions.clone()
            }),
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Tangent,
                AttributeDomain::Corner,
                4,
                &tangents,
                Presence::Absent,
            )
            .with_tangent_conventions(
                if matches!(
                    self.0,
                    Fixture::UnknownEncoding | Fixture::UnknownCornerEncoding
                ) {
                    TangentConventions::UNKNOWN
                } else {
                    known_conventions
                },
            ),
        ];
        let custom = [f64::from_bits(0x3ff0_0000_0000_0001), -0.0, 7.0];
        if matches!(self.0, Fixture::Custom) {
            attributes.push(GeometryAttributeAuthoring::f64(
                AttributeSemantic::Custom(CustomAttributeSemantic::new("test:precise").unwrap()),
                AttributeDomain::Corner,
                1,
                &custom,
            ));
        }
        let primitive = |start, count| {
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Absent,
                baozi_core::MaterialAssignment::Unspecified,
                AuthoringRange::new(start, count),
            )
        };
        let count = attributes.len() as u32;
        let mut primitives = vec![primitive(0, count)];
        if matches!(self.0, Fixture::UnknownCornerEncoding) {
            attributes.splice(
                ..0,
                [
                    GeometryAttributeAuthoring::f32(
                        AttributeSemantic::Position,
                        AttributeDomain::Vertex,
                        3,
                        &positions,
                        Presence::Absent,
                    ),
                    GeometryAttributeAuthoring::f64(
                        AttributeSemantic::Custom(
                            CustomAttributeSemantic::new("test:precise").unwrap(),
                        ),
                        AttributeDomain::Corner,
                        1,
                        &custom,
                    ),
                ],
            );
            primitives = vec![primitive(0, 2), primitive(2, count)];
        }
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
            0,
            primitives.len() as u32,
        ))];
        let nodes = [NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::try_trs(
                Vec3::new(1.0, 2.0, 3.0),
                Quat::IDENTITY,
                Vec3::new(-2.0, 0.0, 4.0),
            )
            .unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name("root")];
        let space = if matches!(self.0, Fixture::UnknownEncoding) {
            SceneSpace::STANDARD_TARGET
        } else {
            SceneSpace {
                uv_origin: UvOrigin::LowerLeft,
                ..SceneSpace::STANDARD_TARGET
            }
        };
        context.submit(
            SceneAuthoringBatch::from_nodes(Presence::Present(&[NodeLocalId::new(0)]), &nodes)
                .with_scene_space(&space)
                .with_geometry(&meshes, &primitives, &mut attributes, &[]),
        )
    }
}

fn scene(fixture: Fixture) -> ValidatedScene {
    let mut registry = RegistryBuilder::new();
    registry.register(DomainImporter(fixture)).unwrap();
    let registry = registry.freeze(RegistryBuildLimits::default()).unwrap();
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default().with_format_selection(FormatSelection::Forced(
            FormatId::new("org.baozi.space-domain").unwrap(),
        )),
    ));
    let request = registry
        .plan(&request, OptionCompileLimits::default())
        .unwrap();
    request
        .read_bytes(
            AssetPath::new("domain.fixture").unwrap(),
            b"input",
            ImportOperationControl::default(),
        )
        .unwrap()
        .into_parts()
        .0
}

fn reflection() -> SpaceConversionOptions {
    SpaceConversionOptions {
        target: TargetSpace::try_new(
            Handedness::Left,
            Axis::PositiveY,
            Axis::NegativeZ,
            0.01,
            FrontFaceWinding::CounterClockwise,
        )
        .unwrap(),
        source_assumptions: None,
        length_rounding: LengthRounding::Allow,
    }
}

#[test]
fn conversion_transports_all_normal_tangent_domains_and_sparse_explicitness() {
    let mut scene = scene(Fixture::Supported);
    let report =
        convert_scene_space(&mut scene, reflection(), PostProcessControl::default()).unwrap();
    let output = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(output.indices().unwrap(), [0, 2, 1]);
    let AttributeData::DenseF32 { values, lanes: 3 } =
        output.normals(AttributeDomain::Vertex).unwrap().data()
    else {
        panic!("vertex normals");
    };
    assert_eq!(values, [-1.0, 2.0, 3.0, -1.0, 2.0, 3.0, -1.0, 2.0, 3.0]);
    let AttributeData::SparseF32 {
        indices,
        values,
        default,
        ..
    } = output.normals(AttributeDomain::Corner).unwrap().data()
    else {
        panic!("sparse corner normals");
    };
    assert_eq!(indices, [1, 2]);
    assert_eq!(values, [0.0, 0.0, 3.0, 0.0, 2.0, 0.0]);
    assert_eq!(default, [-1.0, 0.0, 0.0]);
    for (domain, expected) in [
        (
            AttributeDomain::Vertex,
            [
                -1.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, -1.0,
            ],
        ),
        (
            AttributeDomain::Corner,
            [
                -1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, -1.0, 0.0, 1.0, 0.0, 1.0,
            ],
        ),
    ] {
        let tangent = output
            .attribute(AttributeSemanticRef::Tangent, domain)
            .unwrap();
        let conventions = tangent.tangent_conventions().unwrap();
        assert_eq!(conventions.basis, TangentBasisRef::MikkTspace);
        assert_eq!(conventions.encoding, TangentEncodingRef::SignInW);
        let AttributeData::DenseF32 { values, lanes: 4 } = tangent.data() else {
            panic!("tangents");
        };
        assert_eq!(values, expected);
    }
    let root = scene.roots().next().unwrap();
    assert_eq!(root.name(), Some("root"));
    let trs = root.authored_transform().authored_trs().unwrap();
    assert_eq!(trs.translation(), Vec3::new(-100.0, 200.0, 300.0));
    assert_eq!(trs.scale(), Vec3::new(-2.0, 0.0, 4.0));
    assert_eq!(scene.space().uv_origin, UvOrigin::LowerLeft);
    assert_eq!(common::space(&report).source(), TargetSpace::STANDARD);
}

#[test]
fn unsupported_present_semantics_return_typed_locations_without_a_new_generation() {
    for (fixture, expected) in [
        (
            Fixture::UnknownEncoding,
            SpaceConversionIssue::TangentEncoding { attribute: 3 },
        ),
        (
            Fixture::UnknownCornerEncoding,
            SpaceConversionIssue::TangentEncoding { attribute: 6 },
        ),
    ] {
        let mut scene = scene(fixture);
        let generation = scene.generation();
        let failure = convert_scene_space(&mut scene, reflection(), PostProcessControl::default())
            .unwrap_err();
        assert_eq!(scene.generation(), generation);
        let PostProcessRunError::Rejected {
            operation: PostProcessOperation::ConvertSpace { .. },
            cause: PostProcessCause::Space(issue),
            ..
        } = &failure
        else {
            panic!("typed space-conversion rejection expected: {failure:?}");
        };
        assert_eq!(*issue, expected);
    }
}

#[test]
fn winding_only_conversion_preserves_custom_precision_and_does_not_flip_tangent_sign() {
    let target = TargetSpace::try_new(
        Handedness::Right,
        Axis::PositiveY,
        Axis::NegativeZ,
        1.0,
        FrontFaceWinding::Clockwise,
    )
    .unwrap();
    let mut scene = scene(Fixture::Custom);
    let report = convert_scene_space(
        &mut scene,
        SpaceConversionOptions {
            target,
            source_assumptions: None,
            length_rounding: LengthRounding::Allow,
        },
        PostProcessControl::default(),
    )
    .unwrap();
    assert!(common::space(&report).reverses_triangle_winding());
    let output = scene.meshes().next().unwrap().primitives().next().unwrap();
    let custom = output
        .attributes()
        .find(|attribute| matches!(attribute.semantic(), AttributeSemanticRef::Custom(_)))
        .unwrap();
    let AttributeData::DenseF64 { values, lanes: 1 } = custom.data() else {
        panic!("precise custom tuples");
    };
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        [
            0x3ff0_0000_0000_0001,
            7.0_f64.to_bits(),
            (-0.0_f64).to_bits()
        ]
    );
    let AttributeData::DenseF32 { values, lanes: 4 } = output
        .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
        .unwrap()
        .data()
    else {
        panic!("tangents");
    };
    assert_eq!(
        values
            .as_chunks::<4>()
            .0
            .iter()
            .map(|tuple| tuple[3])
            .collect::<Vec<_>>(),
        [1.0, 1.0, -1.0]
    );
}
