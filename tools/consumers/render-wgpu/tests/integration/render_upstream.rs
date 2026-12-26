use crate::common;
#[path = "../../../assets/tests/support/gltf_corpus.rs"]
mod gltf_corpus;

use std::path::Path;
use std::process::Command;

use baozi::Scene;
use baozi::export::ExportMode;
use baozi::scene::{AttributeDomain, Axis, LocalAxes, SceneSpace, TextureRole, TopologyKind};
use baozi_asset_consumer::{evaluate, load_for_render, prepare_for_render};
use baozi_render_wgpu::{CameraInput, RenderSettings, RenderedFrame};

use gltf_corpus::{import_khronos, khronos_fixture as fixture, roundtrip};

const CASES: [(&str, &[u32], bool, usize); 10] = [
    ("BoxTextured", &[36], true, 32),
    ("BoxInterleaved", &[36], false, 32),
    ("SimpleMeshes", &[3, 3], false, 32),
    ("SimpleSkin", &[24], false, 32),
    ("RiggedSimple", &[564], false, 32),
    ("AnimatedMorphCube", &[36], false, 32),
    ("MorphPrimitivesTest", &[72, 24], true, 32),
    ("CesiumMan", &[14_016], true, 32),
    (
        "AttenuationTest",
        &[
            36, 36, 36, 36, 36, 120, 36, 36, 36, 36, 36, 180, 36, 36, 36, 36, 36, 6, 6, 6, 6, 6, 6,
        ],
        true,
        0,
    ),
    (
        "SpecularTest",
        &[
            84, 3840, 3840, 3840, 3840, 3840, 19_200, 3840, 3840, 3840, 3840, 3840, 19_200, 3840,
            3840, 3840, 3840, 3840, 19_200, 3840, 3840, 3840, 3840, 3840,
        ],
        true,
        32,
    ),
];

#[test]
fn rooted_cli_rejects_escaping_paths_before_gpu_setup() {
    let contained = fixture("BoxInterleaved");
    let root = contained.parent().unwrap().parent().unwrap();
    let escaped = fixture("BoxTextured").canonicalize().unwrap();
    for (asset, diagnostic) in [
        ("../BoxTextured/glTF/BoxTextured.gltf", "Escape"),
        (escaped.to_str().unwrap(), "OutsideRoot"),
    ] {
        assert_cli_rejection(root, asset, diagnostic);
    }
}

#[test]
#[cfg(unix)]
fn rooted_cli_rejects_primary_and_sidecar_symlinks_outside_root() {
    use std::{fs, os::unix::fs::symlink};

    let root = std::env::temp_dir().join(format!("baozi-render-links-{}", std::process::id()));
    let nested = root.join("nested");
    let contained = fixture("BoxInterleaved").canonicalize().unwrap();
    fs::create_dir(&root).unwrap();
    let result = std::panic::catch_unwind(|| {
        fs::create_dir(&nested).unwrap();
        symlink(&contained, root.join("linked.gltf")).unwrap();
        fs::copy(&contained, nested.join("BoxInterleaved.gltf")).unwrap();
        symlink(
            contained.with_file_name("BoxInterleaved.bin"),
            nested.join("BoxInterleaved.bin"),
        )
        .unwrap();
        assert_cli_rejection(&root, "linked.gltf", "OutsideRoot");
        assert_cli_rejection(&root, "nested/BoxInterleaved.gltf", "OutsideRoot");
    });
    fs::remove_dir_all(root).unwrap();
    if let Err(failure) = result {
        std::panic::resume_unwind(failure);
    }
}

