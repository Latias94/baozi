use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, AuthoredTransform, Axis, CancellationToken, Handedness, Image, ImageData,
    ImageId, LogicalMesh, Material, MaterialVariant, MeshId, MetadataValue, Node, PixelFormat,
    Primitive, Scene, SceneSpace, ShadingModel, TangentAttribute, TangentBasis, TexcoordChannel,
    TexcoordValues, Texture, TextureBinding, TextureId, TextureRole, TopologyKind, TypedAttribute,
};
use baozi_eval::{
    EvalError, SceneEvaluator, ScenePose,
    audit::{
        AuditConfig, AuditFinding, AuditReport, AuditSeverity, AuditSourceFormat, AuditTarget,
        ImageAuditInput, audit_scene, audit_scene_at_pose,
    },
};

const CUBE: [[f64; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [1.0, 0.0, 1.0],
    [1.0, 1.0, 1.0],
    [0.0, 1.0, 1.0],
];
const SIDES: [[u32; 4]; 6] = [
    [0, 3, 2, 1],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [2, 3, 7, 6],
    [0, 4, 7, 3],
    [1, 2, 6, 5],
];

fn cube(size: f64, offset: [f64; 3]) -> Scene {
    let positions = CUBE.map(|point| std::array::from_fn(|i| offset[i] + point[i] * size));
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.to_vec().into());
    primitive.indices = Some(
        SIDES
            .into_iter()
            .flat_map(|[a, b, c, d]| [a, b, c, a, c, d])
            .collect(),
    );
    let normal_component = 3.0_f32.sqrt().recip();
    let normals = CUBE.map(|point| {
        point.map(|coordinate| {
            if coordinate == 0.0 {
                -normal_component
            } else {
                normal_component
            }
        })
    });
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        normals.to_vec(),
    ));
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene
}

fn audit(scene: &Scene) -> AuditReport {
    audit_scene(scene, &AuditConfig::default(), None, None).unwrap()
}

fn finding<'a>(report: &'a AuditReport, code: &str) -> &'a AuditFinding {
    report
        .findings
        .iter()
        .find(|finding| finding.code == code)
        .unwrap_or_else(|| panic!("missing {code} in {:?}", report.findings))
}

fn has_finding(report: &AuditReport, code: &str) -> bool {
    report.findings.iter().any(|finding| finding.code == code)
}

fn encoded(media_type: &str) -> Image {
    Image::new(ImageData::Encoded {
        bytes: vec![1; 3].into(),
        media_type: Some(media_type.into()),
        uri: None,
    })
}

fn external() -> Image {
    Image::new(ImageData::External {
        uri: "textures/albedo.png".into(),
        media_type: Some("image/png".into()),
    })
}

fn add_binding(scene: &mut Scene, material: &mut Material, role: TextureRole, image: ImageId) {
    let texture = scene.add_texture(Texture::new(image));
    material.bindings.push(TextureBinding::new(role, texture));
}

#[test]
fn grounded_outward_unit_cube_is_clean() {
    let report = audit(&cube(1.0, [0.0; 3]));
    assert_eq!(report.target, AuditTarget::None);
    assert_eq!(report.error_count(), 0);
    assert_eq!(report.warning_count(), 0);
    assert_eq!(report.info_count(), 0);
    assert!(!report.has_errors());
    assert!(!report.has_warnings());
    let metrics = report.metrics;
    assert!(metrics.is_watertight);
    assert_eq!(metrics.stored_vertices, 8);
    assert_eq!(metrics.evaluated_vertices, 8);
    assert_eq!(metrics.stored_triangles, 12);
    assert_eq!(metrics.evaluated_triangles, 12);
    assert_eq!(metrics.mesh_count, 1);
    assert_eq!(metrics.instance_count, 0);
    assert_eq!(metrics.surface_area, 6.0);
    assert_eq!(metrics.signed_volume, 1.0);
    assert_eq!(metrics.bounds_min_meters, Some([0.0; 3]));
    assert_eq!(metrics.bounds_max_meters, Some([1.0; 3]));
    assert_eq!(metrics.extents_meters, Some([1.0; 3]));
    assert_eq!(metrics.min_up_meters, Some(0.0));
    assert_eq!(metrics.max_extent_meters, Some(1.0));
}

