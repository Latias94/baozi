use baozi::{
    Mat4, Scene, Vec3,
    eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose},
    postprocess::{PostProcessDiagnostic, PostProcessErrorKind},
    scene::{
        AnimationClipId, AttributeDomain, FrontFaceWinding, Handedness, ImageData, Primitive,
        TangentBasis, TexcoordValues, TextureRole, TopologyKind,
    },
};

use crate::edit_lifecycle::{EditResult, run};

fn edited(result: &Option<EditResult>) -> &[PostProcessDiagnostic] {
    result
        .as_ref()
        .expect("seed must reach the pipeline step")
        .as_ref()
        .expect("pipeline step must succeed")
}

fn assert_cancelled(result: &Option<EditResult>) {
    let error = result
        .as_ref()
        .expect("seed must reach the pipeline step")
        .as_ref()
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
}

fn source_scene(seed: &[u8]) -> Scene {
    let mut input = seed.to_vec();
    input[1] = 0;
    run(&input).unwrap().scene
}

fn assert_positive_z(primitive: &Primitive, domain: AttributeDomain, count: usize) {
    let normals = primitive.normals.as_ref().unwrap();
    assert_eq!(normals.domain, domain);
    assert_eq!(normals.values, vec![[0.0, 0.0, 1.0]; count]);
}

#[test]
fn typed_vrm_survives_scene_append_extract_and_compaction() {
    let seed = include_bytes!("../corpus/edit_lifecycle/vrm_remap.bin");
    let source = source_scene(seed);
    let scene = run(seed).unwrap().scene;
    assert_eq!(scene.nodes.len(), source.nodes.len());
    assert_eq!(scene.materials.len(), source.materials.len());
    let vrm = scene.vrm.as_deref().unwrap();
    let source_hips = source.vrm.as_deref().unwrap().human_bone("hips").unwrap();
    let hips = vrm.human_bone("hips").unwrap();
    assert_eq!(scene[hips].name, source[source_hips].name);
    let head = vrm.human_bone("head").unwrap();
    assert_eq!(scene[head].name.as_deref(), Some("Head"));
    assert_eq!(
        vrm.spring_bone.as_ref().unwrap().springs[0].joints[0].node,
        head
    );
    assert_eq!(vrm.node_constraints[0].node, head);
    assert_eq!(vrm.node_constraints[0].constraint.source, hips);
    let expressions = vrm.avatar.as_ref().unwrap().expressions.as_ref().unwrap();
    let facial_material = expressions.custom["extensions"].material_color_binds[0].material;
    assert_eq!(scene[facial_material].name.as_deref(), Some("Face"));
    let extracted = scene.extract_subtree(hips).unwrap();
    assert!(
        extracted
            .vrm
            .as_deref()
            .unwrap()
            .human_bone("head")
            .is_some()
    );
}

#[test]
fn triangulation_preserves_quad_positions_and_remaps_corner_uvs() {
    let seed = include_bytes!("../corpus/edit_lifecycle/triangulate_quad.bin");
    let source = source_scene(seed);
    assert_eq!(
        source.meshes[0].primitives[0].polygon_face_sizes.as_deref(),
        Some(&[4][..])
    );
    let run = run(seed).unwrap();
    assert!(edited(&run.triangulation).is_empty());
    let primitive = &run.scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert!(primitive.polygon_face_sizes.is_none());
    assert_eq!(primitive.face_count(), 2);
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2, 0, 2, 3][..]));
    assert_eq!(
        primitive.positions,
        source.meshes[0].primitives[0].positions
    );
    let uv = &primitive.texcoords[0];
    assert_eq!(uv.domain, AttributeDomain::Corner);
    assert_eq!(
        uv.values,
        TexcoordValues::Vec2(vec![
            [0., 0.],
            [1., 0.],
            [1., 1.],
            [0., 0.],
            [1., 1.],
            [0., 1.]
        ])
    );
}

