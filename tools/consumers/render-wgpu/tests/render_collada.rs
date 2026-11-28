#[path = "common/animated_roundtrip.rs"]
mod animated_roundtrip;
#[allow(dead_code)]
mod common;

use std::path::Path;

use baozi::{ImportMode, Importer};
use baozi_render_wgpu::{CameraInput, RenderSettings};

#[test]
fn animated_collada_skin_matches_strict_glb_frames() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../assets/fixtures/references/assimp/test/models/Collada/box_nested_animation.dae");
    let scene = importer.read_file(path).unwrap().scene;
    let duration = scene.animations[0].duration;
    let settings = RenderSettings {
        width: 144,
        height: 128,
        camera: CameraInput::Eye([2.0, 2.0, 5.0]),
    };
    animated_roundtrip::verify_readback(
        scene,
        &importer,
        Some(0),
        &[0.0, 0.37 * duration, 0.73 * duration],
        settings,
    );
}
