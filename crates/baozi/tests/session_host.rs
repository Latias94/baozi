#![cfg(feature = "session")]

use baozi::scene::{LogicalMesh, Node, Primitive, TopologyKind};
use baozi::session::{
    BaoziSessionHost, DefaultSessionHost, DeliverySpec, DeliveryTarget, SessionControl,
    SessionErrorKind, SessionHost, mating,
};
use baozi::{AssetPath, ImportErrorKind, ImportOptions, MemoryAssetIo, Scene, SceneSpace};

#[cfg(all(feature = "export-gltf", feature = "format-gltf"))]
#[path = "session_host/cleanup.rs"]
mod cleanup;
#[cfg(feature = "export-gltf")]
#[path = "session_host/export.rs"]
mod export;
#[cfg(feature = "export-stl")]
#[path = "session_host/precision.rs"]
mod precision;
#[cfg(feature = "image-codec")]
#[path = "session_host/preview.rs"]
mod preview;

fn triangle() -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    )
}

#[test]
fn session_only_host_defaults_leave_core_scenes_usable() {
    let host: &dyn SessionHost = &DefaultSessionHost;
    let mut scene = Scene::new();
    let control = SessionControl::default();
    let mut relations = Vec::new();
    let diagnostics = host
        .condition_scene(
            &mut scene,
            &DeliverySpec::default(),
            &mut relations,
            &control,
        )
        .unwrap();
    assert!(diagnostics.diagnostics.is_empty());
    assert!(!diagnostics.diagnostics_truncated);
    assert!(!host.supports_import_format("obj"));
    assert_ne!(host.capabilities_tag(), BaoziSessionHost.capabilities_tag());

    let io = MemoryAssetIo::new();
    let path = AssetPath::new("unavailable.asset").unwrap();
    let options = ImportOptions::new().with_format_id("unregistered");
    let error = BaoziSessionHost
        .import_asset(&io, &path, &options)
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::UnknownFormatId(id) if id == "unregistered"));

    control.cancellation.cancel();
    let error = host
        .condition_scene(
            &mut scene,
            &DeliverySpec::default(),
            &mut relations,
            &control,
        )
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::Cancelled);
}

#[test]
fn unreal_delivery_remaps_endpoints_and_refreshes_metadata_in_delivery_units() {
    use baozi::model::MatingRelation;

    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.add_root_node(Node::new());
    let target = scene.add_root_node(Node::new());
    let child = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle()]));
    scene.add_mesh_instance(target, mesh).unwrap();
    scene.add_mesh_instance(child, mesh).unwrap();
    let mut relations = vec![mating::exemption(MatingRelation {
        target_leaf_nodes: vec![target],
        child_leaf_nodes: vec![child],
        reference_node: target,
        plane_point_local: [0.0, 1.0, 0.0],
        plane_normal_local: [0.0, 1.0, 0.0],
        u_axis_local: [1.0, 0.0, 0.0],
        v_axis_local: [0.0, 0.0, 1.0],
        footprint_min_uv: [0.0, 0.0],
        footprint_max_uv: [1.0, 1.0],
        expected_gap_meters: 0.001,
        label: "corner".into(),
    })];
    mating::update_metadata(&mut scene, &relations);

    let control = SessionControl::default();
    let diagnostics = BaoziSessionHost
        .condition_scene(
            &mut scene,
            &{
                let mut delivery_spec = DeliverySpec::default();
                delivery_spec.target = DeliveryTarget::Unreal;
                delivery_spec
            },
            &mut relations,
            &control,
        )
        .unwrap();

    assert_eq!(scene.space, SceneSpace::UNREAL);
    assert_eq!(scene.nodes.len(), 2);
    assert_eq!(relations.len(), 1);
    assert_eq!(relations[0].reference_node.index(), 0);
    assert_eq!(relations[0].target_leaf_nodes, scene.roots[..1]);
    assert_eq!(relations[0].child_leaf_nodes, scene.roots[1..]);
    assert_eq!(relations[0].plane_point_local, [0.0, 0.0, 100.0]);
    assert_eq!(relations[0].footprint_max_uv, [100.0, 100.0]);
    assert_eq!(relations[0].expected_gap_meters, 0.001);
    assert!(
        !diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == mating::UNMAPPED_CODE)
    );
    assert_eq!(
        mating::read_metadata(&scene, false, &control.cancellation).unwrap(),
        (relations, 0),
    );
}

