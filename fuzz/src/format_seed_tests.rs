use baozi::ImportMode::Lenient;
use baozi::{
    ImportError, ImportMode, ImportReport,
    formats::{obj::ObjImporter, ply::PlyImporter, stl::StlImporter},
    import::{ImportErrorKind, IoError},
    scene::{AttributeDomain, ImageData, MetadataValue, Primitive, TextureRole, TopologyKind},
};

use crate::support::{
    PARSER_LIMITS, assert_loaded_assets, importer, only_primitive, package_xml, read_3mf,
    read_collada, read_fbx, read_obj, read_ply, read_stl, read_usd, read_with_sidecar,
};

const TRIANGLE: [[f32; 3]; 3] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];

#[test]
fn usd_seeds_cover_text_crate_and_aligned_package() {
    let sources = [
        &include_bytes!("../corpus/usd_import/moving_mesh.usda")[..],
        &include_bytes!("../corpus/usd_import/moving_mesh.usdc")[..],
        &include_bytes!("../corpus/usd_import/moving_mesh.usdz")[..],
    ];
    for mode in [Lenient, ImportMode::Strict] {
        let [text, crate_file, package] =
            sources.map(|source| read_usd(source, mode).unwrap().scene);
        assert_eq!(text, crate_file);
        assert_eq!(text, package);
        assert_eq!(
            only_primitive(&text).polygon_face_sizes.as_deref(),
            Some(&[4][..])
        );
        assert_eq!(text.animations[0].duration, 1.0);
        let skinned = read_usd(
            include_bytes!("../corpus/usd_import/animated_skin.usdc"),
            mode,
        )
        .unwrap()
        .scene;
        assert_eq!(skinned.skins[0].joints.len(), 2);
        assert!(only_primitive(&skinned).influences.is_some());
    }
}

#[test]
fn collada_seeds_preserve_geometry_and_deformation_and_reject_node_cycles() {
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        for (seed, deformed) in [
            (
                &include_bytes!("../corpus/collada_import/triangle.dae")[..],
                false,
            ),
            (
                &include_bytes!("../corpus/collada_import/skin_animation.dae")[..],
                true,
            ),
        ] {
            let report = read_collada(seed, mode).unwrap();
            let primitive = only_primitive(&report.scene);
            assert_eq!(primitive.topology, TopologyKind::Triangles);
            assert_eq!(
                primitive.positions.as_f64().unwrap(),
                TRIANGLE.map(|position| position.map(f64::from))
            );
            assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
            assert_eq!(primitive.influences.is_some(), deformed);
            assert_eq!(report.scene.skins.len(), usize::from(deformed));
            assert_eq!(report.scene.animations.len(), usize::from(deformed));
            assert_loaded_assets(&report, &["fuzz.dae"]);
        }
        assert_invalid(
            read_collada(include_bytes!("../corpus/collada_import/cycle.dae"), mode).unwrap_err(),
            "instance_node cycle",
        );
    }
}

#[test]
fn fbx_seeds_cover_ascii_and_deflated_binary_arrays() {
    for seed in [
        &include_bytes!("../corpus/fbx_import/ascii_mesh.fbx")[..],
        &include_bytes!("../corpus/fbx_import/binary_mesh.fbx")[..],
    ] {
        for mode in [ImportMode::Lenient, ImportMode::Strict] {
            let scene = read_fbx(seed, mode).unwrap().scene;
            let primitive = only_primitive(&scene);
            assert_eq!(primitive.topology, TopologyKind::Triangles);
            assert_eq!(
                primitive.positions.as_f64().unwrap(),
                TRIANGLE.map(|position| position.map(f64::from))
            );
            assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
        }
    }
}

#[test]
fn threemf_seeds_preserve_cube_and_instances_and_reject_damaged_parts() {
    let cube = include_bytes!("../corpus/threemf_import/cube.3mf");
    let assembly = include_bytes!("../corpus/threemf_import/components.3mf");
    let malformed = include_bytes!("../corpus/threemf_import/malformed_xml.3mf");
    let oversized = include_bytes!("../corpus/threemf_import/oversized_part.3mf");
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        let report = read_3mf(cube, mode).unwrap();
        let primitive = only_primitive(&report.scene);
        assert_eq!(primitive.positions.len(), 8);
        assert_eq!(primitive.face_count(), 12);
        assert_loaded_assets(&report, &["fuzz.3mf"]);
        let scene = read_3mf(assembly, mode).unwrap().scene;
        assert_eq!(scene.meshes.len(), 1);
        assert_eq!(scene.mesh_instances.len(), 2);
        let error = read_3mf(malformed, mode).unwrap_err();
        assert!(error.to_string().contains("invalid XML"), "{error}");
        let error = read_3mf(oversized, mode).unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded { resource: "ZIP entry bytes", maximum, actual }
                    if *maximum == PARSER_LIMITS.max_file_bytes && actual > maximum
            ),
            "{error}"
        );
    }
}

