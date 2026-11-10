use baozi_core::{
    AttributeData, AttributeDomain, AttributeElement, AttributeSemanticRef, Axis,
    CustomAttributeSemantic, FormatId, FrontFaceWinding, Handedness, MaterialAssignment,
    PrimitiveRef, SceneSnapshotLimits, SceneSpace, TargetSpace, TopologyKind, ValidatedScene,
};
use baozi_import::authoring::{
    AttributeSemantic, AuthoringRange, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, Presence, StaticSceneBuilder,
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
    ExistingNormals, NormalOptions, PostProcessControl, SpaceConversionOptions, TangentOptions,
    TangentPolicy, TrianglePreparationOptions, convert_scene_space, generate_tangents,
    list_vertices, prepare_triangles, triangle_vertices,
};

const FORMAT: &str = "dev.baozi.test.face-attributes";
const KEYS: [&str; 4] = [
    "source:Temperature",
    "source:_TEMPERATURE",
    "source:_temperature",
    "source:face.texcoord[0]:α",
];
const POSITIONS: [f32; 12] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0];
const UVS: [f32; 8] = [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
const NORMALS: [f64; 6] = [-0.0, 0.0, 2.0, 0.0, -0.0, -4.0];
const VALUES: [[i32; 2]; 4] = [[-1, 11], [-2, 12], [-3, 13], [i32::MIN, i32::MAX]];

#[derive(Clone, Copy)]
struct Model {
    topology: TopologyKind,
    sparse: bool,
    custom: bool,
}

impl Format for Model {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(FormatId::new(FORMAT).unwrap(), "Face attribute model")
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

    fn parse(&self, _: &Self::Options, context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        let (topology, indices): (_, &[u32]) = match self.topology {
            TopologyKind::TriangleList => {
                (GeometryTopologyAuthoring::TriangleList, &[0, 1, 2, 0, 2, 3])
            }
            TopologyKind::TriangleStrip => {
                (GeometryTopologyAuthoring::TriangleStrip, &[0, 1, 3, 2])
            }
            TopologyKind::TriangleFan => (GeometryTopologyAuthoring::TriangleFan, &[0, 1, 2, 3]),
            TopologyKind::Polygons => (
                GeometryTopologyAuthoring::Polygons(&[4, 3]),
                &[0, 1, 2, 3, 0, 2, 3],
            ),
            _ => unreachable!(),
        };
        let mut attributes = Vec::new();
        let mut primitives = Vec::new();
        for _ in 0..2 {
            let first = attributes.len();
            attributes.push(GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &POSITIONS,
                Presence::Absent,
            ));
            attributes.push(if self.sparse {
                GeometryAttributeAuthoring::sparse_f64(
                    AttributeSemantic::Normal,
                    AttributeDomain::Face,
                    3,
                    2,
                    &[1],
                    &NORMALS[3..],
                    &NORMALS[..3],
                )
            } else {
                GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Normal,
                    AttributeDomain::Face,
                    3,
                    &NORMALS,
                )
            });
            attributes.push(GeometryAttributeAuthoring::f32(
                AttributeSemantic::Texcoord(0),
                AttributeDomain::Vertex,
                2,
                &UVS,
                Presence::Absent,
            ));
            if self.custom {
                for (key, values) in KEYS.into_iter().zip(&VALUES) {
                    attributes.push(GeometryAttributeAuthoring::i32(
                        AttributeSemantic::Custom(CustomAttributeSemantic::new(key).unwrap()),
                        AttributeDomain::Face,
                        1,
                        values,
                    ));
                }
            }
            primitives.push(GeometryPrimitiveAuthoring::new(
                topology,
                Presence::Present(indices),
                MaterialAssignment::Unspecified,
                AuthoringRange::new(first as u32, (attributes.len() - first) as u32),
            ));
        }
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
        context.submit(
            StaticSceneBuilder::new(Presence::Present(&[]), &[])
                .with_scene_space(&SceneSpace::STANDARD_TARGET)
                .with_geometry(&meshes, &primitives, &attributes, &[]),
        )
    }
}

fn scene(topology: TopologyKind, sparse: bool, custom: bool) -> ValidatedScene {
    let mut registry = RegistryBuilder::new();
    registry
        .register(Model {
            topology,
            sparse,
            custom,
        })
        .unwrap();
    let registry = registry.freeze(RegistryBuildLimits::default()).unwrap();
    let plan = registry
        .plan(
            &ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
                ImportConfigOverlay::default()
                    .with_format_selection(FormatSelection::Forced(FormatId::new(FORMAT).unwrap())),
            )),
            OptionCompileLimits::default(),
        )
        .unwrap();
    plan.read_bytes(
        AssetPath::new("face.model").unwrap(),
        b"model",
        ImportOperationControl::default(),
    )
    .unwrap()
    .into_parts()
    .0
}