#[test]
fn smooth_and_flat_normals_use_corner_and_face_domains() {
    let run_smooth = run(include_bytes!(
        "../corpus/edit_lifecycle/normals_smooth.bin"
    ))
    .unwrap();
    assert!(edited(&run_smooth.normals).is_empty());
    let primitive = &run_smooth.scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions.len(), 4);
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2, 0, 2, 3][..]));
    assert_eq!(primitive.smoothing_groups.as_deref(), Some(&[1, 1][..]));
    assert_positive_z(primitive, AttributeDomain::Corner, 6);
    let uv = &primitive.texcoords[0];
    assert_eq!(uv.domain, AttributeDomain::Corner);
    let TexcoordValues::Vec2(values) = &uv.values else {
        panic!("expected two-dimensional UVs");
    };
    assert_eq!((values[0], values[3]), ([0., 0.], [0.25, 0.25]));

    let run_flat = run(include_bytes!("../corpus/edit_lifecycle/normals_flat.bin")).unwrap();
    assert!(edited(&run_flat.normals).is_empty());
    assert_positive_z(
        &run_flat.scene.meshes[0].primitives[0],
        AttributeDomain::Face,
        1,
    );
}

#[test]
fn replacement_overwrites_authored_normals() {
    let seed = include_bytes!("../corpus/edit_lifecycle/normals_replace.bin");
    let source = source_scene(seed);
    let original = &source.meshes[0].primitives[0];
    assert_eq!(
        original.normals.as_ref().unwrap().values,
        [[1.0, 0.0, 0.0]; 3]
    );
    let run = run(seed).unwrap();
    assert!(edited(&run.normals).is_empty());
    let primitive = &run.scene.meshes[0].primitives[0];
    assert_eq!(primitive.indices, original.indices);
    assert_positive_z(primitive, AttributeDomain::Corner, 3);
}

#[test]
fn conversion_reflects_and_scales_positions_without_changing_front_winding() {
    let run = run(include_bytes!(
        "../corpus/edit_lifecycle/space_centimeters.bin"
    ))
    .unwrap();
    assert!(edited(&run.conversion).is_empty());
    assert_eq!(run.scene.space.handedness, Some(Handedness::LeftHanded));
    assert_eq!(run.scene.space.unit_scale_to_meters, Some(0.01));
    assert_eq!(
        run.scene.space.front_face_winding,
        Some(FrontFaceWinding::CounterClockwise)
    );
    let primitive = &run.scene.meshes[0].primitives[0];
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
    assert_eq!(
        primitive.positions.as_f32().unwrap(),
        [
            [-100., 200., 300.],
            [-200., 200., 300.],
            [-100., 400., 300.]
        ]
    );
}

#[test]
fn combined_pipeline_triangulates_and_generates_normals_on_both_meshes() {
    let seed = include_bytes!("../corpus/edit_lifecycle/prepare_two_meshes.bin");
    let run_success = run(seed).unwrap();
    assert!(edited(&run_success.preparation).is_empty());
    assert!(run_success.triangulation.is_none());
    assert!(run_success.normals.is_none());
    assert_eq!(run_success.scene.meshes.len(), 2);
    for (mesh, height) in run_success.scene.meshes.iter().zip([0.0, 1.0]) {
        let primitive = &mesh.primitives[0];
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2, 0, 2, 3][..]));
        assert!(
            primitive
                .positions
                .as_f32()
                .unwrap()
                .iter()
                .all(|p| p[2] == height)
        );
        assert_positive_z(primitive, AttributeDomain::Corner, 6);
    }

    let mut cancelled = seed.to_vec();
    cancelled[3] = 1;
    let run_cancelled = run(&cancelled).unwrap();
    assert_cancelled(&run_cancelled.preparation);
    assert_eq!(run_cancelled.scene, source_scene(seed));
}

#[test]
fn individual_edits_stay_on_the_selected_primitive_before_scene_conversion() {
    let seed = include_bytes!("../corpus/edit_lifecycle/workflow_two_meshes.bin");
    let mut before_conversion = *seed;
    before_conversion[1] &= !4;
    let source = source_scene(seed);
    let prepared = run(&before_conversion).unwrap();
    assert!(edited(&prepared.triangulation).is_empty());
    assert!(edited(&prepared.normals).is_empty());
    assert_eq!(prepared.scene.meshes[0], source.meshes[0]);
    let panel = &prepared.scene.meshes[1].primitives[0];
    assert_eq!(panel.topology, TopologyKind::Triangles);
    assert_eq!(panel.face_count(), 2);
    assert_positive_z(panel, AttributeDomain::Corner, 6);

    let complete = run(seed).unwrap();
    assert!(edited(&complete.conversion).is_empty());
    assert_eq!(
        complete.scene.meshes[0].primitives[0].positions.get_f32(1),
        [-100., 0., 0.]
    );
    let panel = &complete.scene.meshes[1].primitives[0];
    assert_eq!(panel.positions.get_f32(0), [-100., 100., 100.]);
    assert_eq!(panel.indices.as_deref(), Some(&[0, 1, 2, 0, 2, 3][..]));
    assert_positive_z(panel, AttributeDomain::Corner, 6);
}