#[test]
fn threemf_open_surface_model_seed_imports_through_the_fuzz_package() {
    let package = package_xml(include_bytes!("../corpus/threemf_import/surface.model"));
    for mode in [Lenient, ImportMode::Strict] {
        let report = read_3mf(&package, mode).unwrap();
        let primitive = only_primitive(&report.scene);
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        assert_eq!(
            primitive.positions.as_f64().unwrap(),
            TRIANGLE.map(|position| position.map(f64::from))
        );
        assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
        let [root] = report.scene.roots.as_slice() else {
            panic!("expected one surface build item");
        };
        assert_eq!(
            report.scene[*root].metadata["3mf:type"],
            MetadataValue::String("surface".into())
        );
        assert_loaded_assets(&report, &["fuzz.3mf"]);
    }
}

fn assert_triangle<'a>(report: &'a ImportReport, indices: Option<&[u32]>) -> &'a Primitive {
    let primitive = only_primitive(&report.scene);
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert_eq!(primitive.positions.as_f32().unwrap(), TRIANGLE);
    assert_eq!(primitive.indices.as_deref(), indices);
    primitive
}

fn assert_invalid(error: ImportError, detail: &str) {
    assert!(
        matches!(error.kind(), ImportErrorKind::InvalidData { message, .. } if message.contains(detail)),
        "{error:?}"
    );
}

#[test]
fn obj_seeds_preserve_negative_indices_and_polygons() {
    let triangle = read_obj(include_bytes!("../corpus/obj_import/triangle.obj"), Lenient).unwrap();
    let negative = read_obj(
        include_bytes!("../corpus/obj_import/negative_indices.obj"),
        Lenient,
    )
    .unwrap();
    assert_triangle(&triangle, Some(&[0, 1, 2]));
    assert_eq!(triangle.scene, negative.scene);
    assert!(triangle.diagnostics.is_empty() && negative.diagnostics.is_empty());

    let quad = read_obj(include_bytes!("../corpus/obj_import/quad.obj"), Lenient).unwrap();
    assert_eq!(quad.format.id, "obj");
    let primitive = only_primitive(&quad.scene);
    assert_eq!(primitive.topology, TopologyKind::Polygons);
    assert_eq!(primitive.polygon_face_sizes.as_deref(), Some(&[4][..]));
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2, 3][..]));
    assert_eq!(
        primitive.positions.as_f32().unwrap(),
        [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]]
    );
    assert_invalid(
        read_obj(
            include_bytes!("../corpus/obj_import/malformed_face.obj"),
            Lenient,
        )
        .unwrap_err(),
        "too few vertices",
    );
}

#[test]
fn obj_material_seeds_keep_geometry_and_report_missing_dependencies() {
    let missing_mtl = include_bytes!("../corpus/obj_import/mtllib_missing.obj");
    let missing_texture = include_bytes!("../corpus/obj_import/mtllib_with_sidecar.bin");

    let report = read_obj(missing_mtl, Lenient).unwrap();
    let primitive = assert_triangle(&report, Some(&[0, 1, 2]));
    let material = report.scene.material(primitive.material.unwrap()).unwrap();
    assert_eq!(material.name.as_deref(), Some("default"));
    assert!(material.bindings.is_empty());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|warning| warning.code == "obj.mtl_unavailable")
    );
    assert_loaded_assets(&report, &["fuzz.obj"]);

    let report = read_obj(missing_texture, Lenient).unwrap();
    let primitive = assert_triangle(&report, Some(&[0, 1, 2]));
    let material = report.scene.material(primitive.material.unwrap()).unwrap();
    assert_eq!(material.name.as_deref(), Some("red"));
    assert_eq!(material.legacy.unwrap().diffuse, [1., 0., 0.]);
    let [binding] = material.bindings.as_slice() else {
        panic!("expected one material texture binding");
    };
    assert_eq!(binding.role, TextureRole::Diffuse);
    let image = &report.scene[report.scene[binding.texture].image];
    assert!(matches!(&image.data, ImageData::External { uri, .. } if uri == "textures/red.png"));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|warning| warning.code == "obj.mtl_missing_image")
    );
    assert_loaded_assets(&report, &["fuzz.obj", "fuzz.mtl"]);

    let strict = importer(ObjImporter, PARSER_LIMITS).with_mode(ImportMode::Strict);
    for (seed, missing) in [
        (missing_mtl.as_slice(), "missing.mtl"),
        (missing_texture.as_slice(), "textures/red.png"),
    ] {
        let error = read_with_sidecar(&strict, "fuzz.obj", "fuzz.mtl", seed).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::Asset { path, source: IoError::Io(error) }
            if path.as_str() == missing && error.kind() == std::io::ErrorKind::NotFound),
            "{error:?}"
        );
    }
}

