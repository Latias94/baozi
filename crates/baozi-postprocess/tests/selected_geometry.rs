mod common;

use baozi_core::{
    AttributeData, AttributeDomain, AttributeElement, AttributeSemanticRef,
    CustomAttributeSemantic, FormatId, FrontFaceWinding, MaterialAssignment, SceneEntityKind,
    SceneLookupError, SceneSpace, TopologyKind,
};
use baozi_import::authoring::{
    AttributeSemantic, AuthoringRange, ExtensionValueRef, GeometryAttributeAuthoring,
    GeometryLogicalMeshAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    MetadataAuthoringBatch, MetadataAuthoringEntry, NamespacedName, Presence,
    ProfileAuthoringBatch, ProfileOwner, StaticSceneBuilder,
};
use baozi_import::{
    CapabilityStatus, CompiledOptions, DetectionOutcome, DetectionResult, DetectionScope, Format,
    FormatCapability, FormatDescriptor, FormatEncoding, FormatSelection, ImportConfigOverlay,
    ImportOperationControl, ImportReport, ImportRequest, ImportRequestLayer, NoFormatOptions,
    OptionCompileError, OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint,
    RegistryBuildLimits, RegistryBuildScope, RegistryBuilder,
};
use baozi_io::AssetPath;
use baozi_postprocess::{
    CancellationOrigin, ControlCause, CounterClass, ExistingNormals, GeometryFieldEffects,
    LedgerCause, NormalMode, NormalOptions, NormalOrientation, PostProcessBudgets,
    PostProcessCancellationToken, PostProcessCause, PostProcessControl, PostProcessDimension,
    PostProcessOperation, PostProcessRunError, SceneEditLimitUnit, StoreRuntimeError,
    TangentOptions, TangentPolicy, TrianglePreparationOptions, generate_normals, list_vertices,
    prepare_scene_triangles, prepare_triangles, triangulate_primitive,
};

const FORMAT: &str = "dev.baozi.test.selected-geometry";
const POSITIONS: [f64; 12] = [0.0, -0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0];
const UVS: [f64; 8] = [0.0, -0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0];
const CUSTOM_SMOOTHING_VERTEX: &str = "obj:smoothing_vertex";
const CUSTOM_SMOOTHING_ROWS: [u32; 9] = [0, u32::MAX, 2, 1, u32::MAX, 2, 2, u32::MAX, 2];

#[derive(Clone, Copy)]
struct Fixture {
    count: usize,
    primitives_per_mesh: Option<usize>,
    topology: TopologyKind,
    indexed: bool,
    degenerate: bool,
    late_bad_uv: bool,
    custom: bool,
    custom_smoothing_vertex: bool,
    winding: FrontFaceWinding,
    outer_lists: bool,
    zero_faces: bool,
    mixed: bool,
    owner_metadata: bool,
    point_prefix: bool,
    bad_last_normal: bool,
    smoothing: Option<SmoothingFixture>,
}
impl Fixture {
    fn lists(count: usize) -> Self {
        Self {
            count,
            primitives_per_mesh: None,
            topology: TopologyKind::TriangleList,
            indexed: true,
            degenerate: false,
            late_bad_uv: false,
            custom: true,
            custom_smoothing_vertex: false,
            winding: FrontFaceWinding::CounterClockwise,
            outer_lists: false,
            zero_faces: false,
            mixed: false,
            owner_metadata: false,
            point_prefix: false,
            bad_last_normal: false,
            smoothing: None,
        }
    }
}
struct Importer(Fixture);

#[derive(Clone, Copy)]
enum SmoothingFixture {
    F32([SmoothingSurface; 2]),
    F64([SmoothingSurface<f64>; 4]),
}

#[derive(Clone, Copy)]
struct SmoothingSurface<Scalar: 'static = f32> {
    topology: GeometryTopologyAuthoring<'static>,
    indices: &'static [u32],
    positions: &'static [Scalar],
    source_vertices: &'static [u32],
    groups: &'static [u32],
}

fn submit_smoothing<Scalar: 'static>(
    context: &mut ParseContext<'_, '_>,
    surfaces: &[SmoothingSurface<Scalar>],
    position: impl Fn(&'static [Scalar]) -> GeometryAttributeAuthoring<'static>,
) -> ParseResult<()> {
    let mut fields = Vec::new();
    let primitives = surfaces
        .iter()
        .enumerate()
        .map(|(index, surface)| {
            fields.extend([
                position(surface.positions),
                GeometryAttributeAuthoring::u32(
                    AttributeSemantic::SmoothingGroup,
                    AttributeDomain::Face,
                    1,
                    surface.groups,
                ),
                GeometryAttributeAuthoring::u32(
                    AttributeSemantic::SmoothingVertex,
                    AttributeDomain::Vertex,
                    2,
                    surface.source_vertices,
                ),
            ]);
            GeometryPrimitiveAuthoring::new(
                surface.topology,
                Presence::Present(surface.indices),
                MaterialAssignment::Unspecified,
                AuthoringRange::new(index as u32 * 3, 3),
            )
        })
        .collect::<Vec<_>>();
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
        0,
        primitives.len() as u32,
    ))];
    context.submit(
        StaticSceneBuilder::new(Presence::Present(&[]), &[]).with_geometry(
            &meshes,
            &primitives,
            &mut fields,
            &[],
        ),
    )
}

impl Format for Importer {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(FormatId::new(FORMAT).unwrap(), "Selected geometry fixture")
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
        let f = self.0;
        if let Some(smoothing) = f.smoothing {
            return match smoothing {
                SmoothingFixture::F32(surfaces) => {
                    submit_smoothing(context, &surfaces, |positions| {
                        GeometryAttributeAuthoring::f32(
                            AttributeSemantic::Position,
                            AttributeDomain::Vertex,
                            3,
                            positions,
                            Presence::Absent,
                        )
                    })
                }
                SmoothingFixture::F64(surfaces) => {
                    submit_smoothing(context, &surfaces, |positions| {
                        GeometryAttributeAuthoring::f64(
                            AttributeSemantic::Position,
                            AttributeDomain::Vertex,
                            3,
                            positions,
                        )
                    })
                }
            };
        }
        let ids = if f.degenerate && f.topology != TopologyKind::TriangleList {
            [0, 1, 1, 3]
        } else {
            [0, 1, 2, 3]
        };
        let corner_indices = [0, 2];
        let corner_values = [-0.0_f64, f64::from_bits(1.0_f64.to_bits() + 1)];
        let explicit_corners = if f.zero_faces {
            0
        } else {
            corner_indices.len()
        };
        let face_values = [
            f64::from_bits(1),
            -0.0,
            1.0,
            f64::from_bits(1.0_f64.to_bits() + 1),
        ];
        let authored_normals = [
            0.0, -0.0, 1.0, 0.0, -0.0, 1.0, 0.0, -0.0, 1.0, 0.0, -0.0, 1.0,
        ];
        let authored_tangents = [
            1.0, -0.0, 0.0, -1.0, 1.0, -0.0, 0.0, -1.0, 1.0, -0.0, 0.0, -1.0, 1.0, -0.0, 0.0, -1.0,
        ];
        let mut attributes = Vec::new();
        let mut primitives = Vec::new();
        let bad_uvs = [0.0_f64; 8];
        for i in 0..f.count {
            let source_topology = if f.point_prefix && i + 1 < f.count {
                TopologyKind::Points
            } else if f.mixed {
                match i % 6 {
                    0 => TopologyKind::Points,
                    1 => TopologyKind::LineList,
                    2 => f.topology,
                    3 => TopologyKind::TriangleList,
                    4 => TopologyKind::LineStrip,
                    _ => TopologyKind::LineLoop,
                }
            } else if f.outer_lists && (i == 0 || i + 1 == f.count) {
                TopologyKind::TriangleList
            } else {
                f.topology
            };
            let corners: usize = if f.zero_faces {
                0
            } else if f.point_prefix || source_topology == TopologyKind::TriangleList {
                3
            } else {
                4
            };
            let faces = if f.zero_faces {
                0
            } else {
                match source_topology {
                    TopologyKind::Points | TopologyKind::LineLoop => corners,
                    TopologyKind::LineList => corners / 2,
                    TopologyKind::LineStrip => corners.saturating_sub(1),
                    TopologyKind::TriangleList | TopologyKind::Polygons => 1,
                    _ => 2,
                }
            };
            let first = attributes.len();
            attributes.push(if f.point_prefix || f.custom_smoothing_vertex {
                GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                    Presence::Absent,
                )
            } else {
                GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    &POSITIONS[..corners * 3],
                )
            });
            if !f.point_prefix
                && matches!(
                    source_topology,
                    TopologyKind::Points
                        | TopologyKind::LineList
                        | TopologyKind::LineStrip
                        | TopologyKind::LineLoop
                )
            {
                attributes.push(GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Normal,
                    AttributeDomain::Vertex,
                    3,
                    &authored_normals[..corners * 3],
                ));
                attributes.push(GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Tangent,
                    AttributeDomain::Vertex,
                    4,
                    &authored_tangents[..corners * 4],
                ));
            }
            if f.bad_last_normal {
                attributes.push(GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Normal,
                    AttributeDomain::Corner,
                    3,
                    &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0],
                ));
            }
            if !f.point_prefix {
                attributes.push(GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Texcoord(0),
                    AttributeDomain::Vertex,
                    2,
                    if f.late_bad_uv && i + 1 == f.count {
                        &bad_uvs[..corners * 2]
                    } else {
                        &UVS[..corners * 2]
                    },
                ));
            }
            if f.custom_smoothing_vertex {
                attributes.extend([
                    GeometryAttributeAuthoring::u32(
                        AttributeSemantic::SmoothingGroup,
                        AttributeDomain::Face,
                        1,
                        &[1],
                    ),
                    GeometryAttributeAuthoring::u32(
                        AttributeSemantic::Custom(
                            CustomAttributeSemantic::new(CUSTOM_SMOOTHING_VERTEX).unwrap(),
                        ),
                        AttributeDomain::Vertex,
                        3,
                        &CUSTOM_SMOOTHING_ROWS,
                    ),
                ]);
            }
            if f.custom {
                attributes.push(GeometryAttributeAuthoring::sparse_f64(
                    AttributeSemantic::Custom(CustomAttributeSemantic::new("test:corner").unwrap()),
                    AttributeDomain::Corner,
                    1,
                    corners as u32,
                    &corner_indices[..explicit_corners],
                    &corner_values[..explicit_corners],
                    &[-0.0],
                ));
                attributes.push(GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Custom(CustomAttributeSemantic::new("test:face").unwrap()),
                    AttributeDomain::Face,
                    1,
                    &face_values[..faces],
                ));
            }
            let topology = match source_topology {
                TopologyKind::Points => GeometryTopologyAuthoring::Points,
                TopologyKind::LineList => GeometryTopologyAuthoring::LineList,
                TopologyKind::LineStrip => GeometryTopologyAuthoring::LineStrip,
                TopologyKind::LineLoop => GeometryTopologyAuthoring::LineLoop,
                TopologyKind::TriangleStrip => GeometryTopologyAuthoring::TriangleStrip,
                TopologyKind::TriangleFan => GeometryTopologyAuthoring::TriangleFan,
                TopologyKind::Polygons => {
                    GeometryTopologyAuthoring::Polygons(if f.zero_faces { &[] } else { &[4] })
                }
                _ => GeometryTopologyAuthoring::TriangleList,
            };
            primitives.push(GeometryPrimitiveAuthoring::new(
                topology,
                if f.indexed {
                    Presence::Present(if f.custom_smoothing_vertex && i == 1 {
                        &[0, 2, 1]
                    } else {
                        &ids[..corners]
                    })
                } else {
                    Presence::Absent
                },
                MaterialAssignment::Unspecified,
                AuthoringRange::new(first as u32, (attributes.len() - first) as u32),
            ));
        }
        let primitives_per_mesh = f.primitives_per_mesh.unwrap_or(f.count.max(1));
        let meshes = primitives
            .chunks(primitives_per_mesh)
            .enumerate()
            .map(|(index, primitives)| {
                GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
                    (index * primitives_per_mesh) as u32,
                    primitives.len() as u32,
                ))
            })
            .collect::<Vec<_>>();
        let space = SceneSpace {
            front_face_winding: f.winding,
            ..SceneSpace::STANDARD_TARGET
        };
        let keys = [
            NamespacedName::new("test:primitive-ordinal").unwrap(),
            NamespacedName::new("test:primitive-tag").unwrap(),
        ];
        let mut metadata = Vec::new();
        if f.owner_metadata {
            for primitive in 0..f.count {
                for (offset, key) in keys.iter().enumerate() {
                    metadata.push(MetadataAuthoringEntry::new(
                        ProfileOwner::Primitive(primitive as u32),
                        key,
                        ExtensionValueRef::U64((primitive * 2 + offset) as u64),
                    ));
                }
            }
        }
        context.submit(
            StaticSceneBuilder::new(Presence::Present(&[]), &[])
                .with_scene_space(&space)
                .with_geometry(&meshes, &primitives, &mut attributes, &[])
                .with_profile(ProfileAuthoringBatch::new(
                    &[],
                    &[],
                    MetadataAuthoringBatch::new(&metadata),
                )),
        )
    }
}
fn import(f: Fixture) -> ImportReport {
    let mut registry = RegistryBuilder::new();
    registry.register(Importer(f)).unwrap();
    let registry = registry.freeze(RegistryBuildLimits::default()).unwrap();
    let request = registry
        .plan(
            &ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
                ImportConfigOverlay::default()
                    .with_format_selection(FormatSelection::Forced(FormatId::new(FORMAT).unwrap())),
            )),
            OptionCompileLimits::default(),
        )
        .unwrap();
    request
        .read_bytes(
            AssetPath::new("selected.fixture").unwrap(),
            b"selected",
            ImportOperationControl::default(),
        )
        .unwrap()
}
fn targets(scene: &baozi_core::ValidatedScene) -> Vec<baozi_core::PrimitiveId> {
    scene
        .meshes()
        .flat_map(|m| m.primitives().map(|p| p.id()))
        .collect()
}