fn primitive(scene: &ValidatedScene, index: usize) -> PrimitiveRef<'_> {
    scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .nth(index)
        .unwrap()
}

fn assert_fields(primitive: PrimitiveRef<'_>, source_faces: &[usize]) {
    let normal = primitive.normals(AttributeDomain::Face).unwrap();
    assert_eq!(normal.len(), source_faces.len());
    for (face, &source) in source_faces.iter().enumerate() {
        let Some(AttributeElement::F64(actual)) = normal.element(face) else {
            panic!("F64 face normal")
        };
        assert_eq!(
            actual.iter().map(|n| n.to_bits()).collect::<Vec<_>>(),
            NORMALS[source * 3..source * 3 + 3]
                .iter()
                .map(|n| n.to_bits())
                .collect::<Vec<_>>()
        );
    }
    assert_custom_fields(primitive, source_faces);
}

fn assert_custom_fields(primitive: PrimitiveRef<'_>, source_faces: &[usize]) {
    for (key, values) in KEYS.into_iter().zip(VALUES) {
        let semantic = AttributeSemanticRef::Custom(key);
        let attribute = primitive
            .attribute(semantic, AttributeDomain::Face)
            .unwrap();
        assert_eq!(attribute.semantic().namespace(), Some("source"));
        assert_eq!(
            attribute.semantic().local_name(),
            key.strip_prefix("source:")
        );
        for (face, &source) in source_faces.iter().enumerate() {
            assert_eq!(
                attribute.element(face),
                Some(AttributeElement::I32(&values[source..source + 1]))
            );
        }
    }
}

#[test]
fn initial_model_and_snapshot_preserve_exact_names_and_sparse_face_normal_bits() {
    for sparse in [false, true] {
        let scene = scene(TopologyKind::TriangleList, sparse, true);
        assert_fields(primitive(&scene, 0), &[0, 1]);
        let snapshot = scene
            .capture_snapshot(SceneSnapshotLimits::try_new(32_768, 256, 1_000_000).unwrap())
            .unwrap();
        for key in KEYS {
            assert!(
                snapshot.preview().contains(key),
                "missing snapshot key {key}"
            );
        }
        let vertices = triangle_vertices(primitive(&scene, 0)).unwrap();
        for corner in 0..6 {
            let normal = vertices
                .vertex(corner)
                .unwrap()
                .attribute(AttributeSemanticRef::Normal, AttributeDomain::Face)
                .unwrap();
            assert_eq!(
                normal.element(),
                AttributeElement::F64(&NORMALS[(corner / 3) * 3..(corner / 3 + 1) * 3])
            );
        }
    }
}

#[test]
fn selected_lowering_and_tangents_follow_original_faces_and_leave_sibling_source_fields() {
    for topology in [
        TopologyKind::TriangleList,
        TopologyKind::TriangleStrip,
        TopologyKind::TriangleFan,
        TopologyKind::Polygons,
    ] {
        for sparse in [false, true] {
            let scene = scene(topology, sparse, true);
            let target = primitive(&scene, 0).id();
            let output = prepare_triangles(
                scene,
                &[target],
                TrianglePreparationOptions {
                    tangents: TangentPolicy::Generate(TangentOptions::new(
                        AttributeDomain::Face,
                        0,
                        AttributeDomain::Vertex,
                    )),
                    ..Default::default()
                },
                PostProcessControl::default(),
            )
            .unwrap()
            .into_parts()
            .0;
            let faces: &[usize] = if topology == TopologyKind::Polygons {
                &[0, 0, 1]
            } else {
                &[0, 1]
            };
            let selected = primitive(&output, 0);
            assert_eq!(selected.topology(), TopologyKind::TriangleList);
            assert_fields(selected, faces);
            let tangents = selected
                .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
                .unwrap();
            let AttributeData::DenseF64 { lanes: 4, values } = tangents.data() else {
                panic!("F64 face dependency must produce F64 tangents")
            };
            for (face, tangent) in values.chunks_exact(12).enumerate() {
                for tuple in tangent.chunks_exact(4) {
                    assert_eq!(
                        tuple,
                        &[1.0, 0.0, 0.0, if faces[face] == 0 { 1.0 } else { -1.0 }]
                    );
                }
            }
            let sibling = primitive(&output, 1);
            assert_eq!(sibling.topology(), topology);
            assert_fields(sibling, &[0, 1]);
            assert!(
                sibling
                    .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
                    .is_none()
            );
            assert_eq!(
                matches!(
                    sibling.normals(AttributeDomain::Face).unwrap().data(),
                    AttributeData::SparseF64 { .. }
                ),
                sparse
            );
        }
    }
}