#[test]
fn ascii_and_binary_ply_triangle_seeds_agree_on_geometry() {
    let ascii = read_ply(
        include_bytes!("../corpus/ply_import/ascii_triangle.ply"),
        Lenient,
    )
    .unwrap();
    let binary = read_ply(
        include_bytes!("../corpus/ply_import/binary_little_triangle.ply"),
        Lenient,
    )
    .unwrap();
    assert_eq!(binary.format.id, "ply");
    assert_triangle(&ascii, Some(&[0, 1, 2]));
    assert_eq!(ascii.scene, binary.scene);
    assert!(ascii.diagnostics.is_empty() && binary.diagnostics.is_empty());
}

#[test]
fn ply_accepts_bounded_text_records_and_rejects_unbounded_binary_records() {
    let seed = include_bytes!("../corpus/ply_import/ascii_zero_width_records.ply");
    let report = read_ply(seed, Lenient).unwrap();
    let primitive = only_primitive(&report.scene);
    assert_eq!(primitive.topology, TopologyKind::Points);
    assert_eq!(primitive.positions.as_f32().unwrap(), [[1., 2., 3.]]);
    let [warning] = report.diagnostics.as_slice() else {
        panic!("expected ignored PLY element warning");
    };
    assert_eq!(warning.code, "ply.element_ignored");
    let strict = importer(PlyImporter, PARSER_LIMITS).with_mode(ImportMode::Strict);
    assert_invalid(
        strict.read_bytes("fuzz.ply", seed).unwrap_err(),
        "skipping unsupported PLY element",
    );

    let binary = include_bytes!("../corpus/ply_import/binary_zero_width_records.ply");
    assert_invalid(
        read_ply(binary, Lenient).unwrap_err(),
        "missing PLY vertex element",
    );
    let mut with_vertex = binary.strip_suffix(b"end_header\n").unwrap().to_vec();
    with_vertex.extend_from_slice(
        b"element vertex 1\nproperty float x\nproperty float y\nproperty float z\nend_header\n",
    );
    with_vertex.extend([0; 12]);
    assert_invalid(
        read_ply(&with_vertex, Lenient).unwrap_err(),
        "positive-count binary PLY element has no properties",
    );

    let malformed = include_bytes!("../corpus/ply_import/malformed_header.ply");
    assert_invalid(
        read_ply(malformed, Lenient).unwrap_err(),
        "invalid PLY element count",
    );
}

#[test]
fn stl_keeps_authored_facet_normals_and_requires_actual_facets() {
    let seed = include_bytes!("../corpus/stl_import/ascii_triangle.stl");
    let report = read_stl(seed, Lenient).unwrap();
    assert_eq!(report.format.id, "stl");
    let primitive = assert_triangle(&report, None);
    let normals = primitive.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Face);
    assert_eq!(normals.values, [[0., 0., 1.]]);
    assert!(report.diagnostics.is_empty());

    let unterminated = seed.strip_suffix(b"endsolid seed\n").unwrap();
    let report = read_stl(unterminated, Lenient).unwrap();
    assert_triangle(&report, None);
    let [warning] = report.diagnostics.as_slice() else {
        panic!("expected missing endsolid warning");
    };
    assert_eq!(warning.code, "stl-missing-endsolid");
    let strict = importer(StlImporter, PARSER_LIMITS).with_mode(ImportMode::Strict);
    assert_invalid(
        strict.read_bytes("fuzz.stl", unterminated).unwrap_err(),
        "missing endsolid",
    );
    assert_invalid(
        read_stl(
            include_bytes!("../corpus/stl_import/malformed_short.stl"),
            Lenient,
        )
        .unwrap_err(),
        "contains no facets",
    );
}

#[test]
fn binary_stl_seed_matches_the_ascii_triangle_in_both_modes() {
    let seed = include_bytes!("../corpus/stl_import/binary_triangle.stl");
    for mode in [Lenient, ImportMode::Strict] {
        let report = read_stl(seed, mode).unwrap();
        let primitive = assert_triangle(&report, None);
        assert_eq!(
            primitive.normals.as_ref().unwrap().values,
            [[0.0, 0.0, 1.0]]
        );
        assert!(report.diagnostics.is_empty());
    }
}