#[test]
fn ply_workflow_triangulates_generates_normals_and_declares_units() {
    let run = run(include_bytes!(
        "../corpus/edit_lifecycle/workflow_quad_ply.bin"
    ))
    .unwrap();
    assert!(edited(&run.triangulation).is_empty());
    assert!(edited(&run.normals).is_empty());
    assert!(edited(&run.conversion).is_empty());
    assert_eq!(run.scene.space.handedness, Some(Handedness::RightHanded));
    assert_eq!(run.scene.space.unit_scale_to_meters, Some(1.0));
    let primitive = &run.scene.meshes[0].primitives[0];
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2, 0, 2, 3][..]));
    assert_eq!(
        primitive.positions.as_f32().unwrap(),
        [[0., 0., 0.], [2., 0., 0.], [2., 3., 0.], [0., 3., 0.]]
    );
    assert_positive_z(primitive, AttributeDomain::Corner, 6);
}

#[test]
fn glb_workflow_bakes_static_world_positions() {
    let seed = include_bytes!("../corpus/edit_lifecycle/pretransform_glb.bin");
    let run = run(seed).expect("GLB seed must reach the flagged pipeline");
    assert!(edited(&run.preparation).is_empty());
    assert_eq!(
        run.scene.meshes[0].primitives[0]
            .positions
            .as_f32()
            .unwrap(),
        [[2., 3., 4.], [3., 3., 4.], [2., 4., 4.]]
    );
    let node = run.scene.mesh_instances[0].node;
    assert_eq!(
        run.scene.compute_world_transforms()[node.index()],
        Mat4::IDENTITY
    );
}

#[test]
fn quality_preset_prepares_skinned_gltf_and_limits_joint_weights() {
    let seed = include_bytes!("../corpus/edit_lifecycle/skinned_valid.bin");
    let run = run(seed).expect("skinned glTF seed must reach the quality preset");
    edited(&run.preparation);
    let scene = &run.scene;
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.tangents.as_ref().unwrap().basis,
        TangentBasis::MikkTSpace(0)
    );
    assert_eq!(
        primitive.influences.as_ref().unwrap().row(0),
        Some(([0].as_slice(), [1.0].as_slice()))
    );
    assert!(primitive.bounds.is_some());
    assert_eq!(scene[scene.mesh_instances[0].skin.unwrap()].joints.len(), 2);
    assert!(matches!(primitive.morph_deltas.as_slice(), [delta] if delta.positions.is_some()));
    let [binding] = scene[primitive.material.unwrap()].bindings.as_slice() else {
        panic!("expected one texture binding in the skinned seed");
    };
    assert_eq!(binding.role, TextureRole::BaseColor);
    let image = &scene[scene[binding.texture].image];
    assert!(
        matches!(&image.data, ImageData::Encoded { bytes, .. } if bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
    );
}

#[test]
fn max_preset_bakes_uvs_and_preserves_split_skinned_draws() {
    let seed = include_bytes!("../corpus/edit_lifecycle/max_optimization.bin");
    let run = run(seed).expect("skinned glTF seed must reach the max quality preset");
    edited(&run.preparation);
    let scene = &run.scene;
    assert_eq!(scene.mesh_instances.len(), 1);
    let instance = &scene.mesh_instances[0];
    assert_eq!(scene[instance.skin.unwrap()].joints.len(), 1);
    let primitives = &scene[instance.mesh].primitives;
    assert_eq!(primitives.len(), 2);
    for primitive in primitives {
        assert_eq!(primitive.face_count(), 1);
        assert!(primitive.bounds.is_some());
        let binding = &scene[primitive.material.unwrap()].bindings[0];
        assert_eq!(binding.transform, Default::default());
        let baozi::scene::TexcoordValues::Vec2(uvs) =
            &primitive.texcoords[binding.uv_set as usize].values
        else {
            panic!("expected baked 2D UVs");
        };
        assert!(
            uvs.iter()
                .all(|uv| (0.25..=0.75).contains(&uv[0]) && (0.5..=1.0).contains(&uv[1]))
        );
    }
    assert_eq!(scene.animations[0].channels.len(), 2);
}

