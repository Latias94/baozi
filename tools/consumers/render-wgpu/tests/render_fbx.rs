#[path = "common/animated_roundtrip.rs"]
mod animated_roundtrip;
#[allow(dead_code)]
mod common;

use std::path::Path;

use animated_roundtrip::verify_readback;
use baozi::{ImportMode, Importer};
use baozi_render_wgpu::{CameraInput, RenderSettings};

#[test]
fn fbx_and_strict_glb_roundtrip_match_gpu_readback() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../assets/fixtures/references/assimp/test/models/FBX/box.fbx");
    let fbx = importer.read_file(path).unwrap().scene;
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
