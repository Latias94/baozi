use baozi::{ImportMode, Importer};

#[test]
fn facade_importer_is_debuggable() {
    assert!(format!("{:?}", Importer::default()).starts_with("Importer"));
}

#[test]
fn default_importer_lists_only_enabled_formats() {
    let expected: &[&str] = &[
        #[cfg(feature = "format-stl")]
        "stl",
        #[cfg(feature = "format-obj")]
        "obj",
        #[cfg(feature = "format-ply")]
        "ply",
        #[cfg(feature = "format-gltf")]
        "gltf",
        #[cfg(feature = "format-3mf")]
        "3mf",
        #[cfg(feature = "format-fbx")]
        "fbx",
        #[cfg(feature = "format-collada")]
        "collada",
        #[cfg(feature = "format-usd")]
        "usd",
    ];
    let importer = Importer::default().with_mode(ImportMode::Lenient);
    let ids: Vec<_> = importer
        .registry()
        .formats()
        .map(|format| format.id)
        .collect();
    assert_eq!(ids, expected);
}

#[cfg(feature = "format-vrm")]
#[test]
fn vrm_feature_adds_the_glb_avatar_extension_to_the_gltf_plugin() {
    let importer = Importer::default();
    let format = importer
        .registry()
        .formats()
        .find(|format| format.id == "gltf")
        .unwrap();
    assert_eq!(format.extensions, ["gltf", "glb", "vrm"]);
}

#[cfg(feature = "format-gltf")]
#[test]
fn unrelated_json_with_asset_metadata_keeps_its_plugin() {
    use baozi::import::{FormatImporter, FormatInfo, ImportContext, MatchConfidence};

    struct AssetManifest;
    impl FormatImporter for AssetManifest {
        fn info(&self) -> FormatInfo {
            FormatInfo {
                id: "asset-manifest",
                name: "Asset manifest",
                extensions: &["manifest"],
            }
        }

        fn can_read(&self, _header: &[u8], hint: Option<&str>) -> MatchConfidence {
            if hint == Some("manifest") {
                MatchConfidence::ExtensionOnly
            } else {
                MatchConfidence::None
            }
        }

        fn import(&self, _ctx: &mut ImportContext<'_>) -> Result<baozi::Scene, baozi::ImportError> {
            Ok(baozi::Scene::default())
        }
    }

    let mut importer = Importer::default();
    importer.register(AssetManifest).unwrap();
    let report = importer
        .read_bytes(
            "model.manifest",
            br#"{"asset":{"name":"not a glTF asset"}}"#,
        )
        .unwrap();
    assert_eq!(report.format.id, "asset-manifest");

    let document = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"extras\":\"{}\"}}",
        "x".repeat(5_000),
    );
    let report = importer
        .read_bytes("model.data", document.as_bytes())
        .unwrap();
    assert_eq!(report.format.id, "gltf");
}

#[cfg(feature = "format-stl")]
#[test]
fn cad_stl_without_endsolid_imports_with_a_diagnostic() {
    let bytes = b"solid free\nfacet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 1 0 0\n vertex 0 1 0\n endloop\nendfacet\n";
    let report = baozi::load_bytes("cad.stl", bytes).unwrap();
    assert_eq!(report.scene.meshes[0].primitives[0].face_count(), 1);
    assert!(!report.diagnostics.is_empty());
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("cad.stl", bytes)
            .is_err()
    );
}

#[cfg(feature = "format-obj")]
#[test]
fn obj_preserves_polygon_and_corner_uvs_with_missing_mtl() {
    let bytes = b"mtllib missing.mtl\no Colored\nv 0 0 0 1 0 0\nv 1 0 0 0 1 0\nv 1 1 0 0 0 1\nv 0 1 0 1 1 1\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\ns 7\nusemtl absent\nf -4/1 -3/2 -2/3 \\\n -1/4\n";
    let report = baozi::load_bytes("model.obj", bytes).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, baozi::scene::TopologyKind::Polygons);
    assert_eq!(
        primitive.texcoords[0].domain,
        baozi::scene::AttributeDomain::Corner
    );
    assert_eq!(primitive.smoothing_groups.as_deref(), Some(&[7][..]));
    assert!(!report.diagnostics.is_empty());
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("model.obj", bytes)
            .is_err()
    );
}

#[cfg(all(feature = "format-obj", feature = "postprocess"))]
#[test]
fn facade_runs_pipeline_and_enforces_postprocess_geometry_limits() {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n";
    let importer = Importer::default().with_flags(
        baozi::PostProcessFlags::TRIANGULATE | baozi::PostProcessFlags::UNIFY_AND_JOIN_VERTICES,
    );
    let report = importer.read_bytes("quad.obj", bytes).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, baozi::scene::TopologyKind::Triangles);
    assert_eq!(primitive.positions.len(), 4);
    assert_eq!(primitive.corner_count(), 6);
    assert!(
        importer
            .with_limits(baozi::ImportLimits {
                max_indices: 4,
                ..Default::default()
            })
            .read_bytes("quad.obj", bytes)
            .is_err()
    );
}

#[cfg(feature = "format-ply")]
#[test]
fn ply_retains_f64_and_unknown_scalar_properties_and_skips_camera_element() {
    let bytes = b"ply\nformat ascii 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nproperty uint id\nelement camera 1\nproperty float focal\nend_header\n1.00000000003 2 3 11\n46\n";
    let report = baozi::load_bytes("lidar.ply", bytes).unwrap();
    let p = &report.scene.meshes[0].primitives[0];
    assert_eq!(p.positions.get_f64(0), [1.00000000003, 2.0, 3.0]);
    assert_eq!(p.custom_attributes[0].name, "id");
    assert!(!report.diagnostics.is_empty());
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("lidar.ply", bytes)
            .is_err()
    );
}

#[cfg(feature = "format-obj")]
#[path = "../benches/support/scale_fixture.rs"]
mod scale_fixture;

#[cfg(feature = "format-obj")]
#[test]
fn obj_scale_preserves_shared_positions() {
    for multiplier in scale_fixture::SCALES.into_iter().take(3) {
        let faces = scale_fixture::BASE_FACES * multiplier;
        let fixture = scale_fixture::repeated_triangles(faces).unwrap();
        let report = baozi::load_bytes("scale.obj", &fixture).unwrap();
        let p = &report.scene.meshes[0].primitives[0];
        assert_eq!(p.positions.len(), 3);
        assert_eq!(p.face_count(), faces);
        assert_eq!(p.corner_count(), 3 * faces);
    }
}

#[cfg(feature = "format-obj")]
#[path = "formats/mtl.rs"]
mod mtl;
#[cfg(feature = "format-obj")]
#[path = "formats/obj.rs"]
mod obj;
#[cfg(feature = "format-ply")]
#[path = "formats/ply.rs"]
mod ply;
#[cfg(feature = "format-stl")]
#[path = "formats/stl.rs"]
mod stl;