#[test]
fn inverted_cube_reports_inside_out_winding_with_a_repair_hint() {
    let mut scene = cube(1.0, [0.0; 3]);
    let indices = scene.meshes[0].primitives[0].indices.as_mut().unwrap();
    for triangle in indices.as_chunks_mut::<3>().0 {
        triangle.swap(1, 2);
    }
    let report = audit(&scene);
    assert!(report.metrics.is_watertight);
    assert_eq!(report.metrics.signed_volume, -1.0);
    let inverted = finding(&report, "quality.negative_signed_volume");
    assert_eq!(inverted.severity, AuditSeverity::Warning);
    assert_eq!(inverted.metric, Some(-1.0));
    assert!(inverted.message.contains("inside-out"));
    assert_eq!(
        inverted.hint.as_deref(),
        Some("baozi convert <in> <out> --preset max")
    );
}

#[test]
fn reports_surface_defects_at_their_expected_severities() {
    let cases: &[(&[u32], &str, f64)] = &[
        (
            &[0, 1, 2, 1, 0, 4, 0, 1, 3],
            "quality.non_manifold_edges",
            1.0,
        ),
        (&[0, 1, 2, 0, 3, 4], "quality.non_manifold_vertices", 1.0),
        (
            &[0, 1, 2, 0, 1, 4],
            "quality.inconsistent_winding_edges",
            1.0,
        ),
        (&[1, 1, 2], "quality.degenerate_triangles", 1.0),
        (&[0, 1, 2, 2, 1, 0], "quality.duplicate_triangles", 1.0),
    ];
    for &(indices, code, count) in cases {
        let mut scene = cube(1.0, [0.0; 3]);
        scene.meshes[0].primitives[0].indices = Some(indices.to_vec());
        let report = audit(&scene);
        let defect = finding(&report, code);
        assert_eq!(defect.severity, AuditSeverity::Warning);
        assert_eq!(defect.metric, Some(count));
        assert!(defect.hint.is_some());
    }

    let mut scene = cube(1.0, [0.0; 3]);
    scene.meshes[0].primitives[0].indices = Some(vec![0, 1, 2]);
    let report = audit(&scene);
    assert_eq!(report.metrics.boundary_edges, 3);
    assert_eq!(
        finding(&report, "quality.open_surface").severity,
        AuditSeverity::Info
    );
}

#[test]
fn reports_floating_tiny_huge_and_distant_bounds() {
    for (size, offset, code) in [
        (1.0, [0.0, 0.5, 0.0], "bounds.ungrounded"),
        (0.001, [0.0; 3], "bounds.tiny_extent"),
        (101.0, [0.0; 3], "bounds.huge_extent"),
        (1.0, [101.0, 0.0, 0.0], "bounds.far_from_origin"),
    ] {
        let report = audit(&cube(size, offset));
        let issue = finding(&report, code);
        assert_eq!(issue.severity, AuditSeverity::Warning);
        assert!(issue.metric.is_some());
        assert!(issue.hint.is_some());
    }
    let report = audit(&Scene::new());
    assert_eq!(
        finding(&report, "bounds.empty").severity,
        AuditSeverity::Warning
    );
    assert_eq!(report.metrics.extents_meters, None);
}

#[test]
fn signed_up_axis_and_unit_scale_determine_ground_height_and_horizontal_offset() {
    let mut scene = cube(100.0, [0.0, 0.0, -150.0]);
    scene.space.up_axis = Some(Axis::NegZ);
    scene.space.unit_scale_to_meters = Some(0.01);
    let report = audit(&scene);
    assert_eq!(report.metrics.unit_scale_to_meters, 0.01);
    assert_eq!(report.metrics.min_up_meters, Some(0.5));
    assert_eq!(report.metrics.extents_meters, Some([1.0; 3]));
    assert_eq!(finding(&report, "bounds.ungrounded").metric, Some(0.5));

    let mut scene = cube(1.0, [150.0, 0.0, 0.0]);
    scene.space.up_axis = Some(Axis::PosX);
    let report = audit(&scene);
    assert_eq!(finding(&report, "bounds.ungrounded").metric, Some(150.0));
    assert!(!has_finding(&report, "bounds.far_from_origin"));

    scene.space.up_axis = Some(Axis::PosZ);
    let report = audit(&scene);
    assert_eq!(report.metrics.min_up_meters, Some(0.0));
    assert!(has_finding(&report, "bounds.far_from_origin"));
}