fn corner_normals(scene: &baozi_core::ValidatedScene, index: usize) -> Vec<[f32; 3]> {
    let primitive = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .nth(index)
        .unwrap();
    let (domain, normals) = [
        AttributeDomain::Corner,
        AttributeDomain::Vertex,
        AttributeDomain::Face,
    ]
    .into_iter()
    .find_map(|domain| primitive.normals(domain).map(|normals| (domain, normals)))
    .unwrap();
    (0..primitive.corner_count() as usize)
        .map(|corner| {
            let row = match domain {
                AttributeDomain::Corner => corner,
                AttributeDomain::Vertex => primitive.indices().unwrap()[corner] as usize,
                AttributeDomain::Face => corner / 3,
            };
            let AttributeElement::F32(value) = normals.element(row).unwrap() else {
                panic!("F32 fixture");
            };
            value.try_into().unwrap()
        })
        .collect()
}

#[test]
fn shared_smooth_normals_follow_lowered_strip_and_fan_surfaces() {
    let list = SmoothingSurface {
        topology: GeometryTopologyAuthoring::TriangleList,
        indices: &[0, 1, 2],
        positions: &[0., 0., 0., 1., 0., 0., 0., 1., 0.],
        source_vertices: &[0, 0, 1, 0, 2, 0],
        groups: &[1],
    };
    let recipes = [
        (
            GeometryTopologyAuthoring::TriangleStrip,
            &[0, 1, 2, 3][..],
            [0, 1, 2, 1, 3, 2],
        ),
        (
            GeometryTopologyAuthoring::TriangleFan,
            &[0, 1, 3, 2][..],
            [1, 2, 0, 2, 3, 0],
        ),
    ];
    let options = TrianglePreparationOptions {
        normals: Some(NormalOptions::default()),
        ..Default::default()
    };
    for (topology, indices, origins) in recipes {
        let quad = SmoothingSurface {
            topology,
            indices,
            positions: &[0., 0., 0., 0., 0., 1., 1., 0., 0., 1., 0., 1.],
            source_vertices: &[0, 0, 3, 0, 1, 0, 4, 0],
            groups: &[1, 1],
        };
        for (surfaces, list_index) in [([list, quad], 0), ([quad, list], 1)] {
            let fixture = Fixture {
                smoothing: Some(SmoothingFixture::F32(surfaces)),
                ..Fixture::lists(2)
            };
            let (mut combined, _) = import(fixture).into_parts();
            let (mut staged, _) = import(fixture).into_parts();
            let report =
                prepare_scene_triangles(&mut combined, options, Default::default()).unwrap();
            let mut remaps = common::geometry(&report).remaps();
            let remap = remaps.next().unwrap();
            assert_eq!(remaps.len(), 0);
            assert_eq!(remap.source_corner_origins(), origins);
            assert_eq!(remap.source_face_triangle_offsets(), [0, 1, 2]);
            prepare_scene_triangles(&mut staged, Default::default(), Default::default()).unwrap();
            prepare_scene_triangles(&mut staged, options, Default::default()).unwrap();
            for index in 0..2 {
                assert_eq!(
                    corner_normals(&combined, index),
                    corner_normals(&staged, index)
                );
            }
            let mixed = corner_normals(&combined, list_index)[0];
            assert!(mixed[1] > 0.0 && mixed[2] > 0.0, "{mixed:?}");
        }
    }
}

#[test]
fn disconnected_f64_shared_strips_keep_independent_area_scales() {
    const LARGE_EDGE: f64 = f64::from_bits((1023_u64 + 520) << 52);
    let unit_xy = SmoothingSurface {
        topology: GeometryTopologyAuthoring::TriangleStrip,
        indices: &[0, 1, 2, 3],
        positions: &[0., 0., 0., 1., 0., 0., 0., 1., 0., 1., 1., 0.],
        source_vertices: &[0, 0, 1, 0, 2, 0, 3, 0],
        groups: &[1, 1],
    };
    let large_xy = SmoothingSurface {
        positions: &[
            0., 0., 0., LARGE_EDGE, 0., 0., 0., LARGE_EDGE, 0., LARGE_EDGE, LARGE_EDGE, 0.,
        ],
        source_vertices: &[0, 1, 1, 1, 2, 1, 3, 1],
        ..unit_xy
    };
    let unit_xz = SmoothingSurface {
        positions: &[0., 0., 0., 1., 0., 0., 0., 0., -1., 1., 0., -1., 0., 0., 2.],
        source_vertices: &[0, 0, 1, 0, 4, 0, 5, 0, 6, 0],
        ..unit_xy
    };
    let large_xz = SmoothingSurface {
        positions: &[
            0.,
            0.,
            0.,
            LARGE_EDGE,
            0.,
            0.,
            0.,
            0.,
            -LARGE_EDGE,
            LARGE_EDGE,
            0.,
            -LARGE_EDGE,
            0.,
            0.,
            2. * LARGE_EDGE,
        ],
        source_vertices: &[0, 1, 1, 1, 4, 1, 5, 1, 6, 1],
        ..unit_xy
    };
    let (mut scene, _) = import(Fixture {
        smoothing: Some(SmoothingFixture::F64([
            unit_xy, large_xy, unit_xz, large_xz,
        ])),
        ..Fixture::lists(4)
    })
    .into_parts();
    let options = TrianglePreparationOptions {
        normals: Some(NormalOptions::default()),
        ..Default::default()
    };
    let report = prepare_scene_triangles(&mut scene, options, Default::default()).unwrap();
    assert_eq!(common::geometry(&report).remaps().len(), 4);

    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    let shared = [0.0, diagonal, diagonal];
    for (index, primitive) in scene.meshes().next().unwrap().primitives().enumerate() {
        assert_eq!(primitive.topology(), TopologyKind::TriangleList);
        assert_eq!(primitive.corner_count(), 6);
        let normals = primitive.normals(AttributeDomain::Corner).unwrap();
        let local = if index < 2 {
            [0., 0., 1.]
        } else {
            [0., 1., 0.]
        };
        for (corner, expected) in [shared, shared, local, shared, local, local]
            .into_iter()
            .enumerate()
        {
            let AttributeElement::F64(actual) = normals.element(corner).unwrap() else {
                panic!("the strip normal retains F64");
            };
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(&actual, expected)| (actual - expected).abs() <= 2.0 * f64::EPSILON),
                "primitive {index}, corner {corner}: {actual:?} != {expected:?}"
            );
        }
    }
}

#[test]
fn sharing_a_distant_source_vertex_keeps_unrelated_local_uv_seams() {
    let near_and_far = SmoothingSurface {
        topology: GeometryTopologyAuthoring::TriangleList,
        indices: &[0, 1, 2, 3, 4, 5, 0, 1, 2, 6, 7, 8],
        positions: &[
            0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 0., 0., 0., 1., 1., 0., 0., 10., 0., 0.,
            11., 0., 0., 10., 1., 0.,
        ],
        source_vertices: &[0, 0, 1, 0, 2, 0, 0, 0, 4, 0, 5, 0, 6, 1, 7, 1, 8, 1],
        groups: &[1, 1, 1, 1],
    };
    let far = SmoothingSurface {
        topology: GeometryTopologyAuthoring::TriangleList,
        indices: &[0, 1, 2],
        positions: &[10., 0., 0., 10., 0., 1., 11., 0., 0.],
        source_vertices: &[6, 1, 9, 1, 7, 1],
        groups: &[1],
    };
    let options = TrianglePreparationOptions {
        normals: Some(NormalOptions::default()),
        ..Default::default()
    };
    let fixture = Fixture {
        smoothing: Some(SmoothingFixture::F32([near_and_far, far])),
        ..Fixture::lists(2)
    };
    let (mut single, _) = import(fixture).into_parts();
    let ids = targets(&single);
    prepare_triangles(&mut single, &ids[..1], options, Default::default()).unwrap();
    let local = corner_normals(&single, 0);
    assert_eq!(
        (local[0], local[3], local[6]),
        ([0., 0., 1.], [0., 1., 0.], [0., 0., 1.])
    );
    for (far, shares) in [
        (far, true),
        (
            SmoothingSurface {
                source_vertices: &[6, 2, 9, 2, 7, 2],
                ..far
            },
            false,
        ),
    ] {
        let (mut scene, _) = import(Fixture {
            smoothing: Some(SmoothingFixture::F32([near_and_far, far])),
            ..fixture
        })
        .into_parts();
        prepare_scene_triangles(&mut scene, options, Default::default()).unwrap();
        let combined = corner_normals(&scene, 0);
        assert_eq!(combined[..9], local[..9]);
        let distant = combined[9];
        if shares {
            let expected = std::f32::consts::FRAC_1_SQRT_2;
            assert_eq!(distant, [0.0, expected, expected]);
            assert_eq!(distant, corner_normals(&scene, 1)[0]);
        } else {
            assert_eq!(combined, local);
        }
    }
}

