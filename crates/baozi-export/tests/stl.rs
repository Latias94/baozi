use baozi_core::{
    AttributeDomain, AuthoredTransform, FrontFaceWinding, Handedness, LogicalMesh, Mat4, Material,
    MaterialId, MeshId, MeshInstance, MeshInstanceId, Node, NodeId, Positions, Primitive, Scene,
    TopologyKind, TypedAttribute,
};
use baozi_export::formats::stl::StlEncoding;
use baozi_export::{ExportErrorKind, ExportMode, Exporter};

const TRIANGLE: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

fn scene_with(primitives: Vec<Primitive>) -> Scene {
    Scene {
        meshes: vec![LogicalMesh::new(primitives)],
        ..Default::default()
    }
}

fn triangle() -> Primitive {
    Primitive::new(TopologyKind::Triangles, TRIANGLE.to_vec().into())
}

#[test]
fn stl_writes_only_unplaced_and_manufacturable_geometry() {
    use baozi_core::GeometryRoleFlags as Roles;

    let mut scene = scene_with(vec![triangle()]);
    let node = scene.add_root_node(Node::new());
    for role in [
        Roles::STRUCTURAL_VISUAL,
        Roles::DECAL_OVERLAY,
        Roles::COLLIDER_ONLY,
    ] {
        let mesh = MeshId(scene.meshes.len() as u32);
        scene.meshes.push(LogicalMesh::new(vec![triangle()]));
        let instance = scene.add_mesh_instance(node, mesh).unwrap();
        scene[instance].collision_role = role;
    }
    let (bytes, _) = Exporter::default()
        .export_to_bytes("part.stl", &scene)
        .unwrap();
    assert_eq!(binary_facets(&bytes).len(), 2);
}

fn affine(scale: [f32; 3], offset: [f32; 3]) -> AuthoredTransform {
    let [x, y, z] = scale;
    let [tx, ty, tz] = offset;
    AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [x, 0.0, 0.0, 0.0],
        [0.0, y, 0.0, 0.0],
        [0.0, 0.0, z, 0.0],
        [tx, ty, tz, 1.0],
    ]))
}

fn binary_facets(bytes: &[u8]) -> Vec<[[f32; 3]; 4]> {
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 84 + 50 * count);
    let (facets, _) = bytes[84..].as_chunks::<50>();
    facets
        .iter()
        .map(|facet| {
            assert_eq!(facet[48..], [0, 0]);
            std::array::from_fn(|vector| {
                std::array::from_fn(|component| {
                    let start = 12 * vector + 4 * component;
                    f32::from_le_bytes(facet[start..start + 4].try_into().unwrap())
                })
            })
        })
        .collect()
}

fn assert_unsupported(exporter: &Exporter, scene: &Scene, expected: &str) {
    let mut bytes = Vec::new();
    let error = exporter
        .export_to_writer("part.stl", scene, &mut bytes)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code, .. } if *code == expected),
        "{error:?}"
    );
    assert!(bytes.is_empty());
}

#[test]
fn binary_is_default_and_retains_index_order_and_authored_facet_normal() {
    let origin = [-0.0, 0.0, 0.0];
    let normal = [2.0, -3.0, 4.0];
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![TRIANGLE[2], origin, TRIANGLE[1]].into(),
    );
    primitive.indices = Some(vec![1, 2, 0]);
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Face,
        values: vec![normal],
    });
    let mut scene = scene_with(vec![primitive]);
    scene.meshes[0].name = Some("<STL_BINARY>".into());
    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("part.STL", &scene)
        .unwrap();

    assert_eq!(report.format.id, "stl");
    assert_eq!(report.format.extensions, ["stl"]);
    assert!(report.diagnostics.is_empty());
    assert!(report.written_sidecars.is_empty());
    assert!(!bytes[..80].starts_with(b"solid"));
    assert_eq!(&bytes[80..84], &[1, 0, 0, 0]);
    let facets = binary_facets(&bytes);
    assert_eq!(facets, [[normal, origin, TRIANGLE[1], TRIANGLE[2]]]);
    assert_eq!(facets[0][1][0].to_bits(), (-0.0_f32).to_bits());
}