#[test]
fn stl_grounding_defaults_to_z_up_when_the_axis_is_unknown() {
    let stl = AuditConfig::default().with_source_format(AuditSourceFormat::Stl);
    let mut scene = cube(0.15, [0.0, -0.075, 0.0]);
    let grounded = audit_scene(&scene, &stl, None, None).unwrap();
    assert_eq!(grounded.metrics.min_up_meters, Some(0.0));
    assert!(!has_finding(&grounded, "bounds.ungrounded"));

    let floating = cube(0.15, [0.0, -0.075, 0.05]);
    let report = audit_scene(&floating, &stl, None, None).unwrap();
    assert_eq!(finding(&report, "bounds.ungrounded").metric, Some(0.05));

    let obj = AuditConfig::default().with_source_format(AuditSourceFormat::Obj);
    let report = audit_scene(&scene, &obj, None, None).unwrap();
    assert_eq!(finding(&report, "bounds.ungrounded").metric, Some(-0.075));

    scene.space = SceneSpace::GLTF;
    let report = audit_scene(&scene, &stl, None, None).unwrap();
    assert_eq!(finding(&report, "bounds.ungrounded").metric, Some(-0.075));
}

#[test]
fn metric_extents_preserve_small_dimensions_at_large_offsets() {
    let mut scene = cube(2.0, [2.0_f64.powi(53), 0.0, 0.0]);
    scene.space.unit_scale_to_meters = Some(0.01);
    let report = audit(&scene);
    assert_eq!(report.metrics.extents_meters, Some([0.02; 3]));
    assert!(has_finding(&report, "bounds.far_from_origin"));

    let config = AuditConfig::default()
        .with_ground_tolerance_meters(0.5)
        .with_min_extent_meters(2.0)
        .with_max_extent_meters(3.0);
    let scene = cube(1.0, [0.0, 0.5, 0.0]);
    let report = audit_scene(&scene, &config, None, None).unwrap();
    assert!(!has_finding(&report, "bounds.ungrounded"));
    assert!(has_finding(&report, "bounds.tiny_extent"));
    let scene = cube(4.0, [0.0; 3]);
    let report = audit_scene(&scene, &config, None, None).unwrap();
    assert!(has_finding(&report, "bounds.huge_extent"));
}

#[test]
fn pose_audit_uses_sampled_bounds_and_keeps_authored_topology() {
    let mut scene = cube(1.0, [0.0; 3]);
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, MeshId(0)).unwrap();
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], [0.0, 4.0, 0.0]]),
        )],
    ));
    let mut pose = ScenePose::default();
    SceneEvaluator::new()
        .evaluate_clip(&scene, clip, 0.5, &mut pose)
        .unwrap();
    let rest = audit(&scene);
    let posed = audit_scene_at_pose(&scene, &pose, &AuditConfig::default(), None, None).unwrap();
    assert_eq!(rest.metrics.bounds_min_meters, Some([0.0; 3]));
    assert_eq!(posed.metrics.bounds_min_meters, Some([0.0, 2.0, 0.0]));
    assert_eq!(posed.metrics.bounds_max_meters, Some([1.0, 3.0, 1.0]));
    assert_eq!(
        posed.metrics.evaluated_triangles,
        rest.metrics.evaluated_triangles
    );
    assert_eq!(posed.metrics.signed_volume, rest.metrics.signed_volume);
    assert_eq!(finding(&posed, "bounds.ungrounded").metric, Some(2.0));
    assert!(!rest.has_warnings());
}

