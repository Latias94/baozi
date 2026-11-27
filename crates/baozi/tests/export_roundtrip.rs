#![cfg(feature = "export")]

#[cfg(any(
    feature = "format-stl",
    feature = "format-obj",
    feature = "format-ply",
    all(feature = "format-3mf", feature = "format-gltf")
))]
use baozi::{ImportMode, Importer};

#[cfg(all(
    feature = "format-gltf",
    any(
        feature = "format-stl",
        feature = "format-obj",
        feature = "format-ply",
        feature = "format-3mf"
    )
))]
fn glb_roundtrip(scene: &baozi::Scene) -> (baozi::Scene, baozi::export::ExportReport) {
    let (data, exported) = baozi::export::Exporter::default()
        .export_to_bytes("asset.glb", scene)
        .unwrap();
    let result = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("asset.glb", &data)
        .unwrap();
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    result.scene.validate().unwrap();
    (result.scene, exported)
}

#[cfg(feature = "format-stl")]
#[test]
fn stl_keeps_triangle_geometry_in_both_encodings() {
    use baozi::export::{ExportMode, Exporter, formats::stl::StlEncoding};

    let ascii = b"solid\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid\n";
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let scene = importer.read_bytes("triangle.stl", ascii).unwrap().scene;
    for encoding in [StlEncoding::Binary, StlEncoding::Ascii] {
        let (data, _) = Exporter::default()
            .with_mode(ExportMode::Strict)
            .with_option(encoding)
            .export_to_bytes("triangle.stl", &scene)
            .unwrap();
        let copy = importer.read_bytes("triangle.stl", &data).unwrap().scene;
        let actual = &copy.meshes[0].primitives[0];
        let expected = &scene.meshes[0].primitives[0];
        assert_eq!(actual.positions, expected.positions);
        assert_eq!(actual.normals, expected.normals);
        #[cfg(feature = "format-gltf")]
        {
            let (glb, _) = glb_roundtrip(&copy);
            let primitive = &glb.meshes[0].primitives[0];
            assert_eq!(primitive.positions, expected.positions);
            assert_eq!(primitive.face_count(), 1);
        }
    }
}

#[cfg(feature = "format-obj")]
#[test]
fn obj_sink_round_trips_polygons_corner_streams_smoothing_and_mtl() {
    use baozi::export::Exporter;
    use baozi::{AssetPath, MemoryAssetIo};

    let mut io = MemoryAssetIo::new();
    let path = AssetPath::new("tile.obj").unwrap();
    io.insert(path.clone(), &b"mtllib tile.mtl\no Tile\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\nusemtl Pacific\ns 7\nf 1/1/1 2/2/1 3/3/1 4/4/1\n"[..]);
    io.insert(AssetPath::new("tile.mtl").unwrap(), &b"newmtl Pacific\nKa 0.125 0.125 0.125\nKd 0.125 0.25 0.5\nKs 0.25 0.5 0.75\nNs 16\nd 0.5\n"[..]);
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let scene = importer.read_asset(&io, &path).unwrap().scene;
    let mut output = MemoryAssetIo::new();
    let report = Exporter::default()
        .export_to_sink("result.obj", &scene, |name: &str, bytes: &[u8]| {
            output.insert(AssetPath::new(name).unwrap(), bytes);
            Ok(())
        })
        .unwrap();
    assert_eq!(report.written_sidecars, ["result.mtl"]);
    let copy = importer
        .read_asset(&output, &AssetPath::new("result.obj").unwrap())
        .unwrap()
        .scene;
    let source = &scene.meshes[0].primitives[0];
    let result = &copy.meshes[0].primitives[0];
    assert_eq!(copy.meshes[0].name, scene.meshes[0].name);
    assert_eq!(result.polygon_face_sizes.as_deref(), Some([4].as_slice()));
    assert_eq!(result.indices, source.indices);
    assert_eq!(result.smoothing_groups.as_deref(), Some([7].as_slice()));
    assert_eq!(result.positions, source.positions);
    assert_eq!(result.texcoords, source.texcoords);
    assert_eq!(result.normals, source.normals);
    assert_eq!(copy.materials[0].legacy, scene.materials[0].legacy);
    #[cfg(feature = "format-gltf")]
    {
        let (glb, report) = glb_roundtrip(&scene);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "gltf.smoothing_groups")
        );
        let primitive = &glb.meshes[0].primitives[0];
        assert_eq!(primitive.face_count(), 2);
        assert_eq!(primitive.positions.len(), 4);
        assert_eq!(
            primitive.normals.as_ref().unwrap().values,
            vec![[0.0, 0.0, 1.0]; 4]
        );
        assert_eq!(
            glb.materials[0].pbr_metallic_roughness.unwrap().base_color,
            [0.125, 0.25, 0.5, 0.5]
        );
    }
}