#[test]
fn ascii_bakes_hierarchy_and_repeated_placements_with_per_solid_names() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0f32, 0.0, 0.0], [0.0, 0.0, 1.0], [2.0, -1.0, 0.0]].into(),
    );
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Face,
        values: vec![[1.0, 2.0, 0.0]],
    });
    let mut scene = scene_with(vec![primitive]);
    scene.meshes.push({
        let mut mesh = LogicalMesh::new(vec![triangle()]);
        mesh.name = Some("spare".into());
        mesh
    });
    scene.meshes.push({
        let mut mesh = LogicalMesh::new(vec![triangle()]);
        mesh.name = Some("disabled".into());
        mesh
    });
    scene.roots = vec![NodeId(0)];
    scene.nodes = vec![
        {
            let mut node = Node::new();
            node.children = vec![NodeId(1)];
            node.transform = affine([1.0; 3], [10.0, 0.0, 0.0]);
            node
        },
        {
            let mut node = Node::new();
            node.name = Some("main part".into());
            node.parent = Some(NodeId(0));
            node.mesh_instances = vec![MeshInstanceId(0), MeshInstanceId(1)];
            node.transform = affine([1.0; 3], [0.0, 5.0, 0.0]);
            node
        },
    ];
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(MeshId(0), NodeId(1));
        instance.instance_transforms = Some(vec![
            affine([-2.0, 3.0, 4.0], [0.0, 0.0, 1.0]),
            affine([1.0; 3], [4.0, 0.0, 0.0]),
        ]);
        instance
    });
    scene.mesh_instances.push({
        let mut instance = scene.mesh_instances[0].clone();
        instance.mesh = MeshId(2);
        instance.instance_transforms = Some(Vec::new());
        instance
    });

    let (bytes, report) = Exporter::default()
        .with_option(StlEncoding::Ascii)
        .export_to_bytes("part.stl", &scene)
        .unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect::<Vec<_>>(),
        ["stl.hierarchy", "stl.names"]
    );
    assert_unsupported(
        &Exporter::default()
            .with_mode(ExportMode::Strict)
            .with_option(StlEncoding::Ascii),
        &scene,
        "stl.hierarchy",
    );
    let text = std::str::from_utf8(&bytes).unwrap();
    let statements: Vec<_> = text.lines().map(str::trim).collect();
    assert_eq!(
        statements,
        [
            "solid main part",
            "facet normal -0.6 0.8 0",
            "outer loop",
            "vertex 10 5 1",
            "vertex 6 2 1",
            "vertex 10 5 5",
            "endloop",
            "endfacet",
            "endsolid main part",
            "solid main part",
            "facet normal 1 2 0",
            "outer loop",
            "vertex 14 5 0",
            "vertex 14 5 1",
            "vertex 16 4 0",
            "endloop",
            "endfacet",
            "endsolid main part",
            "solid spare",
            "facet normal 0 0 1",
            "outer loop",
            "vertex 0 0 0",
            "vertex 1 0 0",
            "vertex 0 1 0",
            "endloop",
            "endfacet",
            "endsolid spare",
        ],
    );
    assert_eq!(
        binary_facets(
            &Exporter::default()
                .export_to_bytes("part.stl", &scene)
                .unwrap()
                .0
        ),
        [
            [
                [-0.6, 0.8, 0.0],
                [10.0, 5.0, 1.0],
                [6.0, 2.0, 1.0],
                [10.0, 5.0, 5.0]
            ],
            [
                [1.0, 2.0, 0.0],
                [14.0, 5.0, 0.0],
                [14.0, 5.0, 1.0],
                [16.0, 4.0, 0.0]
            ],
            [[0.0, 0.0, 1.0], TRIANGLE[0], TRIANGLE[1], TRIANGLE[2]],
        ],
    );
}

#[cfg(all(feature = "format-obj", feature = "format-ply"))]
#[test]
fn flattened_formats_keep_their_rank_two_normal_policies() {
    let mut primitive = triangle();
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, -1.0]; 3],
    ));
    let mut scene = scene_with(vec![primitive]);
    let mut node = Node::new();
    node.transform = affine([1.0, 1.0, 0.0], [0.0; 3]);
    let node = scene.add_root_node(node);
    scene.add_mesh_instance(node, MeshId(0)).unwrap();

    let strict = Exporter::default().with_mode(ExportMode::Strict);
    let (bytes, report) = strict.export_to_bytes("rank-two.stl", &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(binary_facets(&bytes)[0][0], [0.0, 0.0, -1.0]);

    let lenient = Exporter::default().with_option(baozi_export::formats::ply::PlyEncoding::Ascii);
    for (name, code, geometry, normal) in [
        ("rank-two.obj", "obj.normals", "f 1 2 3\n", "vn "),
        (
            "rank-two.ply",
            "ply.normals",
            "element face 1\n",
            "property float nx",
        ),
    ] {
        let error = strict.export_to_bytes(name, &scene).unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature { code: actual, .. } if *actual == code
        ));
        let (bytes, report) = lenient.export_to_bytes(name, &scene).unwrap();
        assert_eq!(report.diagnostics[0].code, code);
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.contains(geometry));
        assert!(!text.contains(normal));
    }
}