#[test]
fn normal_maps_on_base_and_variant_materials_require_vertex_tangents_and_the_bound_uv_set() {
    for role in [TextureRole::Normal, TextureRole::ClearcoatNormal] {
        let mut scene = cube(1.0, [0.0; 3]);
        let image = scene.add_image(encoded("image/png"));
        let texture = scene.add_texture(Texture::new(image));
        let mut binding = TextureBinding::new(role, texture);
        binding.uv_set = 1;
        let mut material = Material::default();
        material.bindings.push(binding);
        let material = scene.add_material(material);
        let variant = scene.add_material_variant(MaterialVariant::default());
        let primitive = &mut scene.meshes[0].primitives[0];
        if role == TextureRole::Normal {
            primitive.material = Some(material);
        } else {
            primitive.material_variants.push((variant, material));
        }
        let uv = TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0; 2]; 8]),
        );
        primitive.texcoords.push(uv.clone());
        let report = audit(&scene);
        let tangents = finding(&report, "geometry.missing_tangents_for_normal_map");
        assert_eq!(tangents.severity, AuditSeverity::Warning);
        assert_eq!(
            tangents.hint.as_deref(),
            Some("baozi convert <in> <out> --preset gpu")
        );
        let missing_uv = finding(&report, "geometry.missing_uvs_for_textured_material");
        assert_eq!(missing_uv.severity, AuditSeverity::Warning);
        assert!(missing_uv.message.contains("UV set 1"));

        let primitive = &mut scene.meshes[0].primitives[0];
        primitive.texcoords.push(uv);
        primitive.tangents = Some(TangentAttribute::new(
            AttributeDomain::Vertex,
            vec![[1.0, 0.0, 0.0, 1.0]; 8],
            TangentBasis::SignInW,
        ));
        assert!(!audit(&scene).has_warnings());

        let corner_count = scene.meshes[0].primitives[0].corner_count();
        scene.meshes[0].primitives[0].tangents = Some(TangentAttribute::new(
            AttributeDomain::Corner,
            vec![[1.0, 0.0, 0.0, 1.0]; corner_count],
            TangentBasis::SignInW,
        ));
        assert!(!audit(&scene).has_warnings());
    }
}

#[test]
fn source_format_only_relaxes_its_missing_geometry_attributes() {
    let mut scene = cube(1.0, [0.0; 3]);
    let image = scene.add_image(encoded("image/png"));
    let texture = scene.add_texture(Texture::new(image));
    let mut material = Material::default();
    material
        .bindings
        .push(TextureBinding::new(TextureRole::Normal, texture));
    let material = scene.add_material(material);
    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.normals = None;
    primitive.material = Some(material);

    use AuditSeverity::{Info, Warning};
    for (format, normals, tangents, reason) in [
        (AuditSourceFormat::Other, Warning, Warning, None),
        (AuditSourceFormat::ThreeMf, Info, Warning, None),
        (AuditSourceFormat::Stl, Info, Warning, None),
        (AuditSourceFormat::Usd, Warning, Warning, None),
        (
            AuditSourceFormat::Obj,
            Warning,
            Info,
            Some("Wavefront OBJ has no standard vertex tangent attribute."),
        ),
    ] {
        let config = AuditConfig::default().with_source_format(format);
        let report = audit_scene(&scene, &config, None, None).unwrap();
        assert_eq!(
            finding(&report, "geometry.missing_normals").severity,
            normals
        );
        let finding_tangents = finding(&report, "geometry.missing_tangents_for_normal_map");
        assert_eq!(finding_tangents.severity, tangents, "{format:?}");
        if let Some(reason) = reason {
            assert!(finding_tangents.message.ends_with(reason));
            assert_eq!(finding_tangents.hint, None);
        } else {
            assert_eq!(
                finding_tangents.hint.as_deref(),
                Some("baozi convert <in> <out> --preset gpu")
            );
        }
        assert_eq!(
            finding(&report, "geometry.missing_uvs_for_textured_material").severity,
            Warning,
        );
    }

    // The OBJ importer retains this ordinal on every mesh, including unnamed objects.
    scene.meshes[0]
        .metadata
        .insert("obj:ordinal".into(), MetadataValue::Uint(0));
    let mut gltf = scene.meshes[0].clone();
    gltf.source_index = Some(0);
    scene.meshes.push(gltf);
    let report = audit(&scene);
    let tangents: Vec<_> = report
        .findings
        .iter()
        .filter(|finding| finding.code == "geometry.missing_tangents_for_normal_map")
        .map(|finding| finding.severity)
        .collect();
    assert_eq!(tangents, [Info, Warning]);
}