#[cfg(feature = "format-obj")]
#[test]
fn facade_import_preserves_dropped_diagnostic_evidence() {
    use baozi::{ImportLimits, ImportMode, Severity};

    let path = AssetPath::new("triangle.obj").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(
        path.clone(),
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nunknown value\n".as_slice(),
    );
    let options = ImportOptions::new()
        .with_mode(ImportMode::Lenient)
        .with_limits(ImportLimits::default().with_max_diagnostics(0));

    assert!(BaoziSessionHost.supports_import_format("obj"));
    let imported = BaoziSessionHost.import_asset(&io, &path, &options).unwrap();
    assert_eq!(imported.format_id, "obj");
    assert!(imported.nested_format_ids.is_empty());
    assert_eq!(imported.observed_assets[0].path, path);
    assert!(imported.diagnostics.is_empty());
    assert!(imported.diagnostics_truncated);
    assert_eq!(
        imported.max_dropped_diagnostic_severity,
        Some(Severity::Warning)
    );
}

#[cfg(all(feature = "format-urdf", feature = "format-stl"))]
#[test]
fn facade_import_reports_the_format_selected_for_a_nested_mesh() {
    let root = AssetPath::new("robot.urdf").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(
        root.clone(),
        br#"<robot name="fixture"><link name="base"><visual><geometry>
          <mesh filename="triangle.stl"/>
        </geometry></visual></link></robot>"#
            .as_slice(),
    );
    io.insert(
        AssetPath::new("triangle.stl").unwrap(),
        b"solid fixture\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid fixture\n"
            .as_slice(),
    );
    let report = baozi::Importer::default().read_asset(&io, &root).unwrap();
    assert_eq!(report.nested_format_ids(), ["stl"]);
    let imported = BaoziSessionHost
        .import_asset(&io, &root, &ImportOptions::default())
        .unwrap();
    assert_eq!(imported.format_id, "urdf");
    assert_eq!(imported.nested_format_ids, report.nested_format_ids());
}

#[test]
fn conditioning_preserves_primitive_subjects_and_reports_omitted_warnings() {
    use baozi::Severity;
    use baozi::import::DiagnosticSubject;
    use baozi::scene::InfluenceRows;

    let mut weighted = triangle();
    weighted.influences = Some(InfluenceRows {
        offsets: vec![0, 1, 1, 1],
        joints: vec![0],
        weights: vec![0.0],
    });
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.add_mesh(LogicalMesh::new(vec![triangle()]));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![weighted; 1025]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();

    let diagnostics = BaoziSessionHost
        .condition_scene(
            &mut scene,
            &{
                let mut delivery_spec = DeliverySpec::default();
                delivery_spec.target = DeliveryTarget::Godot;
                delivery_spec.optimize = Some(false);
                delivery_spec
            },
            &mut Vec::new(),
            &SessionControl::default(),
        )
        .unwrap();
    assert!(diagnostics.diagnostics_truncated);
    assert_eq!(
        diagnostics.max_dropped_diagnostic_severity,
        Some(Severity::Warning)
    );
    assert_eq!(diagnostics.diagnostics.len(), 1024);
    for (primitive, diagnostic) in diagnostics.diagnostics.iter().enumerate() {
        assert_eq!(diagnostic.code, "limit_bone_weights");
        assert_eq!(
            diagnostic.subject,
            Some(DiagnosticSubject::Primitive {
                mesh: mesh.index(),
                primitive,
            })
        );
    }
}

#[cfg(feature = "export-gltf")]
#[test]
fn web_gltf_defaults_to_meshopt_and_strict_export_rejects_losses() {
    use baozi::scene::{AttributeDomain, TypedAttribute};
    use baozi::session::ExportSpec;

    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    let mut primitive = triangle();
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.6, 0.0, 0.8]; 3],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene.add_mesh_instance(node, mesh).unwrap();
    let spec = ExportSpec::new("triangle.gltf");
    let mut delivery = DeliverySpec::default();
    delivery.target = DeliveryTarget::Web;
    let control = SessionControl::default();

    let exported = BaoziSessionHost
        .export_scene(&scene, &spec, &delivery, false, &control)
        .unwrap();
    let document: serde_json::Value = serde_json::from_slice(&exported.assets.primary).unwrap();
    assert!(
        document["extensionsUsed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|extension| extension == "EXT_meshopt_compression")
    );
    assert!(exported.assets.sidecars.is_empty());

    let error = BaoziSessionHost
        .export_scene(&scene, &spec, &delivery, true, &control)
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::ExportFailed);
}