#[test]
fn polygon_fans_keep_original_face_normals_and_skip_linear_geometry() {
    let [a, b, d] = TRIANGLE;
    let c = [1.0, 1.0, 0.0];
    let mut polygon = Primitive::new(TopologyKind::Polygons, vec![a, b, c, d].into());
    polygon.polygon_face_sizes = Some(vec![4, 3]);
    polygon.indices = Some(vec![0, 1, 2, 3, 0, 3, 2]);
    polygon.normals = Some(TypedAttribute {
        domain: AttributeDomain::Face,
        values: vec![[0.0, 0.0, 2.0], [0.0, 0.0, -3.0]],
    });
    let line = Primitive::new(TopologyKind::Lines, vec![a, b].into());
    let scene = scene_with(vec![line, polygon]);
    let (bytes, report) = Exporter::default()
        .export_to_bytes("part.stl", &scene)
        .unwrap();
    assert_eq!(
        binary_facets(&bytes),
        [
            [[0.0, 0.0, 2.0], a, b, c],
            [[0.0, 0.0, 2.0], a, c, d],
            [[0.0, 0.0, -3.0], a, d, c],
        ],
    );
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect::<Vec<_>>(),
        ["stl.triangulation", "stl.topology"],
    );
    assert_unsupported(
        &Exporter::default().with_mode(ExportMode::Strict),
        &scene,
        "stl.triangulation",
    );
}

#[test]
fn concave_polygons_keep_their_area_and_winding() {
    let mut polygon = Primitive::new(
        TopologyKind::Polygons,
        vec![
            [0.0_f32, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [3.0, 3.0, 0.0],
            [2.0, 3.0, 0.0],
            [2.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 3.0, 0.0],
            [0.0, 3.0, 0.0],
        ]
        .into(),
    );
    polygon.polygon_face_sizes = Some(vec![8]);
    let mut scene = scene_with(vec![polygon]);
    let exporter = Exporter::default();
    let clockwise: Vec<_> = (0..8).rev().collect();
    let mut closed_clockwise = clockwise.clone();
    closed_clockwise.push(clockwise[0]);
    for (indices, winding, sign) in [
        (None, None, 1.0),
        (Some(clockwise), None, -1.0),
        (
            Some(closed_clockwise),
            Some(FrontFaceWinding::Clockwise),
            1.0,
        ),
    ] {
        let polygon = &mut scene.meshes[0].primitives[0];
        polygon.polygon_face_sizes = Some(vec![indices.as_ref().map_or(8, |row| row.len() as u32)]);
        polygon.indices = indices;
        let authored = [0.0, 0.0, 2.0 * sign];
        polygon.normals = Some(TypedAttribute::new(AttributeDomain::Face, vec![authored]));
        scene.space.front_face_winding = winding;
        let (bytes, report) = exporter.export_to_bytes("concave.stl", &scene).unwrap();
        assert_eq!(report.diagnostics[0].code, "stl.triangulation");
        let facets = binary_facets(&bytes);
        assert_eq!(facets.len(), 6);
        let mut area = 0.0;
        for [normal, [ax, ay, _], [bx, by, _], [cx, cy, _]] in facets {
            let twice_area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
            assert!(twice_area * sign > 0.0);
            assert_eq!(normal, authored);
            area += 0.5 * twice_area;
        }
        assert_eq!(area, 7.0 * sign);
    }
}

#[test]
fn strip_fan_and_declared_winding_expand_into_oriented_facets() {
    let [a, b, c] = TRIANGLE;
    let d = [1.0, 1.0, 0.0];
    let strip = Primitive::new(TopologyKind::TriangleStrip, vec![a, b, c, d].into());
    let fan = Primitive::new(TopologyKind::TriangleFan, vec![a, b, d, c].into());
    let mut scene = scene_with(vec![strip, fan]);
    scene.space.front_face_winding = Some(FrontFaceWinding::Clockwise);
    let exporter = Exporter::default();
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    let (bytes, report) = exporter.export_to_bytes("part.stl", &scene).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "stl.space");
    assert_unsupported(&strict, &scene, "stl.space");
    let normal = [0.0, 0.0, -1.0];
    assert_eq!(
        binary_facets(&bytes),
        [
            [normal, a, c, b],
            [normal, c, d, b],
            [normal, a, d, b],
            [normal, a, c, d]
        ],
    );

    scene.space.handedness = Some(Handedness::LeftHanded);
    let (bytes, _) = exporter.export_to_bytes("part.stl", &scene).unwrap();
    let normal = [0.0, 0.0, 1.0];
    assert_eq!(
        binary_facets(&bytes),
        [
            [normal, a, b, c],
            [normal, c, b, d],
            [normal, a, b, d],
            [normal, a, d, c]
        ],
    );

    scene.space.front_face_winding = None;
    let (bytes, report) = exporter.export_to_bytes("part.stl", &scene).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "stl.space");
    assert_eq!(binary_facets(&bytes)[0], [[0.0, 0.0, -1.0], a, c, b]);
    assert_unsupported(&strict, &scene, "stl.space");
}