#[test]
fn replacing_face_normals_keeps_custom_keys_and_binds_tangents_to_generated_corner_normals() {
    let scene = scene(TopologyKind::Polygons, true, true);
    let target = primitive(&scene, 0).id();
    let output = prepare_triangles(
        scene,
        &[target],
        TrianglePreparationOptions {
            normals: Some(NormalOptions {
                existing: ExistingNormals::Replace,
                ..Default::default()
            }),
            tangents: TangentPolicy::Generate(TangentOptions::new(
                AttributeDomain::Face,
                0,
                AttributeDomain::Vertex,
            )),
            ..Default::default()
        },
        PostProcessControl::default(),
    )
    .unwrap()
    .into_parts()
    .0;
    let selected = primitive(&output, 0);
    assert!(selected.normals(AttributeDomain::Face).is_none());
    assert_custom_fields(selected, &[0, 0, 1]);
    let normals = selected.normals(AttributeDomain::Corner).unwrap();
    assert_eq!(normals.len(), 9);
    assert_eq!(
        normals.element(8),
        Some(AttributeElement::F64(&[0.0, 0.0, 1.0]))
    );
    assert!(
        selected
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
            .is_some()
    );
    assert_fields(primitive(&output, 1), &[0, 1]);
}

#[test]
fn list_assembly_samples_each_authored_face_before_lowering() {
    for topology in [TopologyKind::TriangleStrip, TopologyKind::TriangleFan] {
        let scene = scene(topology, true, true);
        let layout = list_vertices(primitive(&scene, 0)).unwrap();
        let normal = layout
            .attribute(AttributeSemanticRef::Normal, AttributeDomain::Face)
            .unwrap();
        for corner in 0..6 {
            assert_eq!(
                normal.element(corner),
                Some(AttributeElement::F64(
                    &NORMALS[(corner / 3) * 3..(corner / 3 + 1) * 3]
                ))
            );
        }
    }
}

#[test]
fn winding_edit_retains_custom_identity_and_face_sampling() {
    let scene = scene(TopologyKind::TriangleList, true, true);
    let output = convert_scene_space(
        scene,
        SpaceConversionOptions {
            target: TargetSpace::try_new(
                Handedness::Right,
                Axis::PositiveY,
                Axis::NegativeZ,
                1.0,
                FrontFaceWinding::Clockwise,
            )
            .unwrap(),
            source_assumptions: None,
        },
        PostProcessControl::default(),
    )
    .unwrap()
    .into_parts()
    .0;
    let primitive = primitive(&output, 0);
    assert_eq!(primitive.indices(), Some([0, 2, 1, 0, 3, 2].as_slice()));
    assert_fields(primitive, &[0, 1]);
    let normal = triangle_vertices(primitive)
        .unwrap()
        .attribute(AttributeSemanticRef::Normal, AttributeDomain::Face)
        .unwrap();
    assert_eq!(
        normal.element(3),
        Some(AttributeElement::F64(&NORMALS[3..]))
    );
}

#[test]
fn reflection_transports_sparse_face_normals_without_normalizing_or_scaling_them() {
    let scene = scene(TopologyKind::TriangleList, true, false);
    let output = convert_scene_space(
        scene,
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
        },
        PostProcessControl::default(),
    )
    .unwrap()
    .into_parts()
    .0;
    let surface = primitive(&output, 0);
    let AttributeData::SparseF64 {
        indices,
        values,
        default,
        ..
    } = surface.normals(AttributeDomain::Face).unwrap().data()
    else {
        panic!("sparse Face normal")
    };
    assert_eq!(indices, &[1]);
    assert_eq!(
        values.iter().map(|n| n.to_bits()).collect::<Vec<_>>(),
        [
            (-0.0_f64).to_bits(),
            (-0.0_f64).to_bits(),
            (-4.0_f64).to_bits()
        ]
    );
    assert_eq!(
        default.iter().map(|n| n.to_bits()).collect::<Vec<_>>(),
        [0.0_f64.to_bits(), 0.0_f64.to_bits(), 2.0_f64.to_bits()]
    );
    let target = surface.id();
    let generated = generate_tangents(
        output,
        target,
        TangentOptions::new(AttributeDomain::Face, 0, AttributeDomain::Vertex),
        PostProcessControl::default(),
    )
    .unwrap()
    .into_parts()
    .0;
    assert!(
        primitive(&generated, 0)
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
            .is_some()
    );
}