#[test]
fn flagged_pipeline_selects_bake_texture_transforms_on_its_own() {
    let mut seed = *include_bytes!("../corpus/edit_lifecycle/max_optimization.bin");
    seed[1..4].copy_from_slice(&[0x80, 0, 1 << 3]);
    let source = source_scene(&seed);
    let input = &source.meshes[0].primitives[0];
    let unbaked = &source[input.material.unwrap()].bindings[0];
    assert_ne!(unbaked.transform, Default::default());

    let run = run(&seed).unwrap();
    edited(&run.preparation);
    let [primitive] = run.scene.meshes[0].primitives.as_slice() else {
        panic!("baking alone must preserve the skinned primitive");
    };
    let baked = &run.scene[primitive.material.unwrap()].bindings[0];
    assert_eq!(baked.transform, Default::default());
    assert_ne!(primitive.texcoords, input.texcoords);
}

#[test]
fn crossing_polygon_produces_a_warning_and_no_triangles() {
    let seed = include_bytes!("../corpus/edit_lifecycle/rejected_polygon.bin");
    let source = source_scene(seed);
    let run = run(seed).unwrap();
    let [warning] = edited(&run.triangulation) else {
        panic!("expected one triangulation diagnostic");
    };
    assert_eq!(warning.pass, "triangulate");
    assert!(warning.message.contains("skipped 1 polygons"));
    let primitive = &run.scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert_eq!(primitive.indices.as_deref(), Some(&[][..]));
    assert_eq!(primitive.face_count(), 0);
    assert_eq!(
        primitive.positions,
        source.meshes[0].primitives[0].positions
    );
}

#[test]
fn missing_source_conventions_inherit_the_target_without_moving_vertices() {
    let seed = include_bytes!("../corpus/edit_lifecycle/rejected_space.bin");
    let source = source_scene(seed);
    assert_eq!(source.space.handedness, None);
    let mut reflected = *seed;
    reflected[2] |= 4;
    for (input, handedness, scale) in [
        (seed.as_slice(), Handedness::RightHanded, 1.0),
        (reflected.as_slice(), Handedness::LeftHanded, 0.01),
    ] {
        let run = run(input).unwrap();
        assert!(edited(&run.conversion).is_empty());
        assert_eq!(run.scene.space.handedness, Some(handedness));
        assert_eq!(run.scene.space.unit_scale_to_meters, Some(scale));
        assert_eq!(run.scene.meshes, source.meshes);
    }
}

#[test]
fn pre_execution_cancellation_preserves_each_original_scene() {
    for seed in [
        include_bytes!("../corpus/edit_lifecycle/cancel_triangulate.bin").as_slice(),
        include_bytes!("../corpus/edit_lifecycle/cancel_normals.bin").as_slice(),
        include_bytes!("../corpus/edit_lifecycle/cancel_space.bin").as_slice(),
    ] {
        let run = run(seed).unwrap();
        let result = run.triangulation.or(run.normals).or(run.conversion);
        assert_cancelled(&result);
        assert_eq!(run.scene, source_scene(seed));
    }
}

#[test]
fn grounds_and_bakes_static_geometry_without_moving_the_original_on_cancel() {
    let seed = include_bytes!("../corpus/edit_lifecycle/normalize_ground.bin");
    let report = run(seed).unwrap();
    assert!(edited(&report.normalization).is_empty());
    let bounds = report.scene.compute_bounds().unwrap();
    assert_eq!(bounds.min, Vec3::new(-0.5, 0.0, 0.0));
    assert_eq!(bounds.max, Vec3::new(0.5, 0.5, 0.0));
    let worlds = report.scene.compute_world_transforms();
    let placements: Vec<_> = report.scene.placements(&worlds).collect();
    assert_eq!(placements.len(), 1);
    assert_eq!(placements[0].transform, Mat4::IDENTITY);
    let mut cancelled = *seed;
    cancelled[3] = 1;
    let report = run(&cancelled).unwrap();
    assert_cancelled(&report.normalization);
    assert_eq!(report.scene, source_scene(seed));
}