fn assert_cli_rejection(root: &Path, asset: &str, diagnostic: &str) {
    let backend = if cfg!(windows) { "metal" } else { "dx12" };
    let output = Command::new(env!("CARGO_BIN_EXE_baozi-render-wgpu"))
        .args(["render", "--backend", backend, "--asset", asset, "--root"])
        .arg(root)
        .args(["--output", "unused"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{asset}");
    assert!(stderr.contains(diagnostic), "{asset}: {stderr}");
}

#[test]
fn khronos_base_poses_draw_visible_indexed_primitives() {
    let renderer = common::renderer();
    let settings = RenderSettings {
        width: 197,
        height: 151,
        ..Default::default()
    };
    for (name, counts, textured, min_visible_pixels) in CASES {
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
            assert!(draw.visible_pixels > min_visible_pixels, "{name}: {draw:?}");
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
fn khronos_glb_roundtrip_preserves_gpu_draws_and_readback() {
    let renderer = common::renderer();
    let settings = RenderSettings {
        width: 128,
        height: 96,
        ..Default::default()
    };
    let cases = CASES
        .into_iter()
        .map(|(name, _, _, _)| name)
        .chain(["SimpleInstancing"]);
    for name in cases {
        let mut source = import_khronos(name);
        let mut output = roundtrip(&source, ExportMode::Strict, name);
        prepare_for_render(&mut source).unwrap();
        prepare_for_render(&mut output).unwrap();
        let animated = source
            .animations
            .first()
            .map(|clip| (Some(0), clip.duration * 0.63));
        for (clip, time) in [(None, 0.0)].into_iter().chain(animated) {
            let a = renderer.render(&source, clip, time, settings).unwrap();
            let b = renderer.render(&output, clip, time, settings).unwrap();
            if name == "SimpleInstancing" {
                assert_eq!(
                    (a.draws.len(), b.draws.len()),
                    (125, 125),
                    "{name}: expected one indexed submission per placement in both frames"
                );
            }
            assert_eq!(a.draws.len(), b.draws.len(), "{name}: {clip:?}");
            for (a, b) in a.draws.iter().zip(&b.draws) {
                assert_eq!(
                    (a.instance, a.primitive, a.index_count),
                    (b.instance, b.primitive, b.index_count),
                    "{name}: {clip:?}"
                );
            }
            let foreground = a.draw_ids.iter().filter(|&&id| id != 0).count();
            assert!(foreground > 32, "{name}: {clip:?} did not draw geometry");
            let changed = a
                .draw_ids
                .iter()
                .zip(&b.draw_ids)
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                changed <= foreground / 500,
                "{name}: {clip:?} changed {changed} draw IDs among {foreground} covered pixels"
            );
            let (covered, difference) = common_covered_change(&a, &b);
            assert!(
                covered > 32 && difference <= 0.006,
                "{name}: {clip:?} has {covered} common pixels and color error {difference}"
            );
        }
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

#[test]
fn upstream_skin_clips_change_gpu_readback_with_camera_fixed() {
    let renderer = common::renderer();
    for (name, eye, extent, time, index_count) in [
        ("SimpleSkin", [0.0, 1.0, -5.0], 1.5, 1.0, 24),
        ("CesiumMan", [0.0, 0.8, -5.0], 1.2, 1.0, 14_016),
    ] {
        let mut scene = load_for_render(fixture(name)).unwrap();
        assert!(
            scene
                .mesh_instances
                .iter()
                .any(|instance| instance.skin.is_some()),
            "{name}"
        );
        let settings = fixed_camera(&mut scene, eye, extent);
        let rest = renderer.render(&scene, None, 0.0, settings).unwrap();
        let animated = renderer.render(&scene, Some(0), time, settings).unwrap();
        for frame in [&rest, &animated] {
            let [draw] = frame.draws.as_slice() else {
                panic!("{name} must submit one indexed skinned draw");
            };
            assert_eq!(draw.index_count, index_count, "{name}");
            assert!(draw.visible_pixels > 32, "{name}: {draw:?}");
        }
        let (covered, change) = common_covered_change(&rest, &animated);
        let silhouette = rest
            .draw_ids
            .iter()
            .zip(&animated.draw_ids)
            .filter(|(base, pose)| base != pose)
            .count();
        assert!(
            covered > 32 && (silhouette > 32 || change > 0.002),
            "{name}: animation did not change the draw silhouette or color ({covered}, {silhouette}, {change})"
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