#[test]
fn stored_counts_and_evaluated_counts_respect_topology_and_optional_placements() {
    let mut scene = cube(1.0, [0.0; 3]);
    let cube = &mut scene.meshes[0].primitives[0];
    cube.topology = TopologyKind::Polygons;
    cube.indices = Some(SIDES.into_iter().flatten().collect());
    cube.polygon_face_sizes = Some(vec![4; 6]);
    let points = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]; 4].into());
    let points_mesh = scene.add_mesh(LogicalMesh::new(vec![points]));
    let node = scene.add_root_node(Node::new());
    let batched = scene.add_mesh_instance(node, MeshId(0)).unwrap();
    scene[batched].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);
    let report = audit(&scene);
    assert_eq!(report.metrics.stored_vertices, 12);
    assert_eq!(report.metrics.stored_triangles, 12);
    assert_eq!(report.metrics.evaluated_vertices, 16);
    assert_eq!(report.metrics.evaluated_triangles, 24);
    assert_eq!(report.metrics.instance_count, 1);
    assert!(!has_finding(&report, "geometry.missing_normals"));
    assert_eq!(
        finding(&report, "geometry.unplaced_meshes").metric,
        Some(1.0)
    );

    let empty = scene.add_mesh_instance(node, points_mesh).unwrap();
    scene[empty].instance_transforms = Some(Vec::new());
    scene.meshes[0].primitives[0].normals = None;
    let report = audit(&scene);
    assert_eq!(report.metrics.evaluated_vertices, 16);
    assert!(!has_finding(&report, "geometry.unplaced_meshes"));
    assert_eq!(
        finding(&report, "geometry.missing_normals").severity,
        AuditSeverity::Warning
    );

    scene[empty].instance_transforms = None;
    let report = audit(&scene);
    assert_eq!(report.metrics.evaluated_vertices, 20);
    assert_eq!(report.metrics.evaluated_triangles, 24);
}

#[test]
fn high_instancing_expansion_crosses_both_triangle_thresholds() {
    let mut scene = cube(1.0, [0.0; 3]);
    let node = scene.add_root_node(Node::new());
    let instance = scene.add_mesh_instance(node, MeshId(0)).unwrap();
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 100]);
    assert!(!has_finding(
        &audit(&scene),
        "geometry.high_instancing_expansion"
    ));

    scene[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 8_334]);
    let report = audit(&scene);
    assert_eq!(report.metrics.instance_count, 1);
    assert_eq!(report.metrics.stored_triangles, 12);
    assert_eq!(report.metrics.evaluated_triangles, 100_008);
    assert_eq!(report.metrics.evaluated_vertices, 66_672);
    assert_eq!(
        finding(&report, "geometry.high_instancing_expansion").severity,
        AuditSeverity::Warning
    );

    let mut unused = scene.meshes[0].clone();
    unused.primitives[0].indices = Some([0, 1, 2].repeat(10_000));
    let unused = scene.add_mesh(unused);
    let empty = scene.add_mesh_instance(node, unused).unwrap();
    scene[empty].instance_transforms = Some(Vec::new());
    assert!(!has_finding(
        &audit(&scene),
        "geometry.high_instancing_expansion"
    ));
}