#[cfg(feature = "export-gltf")]
#[test]
fn session_exports_preserve_animation_until_explicit_bake() {
    use baozi::session::{ExportSpec, HostExport, MemoryStore, Session, SessionError};

    struct CheckedExporter;
    impl SessionHost for CheckedExporter {
        fn export_scene(
            &self,
            scene: &Scene,
            spec: &ExportSpec,
            delivery: &DeliverySpec,
            strict: bool,
            control: &SessionControl,
        ) -> Result<HostExport, SessionError> {
            let export = BaoziSessionHost.export_scene(scene, spec, delivery, strict, control)?;
            let gltf: serde_json::Value = serde_json::from_slice(&export.assets.primary).unwrap();
            assert_eq!(gltf["animations"].is_array(), spec.bake_at.is_none());
            Ok(export)
        }
    }

    let session = Session::new(MemoryStore::new()).with_host(CheckedExporter);
    let receipt = session
        .execute_json(
            r#"{
        "tool":"edit","request_id":"spin","expected_head":"force_latest","verify":{"strict":false},
        "ops":[{"op":"replace_recipe","recipe":{
            "schema_version":1,"defs":{"block":{"op":"box","size":[1,2,3]}},
            "roots":[{"source":"block","name":"block"}],
            "motions":[{"kind":"spin","target":"block","axis":[0,0,1],
                "start_time":0,"duration":1,"start_angle_deg":0,"angle_deg":90}]
        }}],
        "outputs":{"exports":[{"filename":"animated.gltf"},
            {"filename":"baked.gltf","bake_at":{"kind":"at_time","time_seconds":0.5}}]}
    }"#,
            &SessionControl::default(),
        )
        .unwrap();
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    assert_eq!(receipt.artifacts.len(), 2);
}

#[cfg(feature = "image-codec")]
#[test]
fn preview_budget_is_charged_only_for_required_textures() {
    use baozi::eval::preview::{
        PreviewConfig, PreviewMode, PreviewView, render_scene_preview_with_textures,
    };
    use baozi::image_codec::encode_rgba8_png;
    use baozi::scene::{
        AttributeDomain, Image, ImageData, Material, PbrMetallicRoughness, TexcoordChannel,
        TexcoordValues, Texture, TextureBinding, TextureRole,
    };

    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let png = |size: u32| {
        Image::new(ImageData::Encoded {
            bytes: encode_rgba8_png(size, size, &vec![255; (size * size * 4) as usize])
                .unwrap()
                .into(),
            media_type: Some("image/png".into()),
            uri: None,
        })
    };
    let unused = scene.add_image(png(2));
    let required = scene.add_image(png(1));
    let texture = scene.add_texture(Texture::new(required));
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let mut triangle = triangle();
    triangle.material = Some(scene.add_material(material));
    triangle.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    ));
    scene.add_mesh(LogicalMesh::new(vec![triangle]));
    let control = SessionControl::default();

    let full = BaoziSessionHost
        .preview_textures(&scene, None, PreviewMode::Albedo, 4, &control)
        .unwrap();
    assert_eq!(full.decoded_bytes, 4);
    assert!(!full.budget_exceeded);
    assert_eq!(
        full.textures.images.keys().copied().collect::<Vec<_>>(),
        [required]
    );
    let short = BaoziSessionHost
        .preview_textures(&scene, None, PreviewMode::Albedo, 3, &control)
        .unwrap();
    assert_eq!(short.decoded_bytes, 0);
    assert!(short.budget_exceeded);
    assert!(short.textures.unsupported_images.contains(&required));
    assert!(!short.textures.unsupported_images.contains(&unused));

    let metadata = BaoziSessionHost.image_metadata(&scene);
    assert_eq!(metadata[unused.index()].width, Some(2));
    assert_eq!(metadata[required.index()].format.as_deref(), Some("png"));

    let config = PreviewConfig::single(PreviewView::Front)
        .with_mode(PreviewMode::Albedo)
        .with_width(32)
        .with_height(32);
    let preview =
        render_scene_preview_with_textures(&scene, &config, &full.textures, None).unwrap();
    let png = BaoziSessionHost.encode_png(&preview.image).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
}
