mod common;

use baozi_core::{
    AttributeData, AttributeDomain, AttributeElement, AttributeSemanticRef, Axis,
    CustomAttributeSemantic, FormatId, FrontFaceWinding, Handedness, MaterialAssignment,
    PrimitiveRef, SceneSnapshotLimits, SceneSpace, TargetSpace, TopologyKind, ValidatedScene,
};
use baozi_import::authoring::{
    AttributeSemantic, AuthoringRange, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, Presence, SceneAuthoringBatch,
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
    ExistingNormals, LengthRounding, NormalOptions, PostProcessControl, SpaceConversionOptions,
    TangentOptions, TangentPolicy, TrianglePreparationOptions, convert_scene_space,
    generate_tangents, list_vertices, prepare_triangles, triangle_vertices,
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
const COLOR_DEFAULT: [f64; 4] = [
    -0.0,
    f64::from_bits(0x3fb9_9999_9999_9999),
    f64::from_bits(0x3fb9_9999_9999_999b),
    1.0,
];
const COLOR_EXPLICIT: [[f64; 4]; 2] = [
    [0.25, -0.0, f64::from_bits(0x3fb9_9999_9999_999b), 0.5],
    [f64::from_bits(0x3fb9_9999_9999_9999), 0.75, -0.0, 0.0],
];
const COLORS: [[f64; 4]; 7] = [
    COLOR_DEFAULT,
    COLOR_EXPLICIT[0],
    COLOR_DEFAULT,
    COLOR_EXPLICIT[1],
    COLOR_DEFAULT,
    COLOR_DEFAULT,
    COLOR_DEFAULT,
];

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
            for (domain, count) in [
                (AttributeDomain::Vertex, 4),
                (AttributeDomain::Corner, indices.len()),
                (AttributeDomain::Face, 2),
            ] {
                let explicit = if domain == AttributeDomain::Face {
                    1
                } else {
                    2
                };
                attributes.push(if self.sparse {
                    GeometryAttributeAuthoring::sparse_f64(
                        AttributeSemantic::Color(0),
                        domain,
                        4,
                        count as u32,
                        &[1, 3][..explicit],
                        COLOR_EXPLICIT[..explicit].as_flattened(),
                        &COLOR_DEFAULT,
                    )
                } else {
                    GeometryAttributeAuthoring::f64(
                        AttributeSemantic::Color(0),
                        domain,
                        4,
                        COLORS[..count].as_flattened(),
                    )
                });
            }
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
            SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[])
                .with_scene_space(&SceneSpace::STANDARD_TARGET)
                .with_geometry(&meshes, &primitives, &mut attributes, &[]),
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

fn assert_color_bits(element: AttributeElement<'_>, source_element: usize) {
    let AttributeElement::F64(actual) = element else {
        panic!("source Color must remain F64");
    };
    assert_eq!(
        actual.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        COLORS[source_element].map(f64::to_bits)
    );
}

fn assert_color_fields(
    primitive: PrimitiveRef<'_>,
    corners: &[usize],
    faces: &[usize],
    sparse: bool,
) {
    for (domain, origins) in [
        (AttributeDomain::Vertex, &[0, 1, 2, 3][..]),
        (AttributeDomain::Corner, corners),
        (AttributeDomain::Face, faces),
    ] {
        let color = primitive
            .attribute(AttributeSemanticRef::Color(0), domain)
            .unwrap();
        assert_eq!(color.len(), origins.len());
        assert_eq!(
            matches!(color.data(), AttributeData::SparseF64 { .. }),
            sparse
        );
        for (element, &source) in origins.iter().enumerate() {
            assert_color_bits(color.element(element).unwrap(), source);
        }
    }
}

fn assert_draw_colors(
    primitive: PrimitiveRef<'_>,
    vertices: &[usize],
    corners: &[usize],
    faces: &[usize],
) {
    let layout = list_vertices(primitive).unwrap();
    for (domain, origins) in [
        (AttributeDomain::Vertex, vertices),
        (AttributeDomain::Corner, corners),
        (AttributeDomain::Face, faces),
    ] {
        let colors = layout
            .attribute(AttributeSemanticRef::Color(0), domain)
            .unwrap();
        assert_eq!(layout.len(), origins.len());
        for (draw_corner, &source) in origins.iter().enumerate() {
            assert_color_bits(colors.element(draw_corner).unwrap(), source);
        }
    }
}

#[test]
fn f64_color_list_sampling_follows_vertex_corner_and_face_domains_before_lowering() {
    for sparse in [false, true] {
        for (topology, vertices, corners) in [
            (
                TopologyKind::TriangleStrip,
                [0, 1, 3, 1, 2, 3],
                [0, 1, 2, 1, 3, 2],
            ),
            (
                TopologyKind::TriangleFan,
                [1, 2, 0, 2, 3, 0],
                [1, 2, 0, 2, 3, 0],
            ),
        ] {
            let scene = scene(topology, sparse, false);
            let primitive = primitive(&scene, 0);
            assert_color_fields(primitive, &[0, 1, 2, 3], &[0, 1], sparse);
            assert_draw_colors(primitive, &vertices, &corners, &[0, 0, 0, 1, 1, 1]);
        }
    }
}