#[test]
fn stl_reports_empty_nodes_and_empty_named_meshes_with_other_geometry() {
    let mut scene = scene_with(vec![triangle()]);
    for encoding in [StlEncoding::Binary, StlEncoding::Ascii] {
        let strict = Exporter::default()
            .with_option(encoding)
            .with_mode(ExportMode::Strict);
        scene.nodes.push({
            let mut new_node = Node::new();
            new_node.name = Some("unplaced node".into());
            new_node
        });
        scene.roots.push(NodeId(0));
        assert_unsupported(&strict, &scene, "stl.hierarchy");
        let (_, report) = Exporter::default()
            .with_option(encoding)
            .export_to_bytes("part.stl", &scene)
            .unwrap();
        assert_eq!(
            report
                .diagnostics
                .iter()
                .map(|loss| loss.code)
                .collect::<Vec<_>>(),
            ["stl.hierarchy", "stl.names"]
        );

        scene.nodes.clear();
        scene.roots.clear();
        scene.meshes.push({
            let mut mesh = LogicalMesh::default();
            mesh.name = Some("empty solid".into());
            mesh
        });
        assert_unsupported(&strict, &scene, "stl.names");
        let (bytes, report) = Exporter::default()
            .with_option(encoding)
            .export_to_bytes("part.stl", &scene)
            .unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "stl.names");
        match encoding {
            StlEncoding::Binary => assert_eq!(binary_facets(&bytes).len(), 1),
            StlEncoding::Ascii => {
                let text = std::str::from_utf8(&bytes).unwrap();
                assert_eq!(text.matches("facet normal").count(), 1);
                assert!(!text.contains("empty solid"));
            }
            _ => unreachable!("only binary and ASCII encodings are exercised"),
        }
        scene.meshes.pop();
    }
}

#[test]
fn stl_reports_an_explicit_empty_mesh_name_in_both_encodings() {
    let mut scene = scene_with(vec![triangle()]);
    scene.meshes[0].name = Some(String::new());
    for encoding in [StlEncoding::Binary, StlEncoding::Ascii] {
        let exporter = Exporter::default().with_option(encoding);
        let (_, report) = exporter.export_to_bytes("part.stl", &scene).unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "stl.names");
        assert_unsupported(&exporter.with_mode(ExportMode::Strict), &scene, "stl.names");
    }
}