#[test]
fn image_and_orm_findings_include_roles_severities_and_target_hints() {
    let mut scene = cube(1.0, [0.0; 3]);
    let external_image = scene.add_image(external());
    let large_image = scene.add_image(encoded("image/ktx2"));
    scene[large_image].name = Some("Packed material map".into());
    let unused = scene.add_image(encoded("image/png"));
    let mut material = Material::default();
    add_binding(
        &mut scene,
        &mut material,
        TextureRole::Occlusion,
        external_image,
    );
    for role in [
        TextureRole::MetallicRoughness,
        TextureRole::BaseColor,
        TextureRole::BaseColor,
    ] {
        add_binding(&mut scene, &mut material, role, large_image);
    }
    scene.add_material(material);

    let bytes = 65 * 1024 * 1024;
    let inputs = [
        ImageAuditInput::default().with_external_uri(true),
        ImageAuditInput::new(bytes)
            .with_format("ktx2")
            .with_dimensions(5000, 1024)
            .with_ktx2(true),
    ];
    for target in [AuditTarget::Unreal, AuditTarget::Godot, AuditTarget::Bevy] {
        let config = AuditConfig::for_target(target);
        let report = audit_scene(&scene, &config, Some(&inputs), None).unwrap();
        assert_eq!(report.target, target);
        assert_eq!(report.metrics.material_count, 1);
        assert_eq!(report.metrics.image_count, 3);
        assert_eq!(report.metrics.total_image_bytes, bytes + 3);
        assert_eq!(report.images[external_image.index()].usages, ["occlusion"]);
        let entry = &report.images[large_image.index()];
        assert_eq!(entry.name.as_deref(), Some("Packed material map"));
        assert_eq!(entry.usages, ["base_color", "metallic_roughness"]);
        assert_eq!(entry.format.as_deref(), Some("ktx2"));
        assert_eq!(entry.is_power_of_two, Some(false));
        assert_eq!(report.images[unused.index()].usages, ["unbound"]);
        for code in [
            "image.external_uri",
            "image.non_power_of_two",
            "image.oversized_dimension",
            "image.single_byte_budget",
            "image.total_byte_budget",
            "material.unpacked_orm",
        ] {
            assert_eq!(finding(&report, code).severity, AuditSeverity::Warning);
        }
        for code in ["image.ktx2_untranscodable", "image.unbound"] {
            assert_eq!(finding(&report, code).severity, AuditSeverity::Info);
        }
        assert_eq!(report.warning_count(), 6);
        assert_eq!(report.info_count(), 2);
        assert_eq!(
            finding(&report, "material.unpacked_orm").hint.as_deref(),
            Some(format!("baozi convert <in> <out> --target {}", target.as_str()).as_str())
        );
    }
}

#[test]
fn image_metadata_falls_back_to_scene_payloads_for_missing_input_rows() {
    let mut scene = cube(1.0, [0.0; 3]);
    scene.add_image(encoded("image/ktx2"));
    scene.add_image(Image::new(ImageData::Pixels {
        width: 3,
        height: 2,
        format: PixelFormat::R8,
        bytes: vec![0; 6].into(),
    }));
    scene.add_image(external());

    let report = audit(&scene);
    assert!(report.images[0].is_ktx2);
    assert_eq!(report.images[0].encoded_bytes, 3);
    assert_eq!(
        (report.images[1].width, report.images[1].height),
        (Some(3), Some(2))
    );
    assert_eq!(report.images[1].encoded_bytes, 6);
    assert_eq!(report.images[1].is_power_of_two, Some(false));
    assert!(report.images[2].is_external_uri);
    assert_eq!(report.images[2].encoded_bytes, 0);
    assert_eq!(report.metrics.total_image_bytes, 9);
    assert!(has_finding(&report, "image.external_uri"));
    assert!(has_finding(&report, "image.non_power_of_two"));

    let input = ImageAuditInput::new(5).with_dimensions(64, 32);
    let report = audit_scene(&scene, &AuditConfig::default(), Some(&[input]), None).unwrap();
    assert_eq!(report.images[0].is_power_of_two, Some(true));
    assert_eq!(report.images[1].encoded_bytes, 6);
    assert_eq!(report.images[2].encoded_bytes, 0);
    assert_eq!(report.metrics.total_image_bytes, 11);
}