#[test]
fn f64_colors_keep_literal_bits_through_selected_triangulation_and_numeric_space_conversion() {
    for sparse in [false, true] {
        let mut scene = scene(TopologyKind::Polygons, sparse, false);
        let target = primitive(&scene, 0).id();
        let report = prepare_triangles(
            &mut scene,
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
        .unwrap();
        let mut prepared = scene;
        let remap = common::first_remap(&report);
        assert_eq!(remap.source_face_triangle_offsets(), &[0, 2, 3]);
        let corners: Vec<_> = remap
            .source_corner_origins()
            .iter()
            .map(|&corner| corner as usize)
            .collect();
        let source_indices = [0, 1, 2, 3, 0, 2, 3];
        let vertices: Vec<_> = corners.iter().map(|&c| source_indices[c]).collect();
        let prepared_primitive = common::geometry(&report)
            .resolve_primitive(&prepared, target)
            .unwrap();
        assert_color_fields(prepared_primitive, &corners, &[0, 0, 1], sparse);
        assert_draw_colors(
            prepared_primitive,
            &vertices,
            &corners,
            &[0, 0, 0, 0, 0, 0, 1, 1, 1],
        );
        assert_color_fields(
            primitive(&prepared, 1),
            &[0, 1, 2, 3, 4, 5, 6],
            &[0, 1],
            sparse,
        );
        convert_scene_space(
            &mut prepared,
            SpaceConversionOptions {
                target: TargetSpace::try_new(
                    Handedness::Left,
                    Axis::PositiveY,
                    Axis::NegativeZ,
                    0.01,
                    FrontFaceWinding::Clockwise,
                )
                .unwrap(),
                source_assumptions: None,
                length_rounding: LengthRounding::Allow,
            },
            PostProcessControl::default(),
        )
        .unwrap();
        let output = prepared;
        let converted = primitive(&output, 0);
        let Some(AttributeElement::F32(position)) = converted.positions().unwrap().element(1)
        else {
            panic!("source F32 position");
        };
        assert_eq!(position[0].abs().to_bits(), 100.0_f32.to_bits());
        assert_color_fields(converted, &corners, &[0, 0, 1], sparse);
        assert_draw_colors(converted, &vertices, &corners, &[0, 0, 0, 0, 0, 0, 1, 1, 1]);
        assert_color_fields(
            primitive(&output, 1),
            &[0, 1, 2, 3, 4, 5, 6],
            &[0, 1],
            sparse,
        );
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
            let mut scene = scene(topology, sparse, true);
            let target = primitive(&scene, 0).id();
            prepare_triangles(
                &mut scene,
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
            .unwrap();
            let output = scene;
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
            for (face, tangent) in values.as_chunks::<12>().0.iter().enumerate() {
                for tuple in tangent.as_chunks::<4>().0 {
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
fn replacing_face_normals_keeps_custom_keys_colors_and_binds_tangents_to_vertex_normals() {
    let mut scene = scene(TopologyKind::Polygons, true, true);
    let target = primitive(&scene, 0).id();
    let report = prepare_triangles(
        &mut scene,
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
    .unwrap();
    let output = scene;
    let selected = common::geometry(&report)
        .resolve_primitive(&output, target)
        .unwrap();
    let corners: Vec<_> = common::first_remap(&report)
        .source_corner_origins()
        .iter()
        .map(|&corner| corner as usize)
        .collect();
    assert_color_fields(selected, &corners, &[0, 0, 1], true);
    assert!(selected.normals(AttributeDomain::Face).is_none());
    assert_custom_fields(selected, &[0, 0, 1]);
    assert!(selected.normals(AttributeDomain::Corner).is_none());
    let normals = selected.normals(AttributeDomain::Vertex).unwrap();
    assert_eq!(normals.len(), 4);
    let vertices = list_vertices(selected).unwrap();
    let sampled = vertices
        .attribute(AttributeSemanticRef::Normal, AttributeDomain::Vertex)
        .unwrap();
    assert_eq!(
        sampled.element(8),
        Some(AttributeElement::F64(&[0.0, 0.0, 1.0]))
    );
    assert!(
        selected
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
            .is_some()
    );
    assert_fields(primitive(&output, 1), &[0, 1]);
    assert_color_fields(primitive(&output, 1), &[0, 1, 2, 3, 4, 5, 6], &[0, 1], true);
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
    let mut scene = scene(TopologyKind::TriangleList, true, true);
    convert_scene_space(
        &mut scene,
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
            length_rounding: LengthRounding::Allow,
        },
        PostProcessControl::default(),
    )
    .unwrap();
    let output = scene;
    let primitive = primitive(&output, 0);
    assert_eq!(primitive.indices(), Some([0, 2, 1, 0, 3, 2].as_slice()));
    assert_fields(primitive, &[0, 1]);
    assert_color_fields(primitive, &[0, 2, 1, 3, 5, 4], &[0, 1], true);
    assert_draw_colors(
        primitive,
        &[0, 2, 1, 0, 3, 2],
        &[0, 2, 1, 3, 5, 4],
        &[0, 0, 0, 1, 1, 1],
    );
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
    let mut scene = scene(TopologyKind::TriangleList, true, false);
    convert_scene_space(
        &mut scene,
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
        },
        PostProcessControl::default(),
    )
    .unwrap();
    let mut output = scene;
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
    generate_tangents(
        &mut output,
        target,
        TangentOptions::new(AttributeDomain::Face, 0, AttributeDomain::Vertex),
        PostProcessControl::default(),
    )
    .unwrap();
    let generated = output;
    assert!(
        primitive(&generated, 0)
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
            .is_some()
    );
}