#[test]
fn both_encodings_report_narrowing_and_reject_out_of_range_positions() {
    let positions = |x| Positions::F64(vec![[x, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    let x = 0.123_456_789_123;
    let mut scene = scene_with(vec![Primitive::new(TopologyKind::Triangles, positions(x))]);
    for encoding in [StlEncoding::Binary, StlEncoding::Ascii] {
        let (bytes, report) = Exporter::default()
            .with_option(encoding)
            .export_to_bytes("part.stl", &scene)
            .unwrap();
        match encoding {
            StlEncoding::Binary => assert_eq!(binary_facets(&bytes)[0][1], [x as f32, 0.0, 0.0]),
            StlEncoding::Ascii => assert!(
                std::str::from_utf8(&bytes)
                    .unwrap()
                    .contains("vertex 0.12345679 0 0")
            ),
            _ => unreachable!("only binary and ASCII encodings are exercised"),
        }
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "stl.precision");
        assert_unsupported(
            &Exporter::default()
                .with_option(encoding)
                .with_mode(ExportMode::Strict),
            &scene,
            "stl.precision",
        );
    }
    scene.meshes[0].primitives[0].positions = positions(f64::MAX);
    for encoding in [StlEncoding::Binary, StlEncoding::Ascii] {
        for mode in [ExportMode::Lenient, ExportMode::Strict] {
            let mut bytes = Vec::new();
            let error = Exporter::default()
                .with_option(encoding)
                .with_mode(mode)
                .export_to_writer("part.stl", &scene, &mut bytes)
                .unwrap_err();
            assert!(matches!(error.kind(), ExportErrorKind::InvalidData(_)));
            assert!(bytes.is_empty());
        }
    }
}

#[test]
fn valid_f32_scenes_can_overflow_when_placements_are_baked() {
    let mut wide = triangle();
    let mut positions = TRIANGLE;
    positions[1][0] = 2.0;
    wide.positions = Positions::F32(positions.to_vec());
    let mut scene = scene_with(vec![triangle(), wide]);
    scene.roots = vec![NodeId(0)];
    scene.nodes.push({
        let mut node = Node::new();
        node.transform = affine([f32::MAX, 1.0, 1.0], [0.0; 3]);
        node.mesh_instances = vec![MeshInstanceId(0)];
        node
    });
    scene
        .mesh_instances
        .push(MeshInstance::new(MeshId(0), NodeId(0)));
    let exporter = Exporter::default();
    for (transforms, expected) in [
        (None, "STL world-space position"),
        (
            Some(vec![affine([2.0, 1.0, 1.0], [0.0; 3])]),
            "STL placement",
        ),
    ] {
        scene.mesh_instances[0].instance_transforms = transforms;
        scene.validate().unwrap();
        let mut bytes = Vec::new();
        let error = exporter
            .export_to_writer("part.stl", &scene, &mut bytes)
            .unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.starts_with(expected))
        );
        assert!(bytes.is_empty());
    }
}

#[test]
fn reports_unsupported_materials_attributes_and_varying_normals() {
    let mut flat = triangle();
    flat.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[0.0, 0.0, 2.0]; 3],
    });
    let mut varying = triangle();
    varying.normals = Some(TypedAttribute {
        domain: AttributeDomain::Corner,
        values: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    });
    varying.material = Some(MaterialId(0));
    varying.smoothing_groups = Some(vec![42]);
    let mut scene = scene_with(vec![flat, varying]);
    scene.materials.push(Material::default());

    let (bytes, report) = Exporter::default()
        .export_to_bytes("part.stl", &scene)
        .unwrap();
    let facets = binary_facets(&bytes);
    assert_eq!(facets[0][0], [0.0, 0.0, 2.0]);
    assert_eq!(facets[1][0], [0.0, 0.0, 1.0]);
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect::<Vec<_>>(),
        ["stl.materials", "stl.attributes", "stl.normals"],
    );
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    assert_unsupported(&strict, &scene, "stl.materials");
    scene.materials.clear();
    let varying = &mut scene.meshes[0].primitives[1];
    varying.material = None;
    varying.smoothing_groups = None;
    assert_unsupported(&strict, &scene, "stl.normals");
}

#[test]
fn ascii_names_cannot_inject_stl_statements() {
    let mut scene = scene_with(vec![triangle()]);
    scene.meshes[0].name = Some(" part\n零件 ".into());
    let (bytes, report) = Exporter::default()
        .with_option(StlEncoding::Ascii)
        .export_to_bytes("part.stl", &scene)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "stl.names");
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(text.starts_with("solid part___\n"));
    assert!(text.ends_with("endsolid part___\n"));
    assert_unsupported(
        &Exporter::default()
            .with_option(StlEncoding::Ascii)
            .with_mode(ExportMode::Strict),
        &scene,
        "stl.names",
    );
}

#[test]
fn empty_stl_is_explicit_and_lenient_only() {
    let scene = Scene::default();
    for encoding in [StlEncoding::Binary, StlEncoding::Ascii] {
        let (bytes, report) = Exporter::default()
            .with_option(encoding)
            .export_to_bytes("empty.stl", &scene)
            .unwrap();
        match encoding {
            StlEncoding::Binary => assert!(binary_facets(&bytes).is_empty()),
            StlEncoding::Ascii => assert_eq!(bytes, b"solid\nendsolid\n"),
            _ => unreachable!("only binary and ASCII encodings are exercised"),
        }
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "stl.empty");
        assert_unsupported(
            &Exporter::default()
                .with_option(encoding)
                .with_mode(ExportMode::Strict),
            &scene,
            "stl.empty",
        );
    }
}