#[test]
fn image_payload_flags_survive_supplied_metadata() {
    let mut scene = cube(1.0, [0.0; 3]);
    scene.add_image(Image::new(ImageData::Encoded {
        bytes: b"\xabKTX 20\xbb\r\n\x1a\n".to_vec().into(),
        media_type: None,
        uri: None,
    }));
    scene.add_image(external());
    let fallback = audit(&scene);
    assert_eq!(fallback.images[0].format.as_deref(), Some("image/ktx2"));
    let inputs = [
        ImageAuditInput::new(12),
        ImageAuditInput::default().with_dimensions(16, 16),
    ];
    let report = audit_scene(&scene, &AuditConfig::default(), Some(&inputs), None).unwrap();
    assert!(has_finding(&report, "image.ktx2_untranscodable"));
    assert!(has_finding(&report, "image.external_uri"));
}

#[test]
fn web_limits_and_explicit_budget_overrides_are_applied() {
    let mut scene = cube(1.0, [0.0; 3]);
    let bytes = 17 * 1024 * 1024;
    scene.add_image(encoded("image/png"));
    let input = [ImageAuditInput::new(bytes).with_dimensions(4096, 1024)];
    let none = audit_scene(&scene, &AuditConfig::default(), Some(&input), None).unwrap();
    assert!(!has_finding(&none, "image.oversized_dimension"));
    assert!(!has_finding(&none, "image.total_byte_budget"));
    let web = AuditConfig::for_target(AuditTarget::Web);
    let report = audit_scene(&scene, &web, Some(&input), None).unwrap();
    assert_eq!(
        finding(&report, "image.oversized_dimension")
            .hint
            .as_deref(),
        Some("baozi convert <in> <out> --max-texture-size 2048")
    );
    assert!(has_finding(&report, "image.total_byte_budget"));
    let web = web
        .with_max_texture_dimension(4096)
        .with_max_single_image_bytes(bytes)
        .with_max_total_image_bytes(bytes);
    let report = audit_scene(&scene, &web, Some(&input), None).unwrap();
    assert!(!report.has_warnings());
}

#[test]
fn orm_checks_compare_image_ids_and_detect_separate_metallic_and_roughness_maps() {
    let mut scene = cube(1.0, [0.0; 3]);
    let packed = scene.add_image(encoded("image/png"));
    let separate = scene.add_image(encoded("image/png"));
    let mut material = Material::default();
    for role in [TextureRole::Occlusion, TextureRole::MetallicRoughness] {
        add_binding(&mut scene, &mut material, role, packed);
    }
    scene.add_material(material);
    let config = AuditConfig::for_target(AuditTarget::Unreal);
    let report = audit_scene(&scene, &config, None, None).unwrap();
    assert!(!has_finding(&report, "material.unpacked_orm"));

    let mut material = Material::default();
    add_binding(&mut scene, &mut material, TextureRole::Metallic, packed);
    add_binding(&mut scene, &mut material, TextureRole::Roughness, packed);
    add_binding(&mut scene, &mut material, TextureRole::Roughness, separate);
    scene.materials[0] = material;
    let report = audit_scene(&scene, &config, None, None).unwrap();
    assert!(has_finding(&report, "material.unpacked_orm"));
    for target in [AuditTarget::None, AuditTarget::Unity, AuditTarget::Web] {
        let report = audit_scene(&scene, &AuditConfig::for_target(target), None, None).unwrap();
        assert!(!has_finding(&report, "material.unpacked_orm"));
    }
}