#[test]
fn normalized_animated_scene_bakes_its_skin_and_morphs_at_the_selected_time() {
    let seed = include_bytes!("../corpus/edit_lifecycle/normalize_bake_frame.bin");
    let mut just_normalize = *seed;
    just_normalize[1] &= !0x40;
    let staged = run(&just_normalize).unwrap();
    assert!(edited(&staged.normalization).is_empty());
    assert_eq!(staged.scene.roots.len(), 1);
    assert_eq!(staged.scene.compute_bounds().unwrap().max_extent(), 1.0);
    let clip = AnimationClipId::new(0);
    let time = staged.scene[clip].duration * 0.37;
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    evaluator
        .evaluate_clip(&staged.scene, clip, time, &mut pose)
        .unwrap();
    let mut expected = EvaluatedPrimitive::default();
    evaluator
        .deform_primitive(
            &staged.scene,
            &pose,
            baozi::scene::MeshInstanceId(0),
            0,
            &mut expected,
        )
        .unwrap();

    let report = run(seed).unwrap();
    assert!(report.baking.unwrap().is_ok());
    assert!(report.scene.animations.is_empty());
    assert!(report.scene.skins.is_empty());
    let instance = &report.scene.mesh_instances[0];
    let primitive = &report.scene[instance.mesh].primitives[0];
    let worlds = report.scene.compute_world_transforms();
    let placement = report.scene.placements(&worlds).next().unwrap();
    assert_eq!(primitive.positions.len(), expected.positions.len());
    let baked_corner = placement
        .transform
        .transform_point3(primitive.positions.get_f32(2).into());
    // Vertex 2 receives 25% of the animated joint offset and a 0.435-weight morph.
    assert!((baked_corner - Vec3::new(0.5, 0.5925, 0.2175)).length() < 1e-5);
    for (index, expected) in expected.positions.into_iter().enumerate() {
        let actual = placement
            .transform
            .transform_point3(primitive.positions.get_f32(index).into());
        assert!((actual - Vec3::from_array(expected)).length() < 1e-5);
    }
}

#[test]
fn cancellation_keeps_triangulation_and_allows_conversion_to_continue() {
    let seed = include_bytes!("../corpus/edit_lifecycle/workflow_cancel_normals.bin");
    let run_cancelled = run(seed).unwrap();
    assert!(edited(&run_cancelled.triangulation).is_empty());
    assert_cancelled(&run_cancelled.normals);
    assert!(edited(&run_cancelled.conversion).is_empty());
    let primitive = &run_cancelled.scene.meshes[0].primitives[0];
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2, 0, 2, 3][..]));
    assert_eq!(primitive.positions.get_f32(2), [-200., 300., 0.]);
    assert!(primitive.normals.is_none());
}

#[test]
fn rejected_conversion_discards_partially_edited_geometry() {
    let seed = b"\x00\x04\x04\x00v 1 0 0\nv 3e38 0 0\nv 0 1 0\nf 1 2 3\n";
    let run = run(seed).unwrap();
    let error = run.conversion.unwrap().unwrap_err();
    assert!(
        matches!(error.kind(), PostProcessErrorKind::Invalid(message) if message.contains("exceeds f32 range"))
    );
    assert_eq!(run.scene, source_scene(seed));
}

#[test]
fn malformed_and_oversize_inputs_stop_before_edits() {
    assert!(run(&[]).is_none());
    assert!(run(&[0, 7, 0]).is_none());
    assert!(run(&[0, 7, 0, 0, 0xff]).is_none());
    assert!(run(&[0; 4 + 8 * 1024 + 1]).is_none());

    let mut faces = b"\x00\x08\x00\x00v 0 0 0\nv 1 0 0\nv 0 1 0\n".to_vec();
    faces.extend_from_slice(&b"f 1 2 3\n".repeat(64));
    assert!(run(&faces).is_some());
    faces.extend_from_slice(b"f 1 2 3\n");
    assert!(run(&faces).is_none());
}