#[cfg(feature = "format-ply")]
#[test]
fn ply_keeps_double_precision_colors_normals_uvs_and_custom_properties() {
    use baozi::export::{ExportMode, Exporter, formats::ply::PlyEncoding};
    use baozi::scene::Positions;

    for coordinate_type in ["float", "double"] {
        let ply = format!(
            "ply\nformat ascii 1.0\nelement vertex 3\nproperty {coordinate_type} x\nproperty {coordinate_type} y\nproperty {coordinate_type} z\nproperty float nx\nproperty float ny\nproperty float nz\nproperty float u\nproperty float v\nproperty ushort classification\nelement face 1\nproperty list uchar int vertex_indices\nproperty float red\nproperty float green\nproperty float blue\nproperty float alpha\nproperty int label\nend_header\n0.12345678912345 0 0 0 0 1 0 0 10\n1 0 0 0 0 1 1 0 20\n0 1 0 0 0 1 0 1 30\n3 0 1 2 0.25 0.5 0.75 1 -5\n"
        );
        let importer = Importer::default().with_mode(ImportMode::Strict);
        let scene = importer
            .read_bytes("mesh.ply", ply.as_bytes())
            .unwrap()
            .scene;
        let expected = &scene.meshes[0].primitives[0];
        for encoding in [PlyEncoding::Ascii, PlyEncoding::BinaryLittleEndian] {
            let (data, report) = Exporter::default()
                .with_mode(ExportMode::Strict)
                .with_option(encoding)
                .export_to_bytes("mesh.ply", &scene)
                .unwrap();
            assert!(report.diagnostics.is_empty());
            let copy = importer.read_bytes("mesh.ply", &data).unwrap().scene;
            let actual = &copy.meshes[0].primitives[0];
            assert_eq!(actual.positions, expected.positions);
            assert_eq!(actual.indices, expected.indices);
            assert_eq!(actual.normals, expected.normals);
            assert_eq!(actual.colors, expected.colors);
            assert_eq!(actual.texcoords, expected.texcoords);
            assert_eq!(actual.custom_attributes, expected.custom_attributes);
        }
        if coordinate_type == "double" {
            let Positions::F64(points) = &expected.positions else {
                panic!("expected doubles");
            };
            assert_eq!(points[0][0], 0.12345678912345);
        }
        #[cfg(feature = "format-gltf")]
        {
            use baozi::{SceneSpace, export::ExportErrorKind};

            let (glb, report) = glb_roundtrip(&scene);
            assert_eq!(
                report
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.code == "gltf.position_precision"),
                coordinate_type == "double"
            );
            let primitive = &glb.meshes[0].primitives[0];
            assert_eq!(
                primitive.positions.get_f32(0),
                expected.positions.get_f32(0)
            );
            assert_eq!(primitive.colors[0].values, vec![[0.25, 0.5, 0.75, 1.0]; 3]);
            let strict = Exporter::default().with_mode(ExportMode::Strict);
            let unknown_space = strict.export_to_bytes("mesh.glb", &scene).unwrap_err();
            assert!(matches!(
                unknown_space.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "gltf.unknown_space",
                    ..
                }
            ));
            let declared = baozi::Scene {
                space: SceneSpace::GLTF,
                ..scene
            };
            let strict_export = strict.export_to_bytes("mesh.glb", &declared);
            if coordinate_type == "double" {
                assert!(matches!(
                    strict_export.unwrap_err().kind(),
                    ExportErrorKind::UnsupportedFeature {
                        code: "gltf.position_precision",
                        ..
                    }
                ));
            } else {
                assert!(strict_export.unwrap().1.diagnostics.is_empty());
            }
        }
    }
}

#[cfg(all(feature = "format-3mf", feature = "format-gltf"))]
#[test]
fn three_mf_build_projection_keeps_bounds_in_meters_through_glb() {
    use std::io::Write as _;

    let parts = [
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Id="r1"/></Relationships>"#,
        ),
        (
            "3D/3dmodel.model",
            r#"<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" unit="millimeter"><resources><object id="1" type="surface"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1000" y="0" z="0"/><vertex x="0" y="1000" z="500"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object></resources><build><item objectid="1" transform="1 0 0 0 1 0 0 0 1 1000 0 0"/></build></model>"#,
        ),
    ];
    let mut archive = rawzip::ZipArchiveWriter::new(Vec::new());
    for (path, xml) in parts {
        let (mut entry, config) = archive.new_file(path).start().unwrap();
        let mut data = config.wrap(&mut entry);
        data.write_all(xml.as_bytes()).unwrap();
        let (_, descriptor) = data.finish().unwrap();
        entry.finish(descriptor).unwrap();
    }
    let source = archive.finish().unwrap();
    let scene = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("build.3mf", &source)
        .unwrap()
        .scene;
    let (copy, _) = glb_roundtrip(&scene);
    assert_eq!(copy.mesh_instances.len(), 1);
    let bounds = copy.compute_bounds().unwrap();
    assert_eq!(bounds.min.to_array(), [1.0, 0.0, -1.0]);
    assert_eq!(bounds.max.to_array(), [2.0, 0.5, 0.0]);
    assert_eq!(copy.meshes[0].primitives[0].face_count(), 1);
}