fn recipe() -> TrianglePreparationOptions {
    TrianglePreparationOptions {
        normals: Some(NormalOptions {
            mode: NormalMode::Flat,
            existing: ExistingNormals::Replace,
        }),
        tangents: TangentPolicy::Generate(TangentOptions::new(
            AttributeDomain::Face,
            0,
            AttributeDomain::Vertex,
        )),
        ..Default::default()
    }
}

#[test]
fn custom_smoothing_vertex_name_is_inert() {
    let (mut scene, _) = import(Fixture {
        custom: false,
        custom_smoothing_vertex: true,
        ..Fixture::lists(2)
    })
    .into_parts();
    let ids = targets(&scene);
    let report = prepare_triangles(
        &mut scene,
        &ids,
        TrianglePreparationOptions {
            normals: Some(NormalOptions {
                mode: NormalMode::Smooth,
                existing: ExistingNormals::Preserve,
            }),
            ..Default::default()
        },
        PostProcessControl::default(),
    )
    .unwrap();

    let geometry = common::geometry(&report);
    assert_eq!(geometry.field_effects().normal_writes, 2);
    for (id, z) in ids.into_iter().zip([1.0, -1.0]) {
        let primitive = geometry.resolve_primitive(&scene, id).unwrap();
        let normal = primitive.normals(AttributeDomain::Face).unwrap();
        let AttributeData::DenseF32 { lanes: 3, values } = normal.data() else {
            panic!("expected a dense F32 Face normal");
        };
        assert_eq!(values, &[0.0, 0.0, z]);
        let custom = primitive
            .attribute(
                AttributeSemanticRef::Custom(CUSTOM_SMOOTHING_VERTEX),
                AttributeDomain::Vertex,
            )
            .unwrap();
        let AttributeData::DenseU32 { lanes: 3, values } = custom.data() else {
            panic!("expected the original dense U32 custom field");
        };
        assert_eq!(values, &CUSTOM_SMOOTHING_ROWS);
    }
}

#[test]
fn one_changed_triangle_after_4095_points_fits_the_fixed_storage_budget() {
    let fixture = Fixture {
        point_prefix: true,
        indexed: false,
        custom: false,
        ..Fixture::lists(4096)
    };
    let (mut scene, import) = import(fixture).into_parts();
    let ids = targets(&scene);
    let generation = scene.generation();
    let attribute_count = scene.attribute_count();
    let options = TrianglePreparationOptions {
        normals: Some(NormalOptions {
            mode: NormalMode::Flat,
            existing: ExistingNormals::Preserve,
        }),
        budgets: PostProcessBudgets {
            storage_bytes: 512,
            ..Default::default()
        },
        ..Default::default()
    };
    let report = prepare_scene_triangles(&mut scene, options, PostProcessControl::default())
        .expect("compact unchanged records must admit one field write within the fixed budget");
    assert_ne!(scene.generation(), generation);
    assert_eq!(scene.attribute_count(), attribute_count + 1);
    assert!(!import.matches_scene(&scene));
    assert!(report.matches_scene(&scene));
    assert!(report.resources().peak_live_bytes() <= 512);
    println!(
        "sparse_selected_preparation peak_live_bytes={} peak_staging_bytes={}",
        report.resources().peak_live_bytes(),
        report.resources().peak_staging_bytes(),
    );
    let effects = common::geometry(&report);
    assert_eq!(effects.selected_target_count(), 4096);
    assert_eq!(effects.reconstructed_primitive_count(), 1);
    assert_eq!(effects.geometry_reconstruction_count(), 1);
    assert_eq!(effects.remaps().len(), 0);
    assert_eq!(
        effects.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            ..Default::default()
        }
    );
    for ((ordinal, input), actual) in ids
        .iter()
        .enumerate()
        .zip(scene.meshes().flat_map(|mesh| mesh.primitives()))
    {
        let primitive = effects.resolve_primitive(&scene, *input).unwrap();
        assert_eq!(primitive.id(), actual.id());
        assert_eq!(
            primitive.topology(),
            if ordinal < 4095 {
                TopologyKind::Points
            } else {
                TopologyKind::TriangleList
            }
        );
        let AttributeData::DenseF32 { values, .. } = primitive.positions().unwrap().data() else {
            panic!("the original F32 positions must be retained");
        };
        assert_eq!(values, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        if ordinal < 4095 {
            assert_eq!(primitive.attributes().count(), 1);
        } else {
            let normal = primitive.normals(AttributeDomain::Face).unwrap();
            assert!(
                scene
                    .source_origin(normal.metadata_owner())
                    .unwrap()
                    .is_none()
            );
            let AttributeData::DenseF32 { lanes: 3, values } = normal.data() else {
                panic!("one Face normal must retain F32 precision");
            };
            assert_eq!(values, &[0.0, 0.0, 1.0]);
        }
    }
    let generated = scene.generation();
    let unchanged =
        prepare_scene_triangles(&mut scene, options, PostProcessControl::default()).unwrap();
    assert_eq!(
        unchanged.disposition(),
        baozi_postprocess::PostProcessRunDisposition::Unchanged
    );
    assert_eq!(scene.generation(), generated);
    assert_eq!(unchanged.resources().peak_staging_bytes(), 0);
}

#[test]
fn unchanged_selected_primitives_do_not_consume_edit_payload_storage() {
    let (mut scene, _) = import(Fixture {
        point_prefix: true,
        indexed: false,
        custom: false,
        ..Fixture::lists(4096)
    })
    .into_parts();
    let report = prepare_scene_triangles(
        &mut scene,
        TrianglePreparationOptions {
            normals: Some(NormalOptions {
                mode: NormalMode::Flat,
                existing: ExistingNormals::Preserve,
            }),
            budgets: PostProcessBudgets {
                storage_bytes: 128 * 1024,
                ..Default::default()
            },
            ..Default::default()
        },
        PostProcessControl::default(),
    )
    .expect("one changed field must not allocate complete edit rows for 4095 unchanged points");
    let geometry = common::geometry(&report);
    assert_eq!(geometry.selected_target_count(), 4096);
    assert_eq!(geometry.reconstructed_primitive_count(), 1);
    assert_eq!(geometry.field_effects().normal_writes, 1);
    assert!(report.resources().peak_live_bytes() <= 128 * 1024);
}

