#[allow(dead_code)]
mod common;

use std::path::Path;

use baozi::{Exporter, ImportMode, Importer, Scene};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::{CameraInput, RenderSettings};

#[test]
fn fbx_and_strict_glb_roundtrip_match_gpu_readback() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../assets/fixtures/references/assimp/test/models/FBX/box.fbx");
    let mut fbx = importer.read_file(path).unwrap().scene;
    // Compare the indexed geometry. Legacy FBX material factors have no exact glTF equivalent.
    fbx.materials.clear();
    for primitive in fbx.meshes.iter_mut().flat_map(|mesh| &mut mesh.primitives) {
        primitive.material = None;
    }
    let settings = RenderSettings {
        width: 120,
        height: 96,
        ..Default::default()
    };
    verify_readback(fbx, &importer, None, &[0.0], settings);
}

#[test]
fn animated_fbx_pivot_matches_strict_glb_frames() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let source =
        include_bytes!("../../../../crates/baozi-format-fbx/tests/fixtures/animation_linear.fbx");
    let fbx = importer.read_bytes("animation.fbx", source).unwrap().scene;
    let settings = RenderSettings {
        width: 144,
        height: 128,
        camera: CameraInput::Eye([1.0, 0.7, 3.0]),
    };
    verify_readback(fbx, &importer, Some(0), &[0.0, 0.74, 1.46], settings);
}

fn verify_readback(
    mut fbx: Scene,
    importer: &Importer,
    clip: Option<usize>,
    times: &[f64],
    settings: RenderSettings,
) {
    prepare_for_render(&mut fbx).unwrap();
    let (glb, _) = Exporter::default()
        .export_to_bytes("box.glb", &fbx)
        .unwrap();
    let mut roundtrip = importer.read_bytes("box.glb", &glb).unwrap().scene;
    prepare_for_render(&mut roundtrip).unwrap();

    let renderer = common::renderer();
    let mut previous = None;
    for &time in times {
        let reference = renderer.render(&fbx, clip, time, settings).unwrap();
        let actual = renderer.render(&roundtrip, clip, time, settings).unwrap();
        if let Some(previous) = previous.take() {
            assert_ne!(
                reference.draw_ids, previous,
                "animation did not move at {time}s"
            );
        }
        let covered = reference.draw_ids.iter().filter(|&&id| id != 0).count();
        assert!(covered > 24, "only {covered} covered pixels at {time}s");
        let changed = reference
            .draw_ids
            .iter()
            .zip(&actual.draw_ids)
            .filter(|(left, right)| left != right)
            .count();
        assert!(
            changed <= covered / 500,
            "{changed} draw IDs changed at {time}s"
        );
        for ((&left_id, &right_id), (left, right)) in reference
            .draw_ids
            .iter()
            .zip(&actual.draw_ids)
            .zip(reference.linear_rgba.iter().zip(&actual.linear_rgba))
        {
            if left_id == right_id && left_id != 0 {
                common::near(*right, *left, 0.002);
            }
        }
        previous = Some(reference.draw_ids);
    }
}
