#[path = "common/animated_roundtrip.rs"]
mod animated_roundtrip;
#[allow(dead_code)]
mod common;

use baozi::{ImportMode, Importer};
use baozi_render_wgpu::{CameraInput, RenderSettings};

#[test]
fn usd_time_samples_and_skinning_match_strict_glb_frames() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    for (name, source, eye) in [
        (
            "moving_mesh.usda",
            &include_bytes!("../../../../crates/baozi-format-usd/tests/fixtures/moving_mesh.usda")
                [..],
            [0.0, 0.0, 4.0],
        ),
        (
            "animated_skin.usdz",
            &include_bytes!(
                "../../../../crates/baozi-format-usd/tests/fixtures/animated_skin.usdz"
            )[..],
            [-2.0, 0.0, 4.0],
        ),
    ] {
        let scene = importer.read_bytes(name, source).unwrap().scene;
        let settings = RenderSettings {
            width: 144,
            height: 128,
            camera: CameraInput::Eye(eye),
        };
        animated_roundtrip::verify_readback(
            scene,
            &importer,
            Some(0),
            &[0.0, 0.37, 0.73],
            settings,
        );
    }
}