#[test]
fn lowered_tangent_errors_identify_the_source_corner_on_a_fan_and_an_odd_strip_triangle() {
    for topology in [TopologyKind::TriangleFan, TopologyKind::TriangleStrip] {
        let (mut scene, import) = import(Fixture {
            topology,
            indexed: false,
            custom: false,
            bad_last_normal: true,
            ..Fixture::lists(1)
        })
        .into_parts();
        let target = targets(&scene)[0];
        let generation = scene.generation();
        let original = field_bits(&scene);
        let failure = prepare_scene_triangles(
            &mut scene,
            TrianglePreparationOptions {
                tangents: TangentPolicy::Generate(TangentOptions::new(
                    AttributeDomain::Corner,
                    0,
                    AttributeDomain::Vertex,
                )),
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .unwrap_err();
        assert!(matches!(failure, PostProcessRunError::Rejected {
            cause: PostProcessCause::TangentCorner {
                primitive,
                source_corner: 3,
                output_corner: 4,
                issue: baozi_postprocess::TangentIssue::Numerical { corner: 4, .. },
            }, ..
        } if primitive == target));
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        assert_eq!(field_bits(&scene), original);
    }
}

#[test]
fn empty_and_unchanged_preparation_finish_without_retained_terminal_publication() {
    for empty in [true, false] {
        let (mut scene, evidence) = import(Fixture::lists(1)).into_parts();
        let generation = scene.generation();
        let original = field_bits(&scene);
        let ids = if empty { Vec::new() } else { targets(&scene) };
        let report = prepare_triangles(
            &mut scene,
            &ids,
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .expect("the original triangle list needs no canonical write");
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        assert_eq!(field_bits(&scene), original);
        assert_eq!(
            report.disposition(),
            baozi_postprocess::PostProcessRunDisposition::Unchanged
        );
        let resources = report.resources();
        assert_eq!(resources.peak_staging_bytes(), 0);
        assert_eq!(
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        );
        if !empty {
            assert!(resources.consumed_work_actions() > 0);
        }
    }
}

#[test]
fn unchanged_preparation_needs_only_its_actual_work_and_selection_storage() {
    for (count, reverse) in [(0, false), (1, false), (3, false), (3, true)] {
        let (mut scene, evidence) = import(Fixture::lists(count.max(1))).into_parts();
        let generation = scene.generation();
        let mut ids = targets(&scene);
        ids.truncate(count);
        if reverse {
            ids.reverse();
        }
        let storage_bytes = if reverse { 4096 } else { 0 };
        let outcome = prepare_triangles(
            &mut scene,
            &ids,
            TrianglePreparationOptions {
                budgets: PostProcessBudgets {
                    max_work_actions: 64,
                    storage_bytes,
                },
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .expect("read-only preparation does not reserve canonical failure publication work");
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        let resources = outcome.resources();
        assert!(resources.attempted_work_actions() <= 64);
        assert_eq!(
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        );
        assert!(resources.peak_staging_bytes() <= storage_bytes);
    }
}

#[test]
fn unchanged_preparation_records_each_denied_action_and_releases_selection_storage() {
    for (count, reverse) in [(1, false), (3, false), (3, true)] {
        let (mut scene, evidence) = import(Fixture::lists(count)).into_parts();
        let generation = scene.generation();
        let original = field_bits(&scene);
        let mut ids = targets(&scene);
        if reverse {
            ids.reverse();
        }
        let outcome = prepare_triangles(
            &mut scene,
            &ids,
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .unwrap();
        let required = outcome.resources().consumed_work_actions();
        let report = outcome;
        assert_eq!(report.resources().attempted_work_actions(), required);
        for maximum in 0..required {
            let failure = prepare_triangles(
                &mut scene,
                &ids,
                TrianglePreparationOptions {
                    budgets: PostProcessBudgets {
                        max_work_actions: maximum,
                        storage_bytes: 4096,
                    },
                    ..Default::default()
                },
                PostProcessControl::default(),
            )
            .unwrap_err();
            assert_eq!(scene.generation(), generation);
            assert!(evidence.matches_scene(&scene));
            assert_eq!(field_bits(&scene), original);
            let PostProcessRunError::Rejected {
                cause, resources, ..
            } = &failure
            else {
                panic!("typed discovery rejection expected: {failure:?}");
            };
            assert!(
                matches!(
                    cause,
                    PostProcessCause::Limit {
                        unit: SceneEditLimitUnit::WorkActions,
                        actual,
                        maximum: cap,
                        ..
                    } if *actual == maximum + 1 && *cap == maximum
                ),
                "the denied discovery action must retain its numerical cause: {cause:?}"
            );
            assert_eq!(resources.attempted_work_actions(), maximum + 1);
            assert_eq!(resources.consumed_work_actions(), maximum);
        }
        let outcome = prepare_triangles(
            &mut scene,
            &ids,
            TrianglePreparationOptions {
                budgets: PostProcessBudgets {
                    max_work_actions: required,
                    storage_bytes: 4096,
                },
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        assert_eq!(outcome.resources().consumed_work_actions(), required);
    }
}

#[test]
fn preparation_error_releases_prework_and_keeps_original_cause_without_retained_terminal() {
    for (topology, options) in [
        (TopologyKind::TriangleList, recipe()),
        (
            TopologyKind::TriangleList,
            TrianglePreparationOptions::default(),
        ),
        (
            TopologyKind::LineList,
            TrianglePreparationOptions::default(),
        ),
    ] {
        let (mut scene, evidence) = import(Fixture {
            topology,
            ..Fixture::lists(1)
        })
        .into_parts();
        let generation = scene.generation();
        let original = field_bits(&scene);
        let target = targets(&scene)[0];
        assert_eq!(scene.primitive(target).unwrap().topology(), topology);
        let failure = prepare_triangles(
            &mut scene,
            &[target, target],
            options,
            PostProcessControl::default(),
        )
        .expect_err("duplicate selection fails before topology inspection or canonical attachment");
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        assert_eq!(field_bits(&scene), original);
        let PostProcessRunError::Rejected {
            cause: PostProcessCause::DuplicateTarget,
            resources,
            ..
        } = &failure
        else {
            panic!("duplicate rejection must retain its cause and prework evidence: {failure:?}");
        };
        assert!(resources.peak_staging_bytes() > 0);
        assert!(resources.consumed_work_actions() > 0);
        assert_eq!(
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        );
    }
}

#[test]
fn foreign_and_stale_handles_reject_before_no_effect_duplicate_selection() {
    for use_stale in [false, true] {
        let (mut scene, _) = import(Fixture::lists(1)).into_parts();
        let stale = targets(&scene)[0];
        let evidence = prepare_triangles(
            &mut scene,
            &[stale],
            recipe(),
            PostProcessControl::default(),
        )
        .unwrap();
        let (foreign, _) = import(Fixture::lists(1)).into_parts();
        let invalid = if use_stale {
            stale
        } else {
            targets(&foreign)[0]
        };
        drop(foreign);
        let generation = scene.generation();
        let original = field_bits(&scene);
        let target = targets(&scene)[0];
        let failure = prepare_triangles(
            &mut scene,
            &[target, target, invalid],
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .expect_err("invalid handles resolve before otherwise unchanged duplicate targets");
        assert_eq!(scene.generation(), generation);
        assert_eq!(field_bits(&scene), original);
        assert!(evidence.matches_scene(&scene));
        let PostProcessRunError::Rejected {
            cause:
                PostProcessCause::Target(SceneLookupError::GenerationMismatch {
                    kind: SceneEntityKind::Primitive,
                    expected,
                    actual,
                }),
            ..
        } = &failure
        else {
            panic!("the primitive lookup rejection must precede duplicate rejection: {failure:?}");
        };
        assert_eq!(*expected, generation);
        assert_eq!(*actual, invalid.generation());
    }
}

#[test]
fn caller_order_lookup_failures_precede_valid_duplicates_and_unsupported_topology() {
    let (mut scene, _) = import(Fixture {
        topology: TopologyKind::LineList,
        outer_lists: true,
        ..Fixture::lists(3)
    })
    .into_parts();
    let stale = targets(&scene)[0];
    let evidence = prepare_triangles(
        &mut scene,
        &[stale],
        recipe(),
        PostProcessControl::default(),
    )
    .unwrap();
    let generation = scene.generation();
    assert_ne!(stale.generation(), generation);
    let (foreign_scene, _) = import(Fixture::lists(1)).into_parts();
    let foreign = targets(&foreign_scene)[0];
    assert_ne!(foreign.generation(), generation);
    assert_ne!(foreign.generation(), stale.generation());
    drop(foreign_scene);
    let original_targets = targets(&scene);
    let target = original_targets[1];
    assert_eq!(
        scene.primitive(target).unwrap().topology(),
        TopologyKind::LineList
    );
    let original = field_bits(&scene);
    let options = TrianglePreparationOptions::default();
    for (requested, expected_invalid) in [
        (
            vec![target, foreign, target, stale],
            Some(foreign.generation()),
        ),
        (
            vec![target, stale, target, foreign],
            Some(stale.generation()),
        ),
        (vec![foreign], Some(foreign.generation())),
        (vec![stale], Some(stale.generation())),
        (vec![target, target], None),
        (vec![target], None),
    ] {
        let rejection = prepare_triangles(
            &mut scene,
            &requested,
            options,
            PostProcessControl::default(),
        )
        .expect_err("lookup, duplicate, and topology failures retain their priority");
        assert_eq!(scene.generation(), generation);
        assert_eq!(targets(&scene), original_targets);
        assert_eq!(field_bits(&scene), original);
        assert!(evidence.matches_scene(&scene));
        assert_eq!(
            rejection.operation(),
            PostProcessOperation::PrepareTriangles {
                input_generation: generation,
                options,
            }
        );
        let PostProcessRunError::Rejected {
            cause, resources, ..
        } = &rejection
        else {
            panic!("selection must retain its rejection and prework evidence: {rejection:?}");
        };
        if let Some(expected_invalid) = expected_invalid {
            let PostProcessCause::Target(SceneLookupError::GenerationMismatch {
                kind: SceneEntityKind::Primitive,
                expected,
                actual,
            }) = cause
            else {
                panic!(
                    "the first caller-ordered lookup failure precedes duplicate and topology checks: {cause:?}"
                )
            };
            assert_eq!(*expected, generation);
            assert_eq!(*actual, expected_invalid);
        } else if requested.len() == 2 {
            assert!(matches!(cause, PostProcessCause::DuplicateTarget));
        } else {
            assert!(matches!(
                cause,
                PostProcessCause::UnsupportedTopology(TopologyKind::LineList)
            ));
        }
        assert!(resources.consumed_work_actions() > 0);
        assert_eq!(
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        );
        if expected_invalid.is_none() && requested.len() > 1 {
            assert!(resources.peak_staging_bytes() > 0);
        } else {
            assert_eq!(resources.peak_staging_bytes(), 0);
        }
    }
}

#[test]
fn zero_face_selection_still_requires_supported_topology_and_lowering_policy() {
    use baozi_postprocess::TriangleLowering;

    for (topology, lowering, expected_unchanged) in [
        (TopologyKind::TriangleList, TriangleLowering::Lists, true),
        (TopologyKind::TriangleStrip, TriangleLowering::Lists, true),
        (TopologyKind::LineList, TriangleLowering::Lists, false),
        (
            TopologyKind::TriangleStrip,
            TriangleLowering::Preserve,
            false,
        ),
    ] {
        let (mut scene, evidence) = import(Fixture {
            topology,
            zero_faces: true,
            ..Fixture::lists(1)
        })
        .into_parts();
        let generation = scene.generation();
        let original = field_bits(&scene);
        let ids = targets(&scene);
        let primitive = scene.primitive(ids[0]).unwrap();
        assert_eq!(primitive.topology(), topology);
        assert_eq!(primitive.corner_count(), 0);
        assert_eq!(primitive.face_count(), 0);
        let result = prepare_triangles(
            &mut scene,
            &ids,
            TrianglePreparationOptions {
                lowering,
                ..Default::default()
            },
            PostProcessControl::default(),
        );
        if expected_unchanged {
            let report = result.expect("supported zero-face geometry remains unchanged");
            assert_eq!(scene.generation(), generation);
            assert_eq!(targets(&scene), ids);
            assert_eq!(field_bits(&scene), original);
            assert!(evidence.matches_scene(&scene));
            assert_eq!(
                report.disposition(),
                baozi_postprocess::PostProcessRunDisposition::Unchanged
            );
            assert!(matches!(
                report.outcome(),
                baozi_postprocess::PostProcessOutcome::Unchanged
            ));
        } else {
            let failure = result.expect_err("zero faces do not waive topology rejection");
            assert_eq!(scene.generation(), generation);
            assert_eq!(field_bits(&scene), original);
            assert!(evidence.matches_scene(&scene));
            assert!(
                matches!(
                    &failure,
                    PostProcessRunError::Rejected {
                        cause: PostProcessCause::UnsupportedTopology(actual),
                        ..
                    } if *actual == topology
                ),
                "the rejection must retain the actual topology and prework evidence: {failure:?}"
            );
        }
    }
}

fn field_bits(scene: &baozi_core::ValidatedScene) -> Vec<Vec<Vec<u64>>> {
    scene
        .meshes()
        .flat_map(|m| m.primitives())
        .map(|p| {
            p.attributes()
                .map(|a| {
                    (0..a.len())
                        .flat_map(|i| match a.element(i).unwrap() {
                            AttributeElement::F64(v) => {
                                v.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
                            }
                            AttributeElement::F32(v) => {
                                v.iter().map(|v| u64::from(v.to_bits())).collect()
                            }
                            _ => panic!("fixture float"),
                        })
                        .collect()
                })
                .collect()
        })
        .collect()
}

#[test]
fn strip_and_fan_preserve_exact_borrowed_tuple_order_sparse_domains_and_source_bits() {
    for topology in [TopologyKind::TriangleStrip, TopologyKind::TriangleFan] {
        for indexed in [false, true] {
            for degenerate in [false, true] {
                if !indexed && degenerate {
                    continue;
                }
                let (mut scene, evidence) = import(Fixture {
                    topology,
                    indexed,
                    degenerate,
                    ..Fixture::lists(2)
                })
                .into_parts();
                let ids = targets(&scene);
                let source = scene.primitive(ids[0]).unwrap();
                let expected: Vec<_> = list_vertices(source)
                    .unwrap()
                    .vertices()
                    .map(|v| (v.source_corner().index, v.source_vertex().index))
                    .collect();
                let before = field_bits(&scene);
                let space = scene.space();
                let report = prepare_triangles(
                    &mut scene,
                    &ids[..1],
                    TrianglePreparationOptions::default(),
                    PostProcessControl::default(),
                )
                .unwrap();
                assert!(!evidence.matches_scene(&scene));
                assert_eq!(scene.space(), space);
                let remap = common::first_remap(&report);
                assert_eq!(
                    remap.source_corner_origins(),
                    expected.iter().map(|v| v.0).collect::<Vec<_>>()
                );
                assert_eq!(remap.source_face_triangle_offsets(), [0, 1, 2]);
                let primitive = scene.primitive(remap.output_target()).unwrap();
                assert_eq!(
                    primitive.indices().unwrap(),
                    expected.iter().map(|v| v.1).collect::<Vec<_>>()
                );
                assert_eq!(field_bits(&scene)[1], before[1]);
                let AttributeData::DenseF64 { values, .. } = primitive.positions().unwrap().data()
                else {
                    panic!("retained width")
                };
                assert_eq!(
                    values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                    POSITIONS.map(f64::to_bits)
                );
                let corner = primitive
                    .attributes()
                    .find(|a| a.semantic() == AttributeSemanticRef::Custom("test:corner"))
                    .unwrap();
                let AttributeData::SparseF64 {
                    indices, default, ..
                } = corner.data()
                else {
                    panic!("retained sparse shape")
                };
                assert_eq!(
                    indices,
                    expected
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &(origin, _))| [0, 2]
                            .contains(&origin)
                            .then_some(i as u32))
                        .collect::<Vec<_>>()
                );
                assert_eq!(default[0].to_bits(), (-0.0_f64).to_bits());
                for (destination, &(origin, _)) in expected.iter().enumerate() {
                    let AttributeElement::F64(actual) = corner.element(destination).unwrap() else {
                        panic!()
                    };
                    assert_eq!(actual[0].to_bits(), before[0][2][origin as usize]);
                }
                let face = primitive
                    .attributes()
                    .find(|a| a.semantic() == AttributeSemanticRef::Custom("test:face"))
                    .unwrap();
                assert_eq!(face.domain(), AttributeDomain::Face);
                for (destination, &expected) in before[0][3].iter().enumerate() {
                    let AttributeElement::F64(actual) = face.element(destination).unwrap() else {
                        panic!()
                    };
                    assert_eq!(actual[0].to_bits(), expected);
                }
            }
        }
    }
}

#[test]
fn mixed_selection_retains_only_lowered_remaps_and_resolves_unchanged_siblings() {
    let (mut scene, _) = import(Fixture {
        topology: TopologyKind::TriangleStrip,
        outer_lists: true,
        ..Fixture::lists(3)
    })
    .into_parts();
    let generation = scene.generation();
    let ids = targets(&scene);
    let before = field_bits(&scene);
    let options = TrianglePreparationOptions::default();
    let report = prepare_triangles(
        &mut scene,
        &[ids[2], ids[0], ids[1]],
        options,
        PostProcessControl::default(),
    )
    .unwrap();
    let output_generation = scene.generation();
    let output_targets = targets(&scene);
    assert_ne!(output_generation, generation);
    assert!(matches!(
        report.operation(),
        baozi_postprocess::PostProcessOperation::PrepareTriangles {
            input_generation,
            options: reported,
        } if input_generation == generation && reported == options
    ));
    let effects = common::geometry(&report);
    assert_eq!(effects.selected_target_count(), ids.len());
    assert_eq!(effects.geometry_reconstruction_count(), 1);
    assert_eq!(effects.field_effects(), GeometryFieldEffects::default());
    let after = field_bits(&scene);
    for (index, &id) in ids.iter().enumerate() {
        let primitive = effects.resolve_primitive(&scene, id).unwrap();
        assert_eq!(primitive.id(), output_targets[index]);
        assert_eq!(primitive.id().generation(), output_generation);
        assert!(matches!(
            scene.primitive(id),
            Err(SceneLookupError::GenerationMismatch { .. })
        ));
    }
    for index in [0, 2] {
        assert_eq!(after[index], before[index]);
        let primitive = scene.primitive(output_targets[index]).unwrap();
        assert_eq!(primitive.topology(), TopologyKind::TriangleList);
        assert_eq!(primitive.indices(), Some(&[0, 1, 2][..]));
        assert!(
            scene
                .source_origin(primitive.metadata_owner())
                .unwrap()
                .is_none()
        );
    }
    let (foreign_scene, _) = import(Fixture::lists(3)).into_parts();
    let foreign_id = targets(&foreign_scene)[1];
    assert_eq!(
        effects.resolve_primitive(&scene, foreign_id).err(),
        Some(SceneLookupError::GenerationMismatch {
            kind: SceneEntityKind::Primitive,
            expected: generation,
            actual: foreign_id.generation(),
        })
    );
    assert_eq!(
        effects.resolve_primitive(&foreign_scene, ids[1]).err(),
        Some(SceneLookupError::GenerationMismatch {
            kind: SceneEntityKind::Primitive,
            expected: foreign_scene.generation(),
            actual: output_generation,
        })
    );
    drop(scene);
    assert_eq!(effects.remaps().len(), 1);
    let remap = common::first_remap(&report);
    assert_eq!(remap.input_target(), ids[1]);
    assert_eq!(remap.output_target(), output_targets[1]);
    assert_eq!(remap.source_corner_origins(), [0, 1, 2, 1, 3, 2]);
}

#[test]
fn scene_selection_matches_explicit_surfaces_and_retains_mixed_f64_targets() {
    for options in [
        TrianglePreparationOptions::default(),
        recipe(),
        TrianglePreparationOptions {
            tangents: TangentPolicy::Remove,
            ..recipe()
        },
    ] {
        let fixture = Fixture {
            topology: TopologyKind::TriangleStrip,
            mixed: true,
            primitives_per_mesh: Some(2),
            ..Fixture::lists(7)
        };
        let (mut scene, _) = import(fixture).into_parts();
        let (mut explicit, _) = import(fixture).into_parts();
        let ids = targets(&scene);
        let before = field_bits(&scene);
        let explicit_inputs = targets(&explicit);
        let explicit_report = prepare_triangles(
            &mut explicit,
            &[explicit_inputs[3], explicit_inputs[2]],
            options,
            PostProcessControl::default(),
        )
        .unwrap();
        let report =
            prepare_scene_triangles(&mut scene, options, PostProcessControl::default()).unwrap();
        assert_ne!(scene.generation(), ids[0].generation());
        assert!(report.matches_scene(&scene));
        assert_eq!(scene.mesh_count(), 4);
        let after = field_bits(&scene);
        assert_eq!(after, field_bits(&explicit));
        let effects = common::geometry(&report);
        let explicit_effects = common::geometry(&explicit_report);
        assert_eq!(effects.selected_target_count(), ids.len());
        assert_eq!(explicit_effects.selected_target_count(), 2);
        assert_eq!(effects.geometry_reconstruction_count(), 1);
        let writes_normals = options.normals.is_some();
        let writes_tangents = matches!(options.tangents, TangentPolicy::Generate(_));
        let expected_fields = GeometryFieldEffects {
            normal_writes: 2 * usize::from(writes_normals),
            tangent_writes: 2 * usize::from(writes_tangents),
            ..Default::default()
        };
        assert_eq!(effects.field_effects(), expected_fields);
        assert_eq!(explicit_effects.field_effects(), expected_fields);
        let output_ids = targets(&scene);
        let explicit_output_ids = targets(&explicit);
        assert_eq!(effects.remaps().len(), 1);
        assert_eq!(explicit_effects.remaps().len(), 1);
        let remap = common::first_remap(&report);
        let explicit_remap = common::first_remap(&explicit_report);
        assert_eq!(remap.input_target(), ids[2]);
        assert_eq!(remap.output_target(), output_ids[2]);
        assert_eq!(explicit_remap.input_target(), explicit_inputs[2]);
        assert_eq!(explicit_remap.output_target(), explicit_output_ids[2]);
        assert_eq!(
            remap.source_corner_origins(),
            explicit_remap.source_corner_origins()
        );
        assert_eq!(
            remap.source_face_triangle_offsets(),
            explicit_remap.source_face_triangle_offsets()
        );
        for (index, &id) in ids.iter().enumerate() {
            let primitive = effects.resolve_primitive(&scene, id).unwrap();
            assert_eq!(primitive.id(), output_ids[index]);
            assert_eq!(primitive.id().generation(), scene.generation());
            let expected = explicit.primitive(explicit_output_ids[index]).unwrap();
            assert_eq!(primitive.topology(), expected.topology());
            assert_eq!(primitive.indices(), expected.indices());
            assert!(primitive.attributes().all(|attribute| matches!(
                attribute.data(),
                AttributeData::DenseF64 { .. } | AttributeData::SparseF64 { .. }
            )));
            if matches!(index, 2 | 3) {
                for (semantic, domain, written) in [
                    (
                        AttributeSemanticRef::Normal,
                        AttributeDomain::Face,
                        writes_normals,
                    ),
                    (
                        AttributeSemanticRef::Tangent,
                        AttributeDomain::Corner,
                        writes_tangents,
                    ),
                ] {
                    let attribute = primitive
                        .attribute(semantic, domain)
                        .map(|attribute| attribute.id());
                    let expected_attribute = expected
                        .attribute(semantic, domain)
                        .map(|attribute| attribute.id());
                    assert_eq!(attribute.is_some(), written);
                    assert_eq!(
                        attribute.map(|id| id.local()),
                        expected_attribute.map(|id| id.local())
                    );
                    if let Some(attribute) = attribute {
                        let expected_attribute = expected_attribute.unwrap();
                        assert_eq!(attribute.primitive(), primitive.id());
                        assert_eq!(expected_attribute.primitive(), expected.id());
                        assert_eq!(scene.attribute(attribute).unwrap().semantic(), semantic);
                        assert_eq!(
                            explicit.attribute(expected_attribute).unwrap().semantic(),
                            semantic
                        );
                    }
                }
            } else {
                assert_eq!(after[index], before[index]);
                assert!(primitive.normals(AttributeDomain::Vertex).is_some());
                assert!(
                    primitive
                        .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Vertex)
                        .is_some()
                );
            }
        }
    }
}

#[test]
fn scene_selection_empty_and_non_surfaces_preserve_authored_fields_without_storage() {
    for (count, topology) in [
        (0, TopologyKind::TriangleList),
        (3, TopologyKind::Points),
        (3, TopologyKind::LineList),
        (3, TopologyKind::LineStrip),
        (3, TopologyKind::LineLoop),
    ] {
        let (mut scene, evidence) = import(Fixture {
            topology,
            winding: FrontFaceWinding::Unknown,
            ..Fixture::lists(count)
        })
        .into_parts();
        let generation = scene.generation();
        let original_ids = targets(&scene);
        let original = field_bits(&scene);
        let report = prepare_scene_triangles(
            &mut scene,
            TrianglePreparationOptions {
                lowering: baozi_postprocess::TriangleLowering::Preserve,
                tangents: TangentPolicy::Remove,
                orientation: NormalOrientation::SceneFrontFace {
                    assume_unknown: None,
                },
                budgets: PostProcessBudgets {
                    storage_bytes: 0,
                    max_work_actions: 0,
                },
                ..recipe()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        assert_eq!(targets(&scene), original_ids);
        assert_eq!(field_bits(&scene), original);
        assert_eq!(
            report.disposition(),
            baozi_postprocess::PostProcessRunDisposition::Unchanged
        );
        assert!(matches!(
            report.outcome(),
            baozi_postprocess::PostProcessOutcome::Unchanged
        ));
        let resources = report.resources();
        assert_eq!(resources.attempted_work_actions(), 0);
        assert_eq!(resources.consumed_work_actions(), 0);
        assert_eq!(resources.peak_staging_bytes(), 0);
        let token = PostProcessCancellationToken::new();
        token.cancel();
        let error = prepare_scene_triangles(
            &mut scene,
            recipe(),
            PostProcessControl::default().with_cancellation(token),
        )
        .unwrap_err();
        assert_eq!(scene.generation(), generation);
        let PostProcessRunError::Rejected {
            cause:
                PostProcessCause::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal,
                }),
            resources,
            ..
        } = &error
        else {
            panic!("empty and non-surface Scenes must observe signal cancellation: {error:?}");
        };
        assert_eq!(resources.attempted_work_actions(), 0);
    }
}

#[test]
fn scene_selection_preserved_lists_and_non_surfaces_need_no_work_or_storage() {
    for zero_faces in [false, true] {
        let (mut scene, evidence) = import(Fixture {
            mixed: true,
            zero_faces,
            primitives_per_mesh: Some(2),
            ..Fixture::lists(7)
        })
        .into_parts();
        let generation = scene.generation();
        let original_ids = targets(&scene);
        let original = field_bits(&scene);
        assert_eq!(
            scene
                .meshes()
                .flat_map(|mesh| mesh.primitives().map(|primitive| primitive.topology()))
                .collect::<Vec<_>>(),
            [
                TopologyKind::Points,
                TopologyKind::LineList,
                TopologyKind::TriangleList,
                TopologyKind::TriangleList,
                TopologyKind::LineStrip,
                TopologyKind::LineLoop,
                TopologyKind::Points,
            ]
        );
        let options = TrianglePreparationOptions {
            lowering: baozi_postprocess::TriangleLowering::Preserve,
            budgets: PostProcessBudgets {
                max_work_actions: 0,
                storage_bytes: 0,
            },
            ..Default::default()
        };
        let report = prepare_scene_triangles(&mut scene, options, PostProcessControl::default())
            .expect("the immutable topology summary removes all unchanged discovery work");
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        assert_eq!(targets(&scene), original_ids);
        assert_eq!(field_bits(&scene), original);
        assert_eq!(
            report.disposition(),
            baozi_postprocess::PostProcessRunDisposition::Unchanged
        );
        assert!(matches!(
            report.outcome(),
            baozi_postprocess::PostProcessOutcome::Unchanged
        ));
        let resources = report.resources();
        assert_eq!(resources.attempted_work_actions(), 0);
        assert_eq!(resources.consumed_work_actions(), 0);
        assert_eq!(resources.peak_staging_bytes(), 0);

        let token = PostProcessCancellationToken::new();
        token.cancel();
        let error = prepare_scene_triangles(
            &mut scene,
            options,
            PostProcessControl::default().with_cancellation(token),
        )
        .expect_err("zero discovery work still polls the initial control checkpoint");
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        assert_eq!(targets(&scene), original_ids);
        assert_eq!(field_bits(&scene), original);
        let PostProcessRunError::Rejected {
            cause:
                PostProcessCause::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal,
                }),
            resources,
            ..
        } = &error
        else {
            panic!("the summary fast path must retain its cancellation and evidence: {error:?}");
        };
        assert_eq!(resources.attempted_work_actions(), 0);
        assert_eq!(resources.consumed_work_actions(), 0);
        assert_eq!(resources.peak_staging_bytes(), 0);
    }
}

#[test]
fn scene_selection_exact_real_work_and_one_short_budgets_keep_atomicity() {
    for changed in [false, true] {
        let fixture = Fixture {
            topology: if changed {
                TopologyKind::TriangleStrip
            } else {
                TopologyKind::TriangleList
            },
            mixed: true,
            primitives_per_mesh: Some(2),
            ..Fixture::lists(7)
        };
        let (mut baseline, _) = import(fixture).into_parts();
        let report = prepare_scene_triangles(
            &mut baseline,
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .unwrap();
        let required = report.resources().consumed_work_actions();
        assert_eq!(report.resources().attempted_work_actions(), required);
        if !changed {
            assert_eq!(required, 0, "the summary removes the unchanged scan");
            assert_eq!(
                report.disposition(),
                baozi_postprocess::PostProcessRunDisposition::Unchanged
            );
            assert!(matches!(
                report.outcome(),
                baozi_postprocess::PostProcessOutcome::Unchanged
            ));
            continue;
        }
        assert!(required > 0);
        for maximum in [required, required - 1] {
            let (mut scene, evidence) = import(fixture).into_parts();
            let generation = scene.generation();
            let original = field_bits(&scene);
            let result = prepare_scene_triangles(
                &mut scene,
                TrianglePreparationOptions {
                    budgets: PostProcessBudgets {
                        max_work_actions: maximum,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                PostProcessControl::default(),
            );
            if maximum == required {
                let report = result.expect("the exact total of real work actions fits");
                assert_eq!(scene.generation() != generation, changed);
                assert_eq!(report.resources().attempted_work_actions(), required);
                assert_eq!(report.resources().consumed_work_actions(), required);
            } else {
                let error = result.expect_err("one fewer actual work action must reject");
                assert_eq!(scene.generation(), generation);
                assert!(evidence.matches_scene(&scene));
                assert_eq!(field_bits(&scene), original);
                let PostProcessRunError::Rejected {
                    cause:
                        PostProcessCause::Runtime(StoreRuntimeError::Ledger(
                            LedgerCause::LimitExceeded {
                                dimension: PostProcessDimension::Work,
                                class: CounterClass::Attempted,
                                value,
                                limit,
                            },
                        )),
                    resources,
                    ..
                } = &error
                else {
                    panic!(
                        "the denied action must retain its ledger cause and evidence: {error:?}"
                    );
                };
                assert_eq!(*value, *limit + 1);
                assert_eq!(resources.attempted_work_actions(), maximum + 1);
                assert_eq!(resources.consumed_work_actions(), maximum);
            }
        }
    }
}

#[test]
fn cross_mesh_subsets_preserve_remap_order_and_unchanged_primitives() {
    for requested_indices in [[5, 3, 2, 0], [3, 0, 5, 2]] {
        let (mut scene, evidence) = import(Fixture {
            primitives_per_mesh: Some(3),
            topology: TopologyKind::TriangleStrip,
            outer_lists: true,
            ..Fixture::lists(6)
        })
        .into_parts();
        assert_eq!(scene.mesh_count(), 2);
        assert!(scene.meshes().all(|mesh| mesh.primitive_count() == 3));
        let generation = scene.generation();
        let space = scene.space();
        let ids = targets(&scene);
        assert_ne!(ids[0], ids[3]);
        assert_ne!(ids[2], ids[5]);
        assert_ne!(ids[0].logical_mesh(), ids[3].logical_mesh());
        let before = field_bits(&scene);
        let selected_indices = [0, 2, 3, 5];
        let requested = requested_indices.map(|index| ids[index]);
        let report = prepare_triangles(
            &mut scene,
            &requested,
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .unwrap();
        let output_generation = scene.generation();
        let output_targets = targets(&scene);
        assert_ne!(output_generation, generation);
        assert!(!evidence.matches_scene(&scene));
        assert!(report.matches_scene(&scene));
        assert_eq!(scene.space(), space);
        assert_eq!(scene.mesh_count(), 2);
        assert!(scene.meshes().all(|mesh| mesh.primitive_count() == 3));
        assert_eq!(output_targets.len(), ids.len());
        let after = field_bits(&scene);
        for index in [0, 1, 4, 5] {
            assert_eq!(after[index], before[index]);
            let primitive = scene.primitive(output_targets[index]).unwrap();
            let unchanged_list = matches!(index, 0 | 5);
            assert_eq!(
                primitive.topology(),
                if unchanged_list {
                    TopologyKind::TriangleList
                } else {
                    TopologyKind::TriangleStrip
                }
            );
            assert_eq!(
                primitive.indices().unwrap(),
                if unchanged_list {
                    &[0, 1, 2][..]
                } else {
                    &[0, 1, 2, 3][..]
                }
            );
            assert!(
                scene
                    .source_origin(primitive.metadata_owner())
                    .unwrap()
                    .is_none()
            );
        }
        let origins = [0, 1, 2, 1, 3, 2];
        let lowered_indices = [2, 3];
        for index in lowered_indices {
            let primitive = scene.primitive(output_targets[index]).unwrap();
            assert_eq!(primitive.topology(), TopologyKind::TriangleList);
            assert_eq!(primitive.indices().unwrap(), origins);
            assert_eq!(primitive.corner_count(), 6);
            assert_eq!(primitive.face_count(), 2);
            assert_eq!(after[index][0], before[index][0]);
            assert_eq!(after[index][1], before[index][1]);
            assert_eq!(
                after[index][2],
                origins.map(|origin| before[index][2][origin as usize])
            );
            assert_eq!(after[index][3], before[index][3]);
        }
        for &id in &ids {
            let Err(baozi_core::SceneLookupError::GenerationMismatch {
                expected, actual, ..
            }) = scene.primitive(id)
            else {
                panic!("every original target becomes stale after the shared publication")
            };
            assert_eq!(expected, output_generation);
            assert_eq!(actual, generation);
        }
        let effects = common::geometry(&report);
        assert_eq!(effects.selected_target_count(), selected_indices.len());
        assert_eq!(effects.geometry_reconstruction_count(), 1);
        assert_eq!(effects.reconstructed_primitive_count(), 2);
        assert_eq!(effects.field_effects(), GeometryFieldEffects::default());
        for index in selected_indices {
            assert_eq!(
                effects.resolve_primitive(&scene, ids[index]).unwrap().id(),
                output_targets[index]
            );
        }
        let resources = report.resources();
        assert!(resources.consumed_work_actions() > 0);
        assert_eq!(
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        );
        drop(scene);
        let remaps = effects.remaps();
        assert_eq!(remaps.len(), lowered_indices.len());
        for (remap, index) in remaps.zip(lowered_indices) {
            assert_eq!(remap.input_target(), ids[index]);
            assert_eq!(remap.output_target(), output_targets[index]);
            assert_eq!(remap.input_target().generation(), generation);
            assert_eq!(remap.output_target().generation(), output_generation);
            assert_eq!(remap.source_corner_origins(), origins);
            assert_eq!(remap.source_face_triangle_offsets(), [0, 1, 2]);
        }
    }
}

#[test]
fn batch_matches_actual_single_target_lowering_normal_and_tangent_semantics() {
    for topology in [
        TopologyKind::TriangleList,
        TopologyKind::TriangleStrip,
        TopologyKind::TriangleFan,
    ] {
        let fixture = Fixture {
            topology,
            ..Fixture::lists(4)
        };
        let (mut batch, _) = import(fixture).into_parts();
        let (mut singles, _) = import(fixture).into_parts();
        let attribute_count = batch.attribute_count();
        let inputs = targets(&batch);
        let selected = inputs.iter().rev().copied().collect::<Vec<_>>();
        let report = prepare_triangles(
            &mut batch,
            &selected,
            recipe(),
            PostProcessControl::default(),
        )
        .unwrap();
        let effects = common::geometry(&report);
        assert_eq!(effects.selected_target_count(), 4);
        assert_eq!(batch.attribute_count(), attribute_count + 8);
        assert_eq!(
            effects.field_effects(),
            GeometryFieldEffects {
                normal_writes: 4,
                tangent_writes: 4,
                ..Default::default()
            }
        );
        let outputs = targets(&batch);
        for (index, &input) in inputs.iter().enumerate() {
            let primitive = effects.resolve_primitive(&batch, input).unwrap();
            let output = outputs[index];
            assert_eq!(primitive.id(), output);
            let normal = output.attribute(1);
            let tangent = output.attribute(2);
            assert_eq!(
                primitive.normals(AttributeDomain::Face).unwrap().id(),
                normal
            );
            assert_eq!(
                primitive
                    .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
                    .unwrap()
                    .id(),
                tangent
            );
            assert_eq!(
                batch.attribute(normal).unwrap().semantic(),
                AttributeSemanticRef::Normal
            );
            assert_eq!(
                batch.attribute(tangent).unwrap().semantic(),
                AttributeSemanticRef::Tangent
            );
        }
        for i in 0..4 {
            let id = targets(&singles)[i];
            triangulate_primitive(&mut singles, id, PostProcessControl::default()).unwrap();
            assert!(singles.topologies().contains(TopologyKind::TriangleList));
            if topology != TopologyKind::TriangleList {
                assert_eq!(singles.topologies().contains(topology), i + 1 < 4);
            }
            let id = targets(&singles)[i];
            generate_normals(
                &mut singles,
                id,
                recipe().normals.unwrap(),
                recipe().tangents,
                PostProcessControl::default(),
            )
            .unwrap();
        }
        assert_eq!(field_bits(&batch), field_bits(&singles));
        assert_eq!(batch.attribute_count(), singles.attribute_count());
        for (batch, single) in batch
            .meshes()
            .flat_map(|m| m.primitives())
            .zip(singles.meshes().flat_map(|m| m.primitives()))
        {
            assert_eq!(batch.topology(), single.topology());
            assert_eq!(batch.indices(), single.indices());
            assert_eq!(batch.corner_count(), single.corner_count());
            assert_eq!(batch.face_count(), single.face_count());
        }
        drop(batch);
        drop(singles);
        let remaps = effects.remaps();
        let origins = match topology {
            TopologyKind::TriangleList => {
                assert_eq!(remaps.len(), 0);
                continue;
            }
            TopologyKind::TriangleStrip => [0, 1, 2, 1, 3, 2],
            TopologyKind::TriangleFan => [1, 2, 0, 2, 3, 0],
            _ => unreachable!(),
        };
        assert_eq!(remaps.len(), inputs.len());
        for (index, remap) in remaps.enumerate() {
            assert_eq!(remap.input_target(), inputs[index]);
            assert_eq!(remap.output_target(), outputs[index]);
            assert!(remap.preserves_source_fields());
            assert_eq!(remap.source_corner_origins(), origins);
            assert_eq!(remap.source_face_triangle_offsets(), [0, 1, 2]);
        }
    }
    let (mut scene, _) = import(Fixture {
        topology: TopologyKind::TriangleFan,
        ..Fixture::lists(1)
    })
    .into_parts();
    let id = targets(&scene)[0];
    let lowered = triangulate_primitive(&mut scene, id, PostProcessControl::default()).unwrap();
    drop(scene);
    assert_eq!(
        common::first_remap(&lowered).source_corner_origins(),
        [1, 2, 0, 2, 3, 0]
    );
    let preparation = common::geometry(&lowered);
    assert_eq!(preparation.geometry_reconstruction_count(), 1);
}

#[test]
fn single_target_reconstruction_keeps_work_and_storage_independent_of_other_primitives() {
    fn payload_addresses(scene: &baozi_core::ValidatedScene) -> Vec<Vec<[usize; 3]>> {
        scene
            .meshes()
            .flat_map(|mesh| mesh.primitives())
            .map(|primitive| {
                primitive
                    .attributes()
                    .filter(|attribute| attribute.semantic() != AttributeSemanticRef::Normal)
                    .map(|attribute| match attribute.data() {
                        AttributeData::DenseF64 { values, .. } => [values.as_ptr() as usize, 0, 0],
                        AttributeData::SparseF64 {
                            indices,
                            values,
                            default,
                            ..
                        } => [
                            indices.as_ptr() as usize,
                            values.as_ptr() as usize,
                            default.as_ptr() as usize,
                        ],
                        _ => panic!("the fixture retains F64 fields"),
                    })
                    .collect()
            })
            .collect()
    }

    let mut baseline = None;
    for count in [1, 32, 512] {
        for selected in [0, count - 1] {
            let (mut scene, _) = import(Fixture::lists(count)).into_parts();
            let generation = scene.generation();
            let ids = targets(&scene);
            let addresses = payload_addresses(&scene);
            let before = field_bits(&scene);
            let report = generate_normals(
                &mut scene,
                ids[selected],
                NormalOptions {
                    mode: NormalMode::Flat,
                    existing: ExistingNormals::Replace,
                },
                TangentPolicy::Preserve,
                PostProcessControl::default(),
            )
            .unwrap();
            let evidence = common::geometry(&report);
            assert_eq!(evidence.reconstructed_primitive_count(), 1);
            assert_eq!(evidence.selected_target_count(), 1);
            assert_eq!(
                evidence.field_effects(),
                GeometryFieldEffects {
                    normal_writes: 1,
                    ..Default::default()
                }
            );
            let primitive = evidence.resolve_primitive(&scene, ids[selected]).unwrap();
            let output = primitive.id();
            assert_ne!(scene.generation(), generation);
            assert_eq!(output.generation(), scene.generation());
            assert_eq!(payload_addresses(&scene), addresses);
            let after = field_bits(&scene);
            for index in 0..count {
                if index != selected {
                    assert_eq!(after[index], before[index]);
                    assert!(
                        scene
                            .meshes()
                            .next()
                            .unwrap()
                            .primitives()
                            .nth(index)
                            .unwrap()
                            .normals(AttributeDomain::Corner)
                            .is_none()
                    );
                    assert!(
                        scene
                            .meshes()
                            .next()
                            .unwrap()
                            .primitives()
                            .nth(index)
                            .unwrap()
                            .normals(AttributeDomain::Face)
                            .is_none()
                    );
                }
            }
            let normal = primitive.normals(AttributeDomain::Face).unwrap();
            assert_eq!(normal.len(), 1);
            assert!(primitive.normals(AttributeDomain::Corner).is_none());
            assert_eq!(normal.id(), output.attribute(1));
            assert!((0..normal.len()).all(|index| {
                matches!(normal.element(index), Some(AttributeElement::F64(values)) if values == [0.0, 0.0, 1.0])
            }));
            let resources = (
                report.resources().consumed_work_actions(),
                report.resources().peak_live_bytes(),
                evidence.reconstruction_work_items(),
            );
            if let Some(expected) = baseline {
                assert_eq!(resources, expected, "count={count}, selected={selected}");
            } else {
                baseline = Some(resources);
            }
        }
    }
}

#[test]
fn single_normal_edit_does_not_scan_unrelated_entity_metadata() {
    let mut baseline = None;
    for count in [1, 32, 512] {
        for selected in [0, count - 1] {
            let (mut scene, _) = import(Fixture {
                owner_metadata: true,
                ..Fixture::lists(count)
            })
            .into_parts();
            let target = targets(&scene)[selected];
            let report = generate_normals(
                &mut scene,
                target,
                NormalOptions {
                    mode: NormalMode::Flat,
                    existing: ExistingNormals::Replace,
                },
                TangentPolicy::Preserve,
                PostProcessControl::default(),
            )
            .unwrap();
            let evidence = common::geometry(&report);
            assert_eq!(evidence.reconstructed_primitive_count(), 1);
            let work = report.resources().consumed_work_actions();
            let peak = report.resources().peak_live_bytes();
            if let Some((first_work, first_peak)) = baseline {
                assert!(
                    work <= first_work + 64,
                    "unrelated metadata work: count={count}, selected={selected}, work={work}, baseline={first_work}"
                );
                assert_eq!(peak, first_peak);
            } else {
                baseline = Some((work, peak));
            }
            let entries = scene.metadata_entries().collect::<Vec<_>>();
            assert_eq!(entries.len(), count * 2);
            for (index, entry) in entries.iter().enumerate() {
                let baozi_core::MetadataOwnerRef::Entity(owner) = entry.owner() else {
                    panic!("the authored metadata belongs to a primitive");
                };
                assert_eq!(
                    owner.descriptor(),
                    baozi_core::SceneProfileOwner::Primitive((index / 2) as u32)
                );
                assert_eq!(
                    entry.key(),
                    ["test:primitive-ordinal", "test:primitive-tag"][index % 2]
                );
                assert!(matches!(
                    entry.value(),
                    baozi_core::MetadataValueRef::U64(value) if value == index as u64
                ));
            }
        }
    }
}

#[test]
fn fixed_primitive_reconstruction_is_linear_at_32_128_512_and_publishes_once() {
    let mut previous = None;
    for count in [32, 128, 512] {
        let (mut scene, _) = import(Fixture::lists(count)).into_parts();
        let generation = scene.generation();
        let ids = targets(&scene);
        let report =
            prepare_triangles(&mut scene, &ids, recipe(), PostProcessControl::default()).unwrap();
        let proof = common::geometry(&report);
        assert_eq!(proof.selected_target_count(), count);
        assert_eq!(proof.geometry_reconstruction_count(), 1);
        assert_eq!(proof.reconstructed_primitive_count(), count);
        assert_ne!(scene.generation(), generation);
        for input in ids {
            let output = proof.resolve_primitive(&scene, input).unwrap().id();
            assert_eq!(input.generation(), generation);
            assert_eq!(output.generation(), scene.generation());
        }
        if let Some((old_work, old_reconstruction)) = previous {
            assert!(report.resources().consumed_work_actions() <= old_work * 6);
            assert!(proof.reconstruction_work_items() <= old_reconstruction * 4 + 32);
        }
        previous = Some((
            report.resources().consumed_work_actions(),
            proof.reconstruction_work_items(),
        ));
    }
}

#[test]
fn later_target_failure_and_limits_return_exact_original_generation_and_payload() {
    let (mut baseline, _) = import(Fixture::lists(8)).into_parts();
    let ids = targets(&baseline);
    let baseline =
        prepare_triangles(&mut baseline, &ids, recipe(), PostProcessControl::default()).unwrap();
    let tight_storage = baseline.resources().peak_live_bytes() - 1;
    let tight_work = baseline.resources().attempted_work_actions() - 1;
    drop(baseline);
    for budgets in [
        None,
        Some(PostProcessBudgets {
            max_work_actions: PostProcessBudgets::default().max_work_actions,
            storage_bytes: tight_storage,
        }),
        Some(PostProcessBudgets {
            max_work_actions: tight_work,
            storage_bytes: PostProcessBudgets::default().storage_bytes,
        }),
    ] {
        let (mut scene, evidence) = import(Fixture {
            late_bad_uv: budgets.is_none(),
            ..Fixture::lists(8)
        })
        .into_parts();
        let generation = scene.generation();
        let original = field_bits(&scene);
        let ids = targets(&scene);
        let mut options = recipe();
        if let Some(b) = budgets {
            options.budgets = b;
        }
        let failure = prepare_triangles(&mut scene, &ids, options, PostProcessControl::default())
            .unwrap_err();
        assert_eq!(scene.generation(), generation);
        assert_eq!(field_bits(&scene), original);
        assert!(evidence.matches_scene(&scene));
        let PostProcessRunError::Rejected { resources, .. } = &failure else {
            panic!("a started transaction must retain real terminal evidence: {failure:?}");
        };
        // Attempted includes the denied envelope; no work from it may complete.
        assert!(resources.attempted_work_actions() >= resources.consumed_work_actions());
        assert!(resources.consumed_work_actions() <= options.budgets.max_work_actions);
    }
}

#[test]
fn pre_cancelled_selection_preserves_the_original_scene() {
    for (count, empty, options) in [
        (8, false, recipe()),
        (8, true, TrianglePreparationOptions::default()),
        (8, false, TrianglePreparationOptions::default()),
        (1, false, recipe()),
        (1, false, TrianglePreparationOptions::default()),
    ] {
        let (mut scene, evidence) = import(Fixture::lists(count)).into_parts();
        let generation = scene.generation();
        let original_targets = targets(&scene);
        let ids = if empty {
            &[][..]
        } else {
            original_targets.as_slice()
        };
        let original = field_bits(&scene);
        let token = PostProcessCancellationToken::new();
        token.cancel();
        let failure = prepare_triangles(
            &mut scene,
            ids,
            options,
            PostProcessControl::default().with_cancellation(token),
        )
        .unwrap_err();
        assert_eq!(scene.generation(), generation);
        assert_eq!(targets(&scene), original_targets);
        assert_eq!(field_bits(&scene), original);
        assert!(evidence.matches_scene(&scene));
        let PostProcessRunError::Rejected {
            cause:
                PostProcessCause::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal,
                }),
            resources,
            ..
        } = &failure
        else {
            panic!("pre-cancellation must retain its signal cause and evidence: {failure:?}");
        };
        assert_eq!(resources.attempted_work_actions(), 0);
        assert_eq!(resources.consumed_work_actions(), 0);
    }
}

#[test]
fn orientation_changes_normals_and_tangent_w_without_reordering_or_relabeling_scene_space() {
    for winding in [
        FrontFaceWinding::Clockwise,
        FrontFaceWinding::CounterClockwise,
        FrontFaceWinding::Unknown,
    ] {
        for assume in [
            None,
            Some(FrontFaceWinding::Clockwise),
            Some(FrontFaceWinding::CounterClockwise),
        ] {
            let (mut scene, _) = import(Fixture {
                winding,
                ..Fixture::lists(1)
            })
            .into_parts();
            let space = scene.space();
            let ids = targets(&scene);
            let result = prepare_triangles(
                &mut scene,
                &ids,
                TrianglePreparationOptions {
                    orientation: NormalOrientation::SceneFrontFace {
                        assume_unknown: assume,
                    },
                    ..recipe()
                },
                PostProcessControl::default(),
            );
            if winding == FrontFaceWinding::Unknown && assume.is_none() {
                assert!(result.is_err());
                continue;
            }
            let report = result.unwrap();
            assert_eq!(scene.space(), space);
            let primitive = common::geometry(&report)
                .resolve_primitive(&scene, ids[0])
                .unwrap();
            assert_eq!(primitive.indices(), Some(&[0, 1, 2][..]));
            let selected = if winding == FrontFaceWinding::Unknown {
                assume.unwrap()
            } else {
                winding
            };
            let sign = if selected == FrontFaceWinding::Clockwise {
                -1.0
            } else {
                1.0
            };
            let AttributeElement::F64(normal) = primitive
                .normals(AttributeDomain::Face)
                .unwrap()
                .element(0)
                .unwrap()
            else {
                panic!()
            };
            let AttributeElement::F64(tangent) = primitive
                .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
                .unwrap()
                .element(0)
                .unwrap()
            else {
                panic!()
            };
            assert_eq!(normal[2], sign);
            assert_eq!(tangent[3], sign);
        }
    }
}

#[test]
fn whole_scene_winding_and_reflection_before_preparation_keep_expected_frames() {
    for winding in [
        FrontFaceWinding::Clockwise,
        FrontFaceWinding::CounterClockwise,
    ] {
        for target_winding in [
            FrontFaceWinding::Clockwise,
            FrontFaceWinding::CounterClockwise,
        ] {
            for handedness in [baozi_core::Handedness::Right, baozi_core::Handedness::Left] {
                let (mut scene, _) = import(Fixture {
                    custom: false,
                    winding,
                    ..Fixture::lists(1)
                })
                .into_parts();
                let target = baozi_core::TargetSpace::try_new(
                    handedness,
                    baozi_core::Axis::PositiveY,
                    baozi_core::Axis::NegativeZ,
                    1.0,
                    target_winding,
                )
                .unwrap();
                let conversion = baozi_postprocess::convert_scene_space(
                    &mut scene,
                    baozi_postprocess::SpaceConversionOptions {
                        target,
                        source_assumptions: None,
                        ..Default::default()
                    },
                    PostProcessControl::default(),
                )
                .unwrap();
                let reflected = handedness == baozi_core::Handedness::Left;
                let reversed = reflected ^ (winding != target_winding);
                let indices = if reversed { [0, 2, 1] } else { [0, 1, 2] };
                let space = scene.space();
                let ids = targets(&scene);
                assert_eq!(scene.primitive(ids[0]).unwrap().indices().unwrap(), indices);
                let report = prepare_triangles(
                    &mut scene,
                    &ids,
                    TrianglePreparationOptions {
                        orientation: NormalOrientation::SceneFrontFace {
                            assume_unknown: None,
                        },
                        ..recipe()
                    },
                    PostProcessControl::default(),
                )
                .unwrap();
                assert_eq!(scene.space(), space);
                assert_eq!(space.front_face_winding, target_winding);
                assert_eq!(space.handedness, handedness);
                assert!(!conversion.matches_scene(&scene));
                let primitive = common::geometry(&report)
                    .resolve_primitive(&scene, ids[0])
                    .unwrap();
                assert_eq!(primitive.indices().unwrap(), indices);
                let normal_sign = if winding == FrontFaceWinding::Clockwise {
                    -1.0
                } else {
                    1.0
                };
                let tangent_sign = if reflected { -1.0 } else { 1.0 };
                let normals = primitive.normals(AttributeDomain::Face).unwrap();
                assert_eq!(normals.len(), 1);
                for corner in 0..3 {
                    let AttributeElement::F64(normal) = normals.element(0).unwrap() else {
                        panic!()
                    };
                    let AttributeElement::F64(tangent) = primitive
                        .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
                        .unwrap()
                        .element(corner)
                        .unwrap()
                    else {
                        panic!()
                    };
                    assert_eq!(normal, [0.0, 0.0, normal_sign]);
                    assert_eq!(
                        tangent,
                        [tangent_sign, 0.0, 0.0, normal_sign * tangent_sign]
                    );
                }
            }
        }
    }
}

#[test]
fn single_normal_call_reports_generated_tangent_and_tangent_only_replacement_truthfully() {
    let (mut scene, _) = import(Fixture::lists(1)).into_parts();
    let input = targets(&scene)[0];
    let tangent = TangentOptions::new(AttributeDomain::Face, 0, AttributeDomain::Vertex);
    let normal_report = generate_normals(
        &mut scene,
        input,
        recipe().normals.unwrap(),
        TangentPolicy::Generate(tangent),
        PostProcessControl::default(),
    )
    .unwrap();
    let normal_geometry = common::geometry(&normal_report);
    assert_eq!(normal_geometry.geometry_reconstruction_count(), 1);
    assert_eq!(normal_geometry.remaps().len(), 0);
    assert_eq!(
        normal_geometry.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            tangent_writes: 1,
            ..Default::default()
        }
    );
    let primitive = normal_geometry.resolve_primitive(&scene, input).unwrap();
    let target = primitive.id();
    let normal_id = primitive.normals(AttributeDomain::Face).unwrap().id();
    let tangent_id = primitive
        .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
        .unwrap()
        .id();
    assert_eq!(normal_id, target.attribute(1));
    assert_eq!(tangent_id, target.attribute(2));
    assert_eq!(
        scene.attribute(normal_id).unwrap().semantic(),
        AttributeSemanticRef::Normal
    );
    assert_eq!(
        scene.attribute(tangent_id).unwrap().semantic(),
        AttributeSemanticRef::Tangent
    );
    let before = field_bits(&scene);
    let report = generate_normals(
        &mut scene,
        target,
        NormalOptions::default(),
        TangentPolicy::Generate(TangentOptions {
            existing: baozi_postprocess::ExistingTangents::Replace,
            ..tangent
        }),
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(
        report.disposition(),
        baozi_postprocess::PostProcessRunDisposition::Changed
    );
    assert!(matches!(
        report.outcome(),
        baozi_postprocess::PostProcessOutcome::Geometry(_)
    ));
    let tangent_geometry = common::geometry(&report);
    assert_eq!(tangent_geometry.remaps().len(), 0);
    assert_eq!(
        tangent_geometry.field_effects(),
        GeometryFieldEffects {
            tangent_writes: 1,
            tangent_replacements: 1,
            ..Default::default()
        }
    );
    let primitive = tangent_geometry.resolve_primitive(&scene, target).unwrap();
    let output = primitive.id();
    assert_ne!(output.generation(), target.generation());
    assert_eq!(output.generation(), scene.generation());
    let replacement_tangent = primitive
        .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
        .unwrap()
        .id();
    assert_eq!(
        primitive.normals(AttributeDomain::Face).unwrap().id(),
        output.attribute(1)
    );
    assert_eq!(replacement_tangent, output.attribute(2));
    assert_eq!(
        scene.attribute(replacement_tangent).unwrap().semantic(),
        AttributeSemanticRef::Tangent
    );
    assert_eq!(
        normal_geometry.resolve_primitive(&scene, input).err(),
        Some(SceneLookupError::GenerationMismatch {
            kind: SceneEntityKind::Primitive,
            expected: scene.generation(),
            actual: target.generation(),
        })
    );
    for attribute in [normal_id, tangent_id] {
        assert!(matches!(
            scene.attribute(attribute),
            Err(baozi_core::SceneLookupError::GenerationMismatch { .. })
        ));
    }
    assert_eq!(field_bits(&scene), before);
}
