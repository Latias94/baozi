mod common;

use std::path::PathBuf;

use baozi::Scene;
use baozi::scene::{AttributeDomain, Axis, LocalAxes, SceneSpace, TextureRole, TopologyKind};
use baozi_asset_consumer::{evaluate, load_for_render};
use baozi_render_wgpu::{CameraInput, RenderSettings, RenderedFrame};

const CASES: [(&str, &[u32], bool); 8] = [
    ("BoxTextured", &[36], true),
    ("BoxInterleaved", &[36], false),
    ("SimpleMeshes", &[3, 3], false),
    ("SimpleSkin", &[24], false),
    ("RiggedSimple", &[564], false),
    ("AnimatedMorphCube", &[36], false),
    ("MorphPrimitivesTest", &[72, 24], true),
    ("CesiumMan", &[14_016], true),
];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../assets/fixtures/upstream/Models")
        .join(name)
        .join("glTF")
        .join(format!("{name}.gltf"))
}

#[test]
fn all_eight_khronos_base_poses_draw_visible_indexed_primitives() {
    let renderer = common::renderer();
    let settings = RenderSettings {
        width: 197,
        height: 151,
        ..Default::default()
    };
    for (name, counts, textured) in CASES {
        let path = fixture(name);
        let frame = renderer
            .render_file(&path, None, 0.0, settings)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let scene = load_for_render(path).unwrap();
        assert_eq!(scene.space, SceneSpace::WGPU, "{name}");
        assert_eq!(
            frame.linear_rgba.len(),
            (settings.width * settings.height) as usize,
            "{name}"
        );
        assert_eq!(frame.draw_ids.len(), frame.linear_rgba.len(), "{name}");
        assert_eq!(
            frame
                .draws
                .iter()
                .map(|draw| draw.index_count)
                .collect::<Vec<_>>(),
            counts,
            "{name}"
        );
        for draw in &frame.draws {
            let instance = &scene[draw.instance];
            let primitive = &scene[instance.mesh].primitives[draw.primitive];
            assert_eq!(primitive.topology, TopologyKind::Triangles, "{name}");
            assert!(primitive.indices.is_some(), "{name}");
            assert!(
                primitive
                    .normals
                    .iter()
                    .all(|normal| normal.domain == AttributeDomain::Vertex),
                "{name}"
            );
            assert!(
                primitive
                    .tangents
                    .iter()
                    .all(|tangent| tangent.domain == AttributeDomain::Vertex),
                "{name}"
            );
            assert!(
                primitive
                    .texcoords
                    .iter()
                    .all(|uv| uv.domain == AttributeDomain::Vertex),
                "{name}"
            );
            assert!(draw.visible_pixels > 32, "{name}: {draw:?}");
        }
        assert!(frame.draw_ids.contains(&0), "{name}: missing clear pixels");
        assert!(
            frame
                .draw_ids
                .iter()
                .zip(&frame.linear_rgba)
                .all(|(&id, pixel)| {
                    if id == 0 {
                        *pixel == [0.0; 4]
                    } else {
                        pixel[3] == 1.0
                    }
                }),
            "{name}"
        );
        if textured {
            let mut flat = scene.clone();
            for material in &mut flat.materials {
                material
                    .bindings
                    .retain(|binding| binding.role != TextureRole::BaseColor);
            }
            let flat = renderer.render(&flat, None, 0.0, settings).unwrap();
            assert_eq!(
                flat.draw_ids, frame.draw_ids,
                "{name}: opaque coverage changed with texture"
            );
            let (covered, change) = common_covered_change(&frame, &flat);
            assert!(
                covered > 32 && change > 0.1,
                "{name}: texture changed no visible texels ({covered}, {change})"
            );
        }
        eprintln!("{name}: {}", frame.report());
    }
}