#[test]
fn target_checks_report_incompatible_shading_and_specified_space_conventions() {
    let mut scene = cube(1.0, [0.0; 3]);
    for shading_model in [
        ShadingModel::LegacyPhong,
        ShadingModel::PbrSpecularGlossiness,
    ] {
        let mut material = Material::default();
        material.shading_model = shading_model;
        scene.add_material(material);
    }
    let report = audit(&scene);
    assert_eq!(report.info_count(), 0);
    for target in [AuditTarget::Bevy, AuditTarget::Godot, AuditTarget::Web] {
        let config = AuditConfig::for_target(target);
        scene.space = SceneSpace::UNKNOWN;
        let report = audit_scene(&scene, &config, None, None).unwrap();
        assert!(!has_finding(&report, "space.non_gltf_conventions"));
        assert_eq!(report.info_count(), 2);
        assert_eq!(
            finding(&report, "material.non_pbr_shading").severity,
            AuditSeverity::Info
        );
        for space in [
            SceneSpace {
                up_axis: Some(Axis::PosX),
                ..SceneSpace::GLTF
            },
            SceneSpace {
                handedness: Some(Handedness::LeftHanded),
                ..SceneSpace::GLTF
            },
            SceneSpace {
                unit_scale_to_meters: Some(0.01),
                ..SceneSpace::GLTF
            },
        ] {
            scene.space = space;
            let report = audit_scene(&scene, &config, None, None).unwrap();
            let convention = finding(&report, "space.non_gltf_conventions");
            assert_eq!(convention.severity, AuditSeverity::Info);
            assert_eq!(
                convention.hint.as_deref(),
                Some(format!("baozi convert <in> <out> --target {}", target.as_str()).as_str())
            );
        }
    }
}

#[test]
fn invalid_scenes_return_a_report_with_safe_counts_and_images() {
    let mut scene = cube(1.0, [0.0; 3]);
    let node = scene.add_root_node(Node::new());
    let instance = scene.add_mesh_instance(node, MeshId(0)).unwrap();
    scene[instance].mesh = MeshId(u32::MAX);
    scene.add_image(external());
    let mut material = Material::default();
    material.bindings.push(TextureBinding::new(
        TextureRole::BaseColor,
        TextureId(u32::MAX),
    ));
    scene.add_material(material);
    assert!(scene.validate().is_err());
    for report in [
        audit(&scene),
        audit_scene_at_pose(
            &scene,
            &ScenePose::default(),
            &AuditConfig::default(),
            None,
            None,
        )
        .unwrap(),
    ] {
        assert!(report.has_errors());
        assert_eq!(report.error_count(), 1);
        assert_eq!(
            finding(&report, "scene.invalid").severity,
            AuditSeverity::Error
        );
        assert_eq!(report.metrics.stored_triangles, 12);
        assert_eq!(report.metrics.evaluated_triangles, 0);
        assert_eq!(report.metrics.instance_count, 1);
        assert_eq!(report.metrics.bounds_min_meters, None);
        assert!(report.images[0].is_external_uri);
    }
}

#[test]
fn invalid_unit_scales_are_structural_errors() {
    let mut scene = cube(1.0, [0.0; 3]);
    for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        scene.space.unit_scale_to_meters = Some(scale);
        let report = audit(&scene);
        assert_eq!(
            finding(&report, "scene.invalid").severity,
            AuditSeverity::Error
        );
        assert_eq!(report.metrics.bounds_min_meters, None);
        assert!(report.metrics.unit_scale_to_meters.is_finite());
    }
}

#[test]
fn both_entrypoints_honor_cancellation() {
    let scene = cube(1.0, [0.0; 3]);
    let pose = ScenePose::from_rest(&scene).unwrap();
    let config = AuditConfig::default();
    let token = CancellationToken::new();
    assert_eq!(
        audit_scene(&scene, &config, None, Some(&token)).unwrap(),
        audit(&scene)
    );
    token.cancel();
    assert_eq!(
        audit_scene(&scene, &config, None, Some(&token)),
        Err(EvalError::Cancelled)
    );
    assert_eq!(
        audit_scene_at_pose(&scene, &pose, &config, None, Some(&token)),
        Err(EvalError::Cancelled)
    );
}

#[test]
fn finding_severities_and_targets_have_stable_lowercase_names() {
    for (severity, label) in [
        (AuditSeverity::Info, "info"),
        (AuditSeverity::Warning, "warning"),
        (AuditSeverity::Error, "error"),
    ] {
        assert_eq!(severity.as_str(), label);
    }
    for (target, label) in [
        (AuditTarget::None, "none"),
        (AuditTarget::Unity, "unity"),
        (AuditTarget::Unreal, "unreal"),
        (AuditTarget::Godot, "godot"),
        (AuditTarget::Bevy, "bevy"),
        (AuditTarget::Web, "web"),
    ] {
        assert_eq!(target.as_str(), label);
    }
}