#[test]
fn base_pose_evaluates_shared_nodes_skin_and_nonzero_default_morph() {
    let scene = load_for_render(fixture("SimpleMeshes")).unwrap();
    let evaluated = evaluate(&scene, None, 0.0).unwrap();
    let [first, second] = evaluated.draws.as_slice() else {
        panic!("SimpleMeshes has two instances");
    };
    assert_eq!(scene[first.instance].mesh, scene[second.instance].mesh);
    for (&a, &b) in first.positions.iter().zip(&second.positions) {
        common::near(b, [a[0] - 1.0, a[1], a[2]], 0.00001);
    }

    let mut scene = load_for_render(fixture("MorphPrimitivesTest")).unwrap();
    let morphed = evaluate(&scene, None, 0.0).unwrap();
    assert_eq!(scene.meshes[0].default_morph_weights, [0.5]);
    scene.meshes[0].default_morph_weights[0] = 0.0;
    let rest = evaluate(&scene, None, 0.0).unwrap();
    assert_eq!(morphed.draws.len(), 2);
    for (morph, rest) in morphed.draws.iter().zip(&rest.draws) {
        assert_ne!(morph.positions, rest.positions);
    }

    let scene = load_for_render(fixture("SimpleSkin")).unwrap();
    let rest = evaluate(&scene, None, 0.0).unwrap();
    let bent = evaluate(&scene, Some(0), 1.0).unwrap();
    assert!(scene[rest.draws[0].instance].skin.is_some());
    assert_ne!(rest.draws[0].positions, bent.draws[0].positions);
}

#[test]
fn upstream_animation_anchors_reach_lit_gpu_pixels() {
    let renderer = common::renderer();
    for (name, corner, eye, half_extent, time, expected_position, expected_normal) in [
        (
            "RiggedSimple",
            427,
            [-1.5, 2.0, -10.0],
            4.0,
            1.083_333_015_441_894_5,
            [-2.348_135_5, 3.947_126_6, -0.415_819_8],
            [-0.544_635_06, 0.838_673_1, 0.0],
        ),
        (
            "AnimatedMorphCube",
            18,
            [0.0, 0.0, -10.0],
            1.5,
            2.099_999_427_795_41,
            [1.0, 0.999_999_8, 0.919_769_1],
            [0.0, 0.207_576_4, -0.978_218_8],
        ),
    ] {
        let mut scene = load_for_render(fixture(name)).unwrap();
        let pose = evaluate(&scene, Some(0), time).unwrap();
        // Original accessor anchors, rotated 180 degrees around Y by ConvertSpace.
        let draw = &pose.draws[0];
        let primitive = &scene[scene[draw.instance].mesh].primitives[draw.primitive];
        let vertex = primitive.vertex_index(corner);
        common::near(draw.positions[vertex], expected_position, 0.0002);
        common::near(
            draw.normals.as_ref().unwrap()[vertex],
            expected_normal,
            0.0002,
        );
        let settings = fixed_camera(&mut scene, eye, half_extent);
        let rest = renderer.render(&scene, None, 0.0, settings).unwrap();
        let animated = renderer.render(&scene, Some(0), time, settings).unwrap();
        let (covered, change) = common_covered_change(&rest, &animated);
        assert!(
            covered > 32 && change > 0.002,
            "{name}: animation changed no common lit pixels ({covered}, {change})"
        );
    }
}

fn fixed_camera(scene: &mut Scene, eye: [f32; 3], half_extent: f32) -> RenderSettings {
    let node = common::camera(
        scene,
        eye,
        LocalAxes {
            right: Axis::NegX,
            up: Axis::PosY,
            forward: Axis::PosZ,
        },
        half_extent,
    );
    RenderSettings {
        width: 128,
        height: 128,
        camera: CameraInput::Node(node),
    }
}

fn common_covered_change(a: &RenderedFrame, b: &RenderedFrame) -> (usize, f32) {
    let mut count = 0;
    let mut error = 0.0_f32;
    for ((&left_id, &right_id), (&left, &right)) in a
        .draw_ids
        .iter()
        .zip(&b.draw_ids)
        .zip(a.linear_rgba.iter().zip(&b.linear_rgba))
    {
        if left_id != 0 && left_id == right_id {
            count += 1;
            for lane in 0..3 {
                error = error.max((left[lane] - right[lane]).abs());
            }
        }
    }
    (count, error)
}
