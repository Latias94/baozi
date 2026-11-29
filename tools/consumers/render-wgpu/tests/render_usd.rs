#[path = "common/animated_roundtrip.rs"]
mod animated_roundtrip;
#[allow(dead_code)]
mod common;

use baozi::scene::AuthoredTransform;
use baozi::{ExportMode, ImportMode, Importer, Quat, Vec3};
use baozi_render_wgpu::{CameraInput, RenderSettings, RenderedFrame};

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

#[test]
fn pixar_crate_skin_and_inherited_materials_match_glb_frames() {
    let strict = Importer::default().with_mode(ImportMode::Strict);
    let pixar = Importer::default()
        .read_bytes(
            "pixar-lbs-0.8.usdc",
            include_bytes!(
                "../../../../crates/baozi-format-usd/src/usdc/fixtures/pixar-lbs-0.8.usdc"
            ),
        )
        .unwrap();
    assert_eq!(pixar.diagnostics.len(), 4);
    assert!(
        pixar
            .diagnostics
            .iter()
            .all(|entry| entry.code == "usd.prim_type")
    );
    assert_eq!(pixar.scene.skins.len(), 1);
    assert_eq!(pixar.scene.mesh_instances.len(), 3);
    let duration = pixar.scene.animations[0].duration;
    let settings = RenderSettings {
        width: 160,
        height: 128,
        ..Default::default()
    };
    animated_roundtrip::verify_readback(
        pixar.scene,
        &strict,
        Some(0),
        &[0.0, 0.37 * duration, 0.73 * duration],
        settings,
    );

    let mut binary = strict
        .read_bytes(
            "inherited_material.usdc",
            include_bytes!(
                "../../../../crates/baozi-format-usd/tests/fixtures/inherited_material.usdc"
            ),
        )
        .unwrap();
    assert!(binary.diagnostics.is_empty());
    let assigned: std::collections::BTreeSet<_> = binary
        .scene
        .meshes
        .iter()
        .flat_map(|mesh| {
            mesh.primitives
                .iter()
                .filter_map(|primitive| primitive.material)
        })
        .collect();
    assert!(assigned.len() > 1);
    let placements: Vec<_> = binary
        .scene
        .mesh_instances_iter()
        .map(|(_, draw)| draw.node)
        .collect();
    for (slot, node) in placements.into_iter().enumerate() {
        // Spread the originally coincident triangles so each material reaches readback.
        binary.scene[node].transform = AuthoredTransform::Trs {
            translation: Vec3::new((slot % 2) as f32 * 1.4, (slot / 2) as f32 * 1.4, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
    }
    animated_roundtrip::verify_with_frame_check(
        binary.scene,
        &strict,
        None,
        &[],
        settings,
        ExportMode::Lenient,
        verify_per_draw_coverage,
    );
}

fn verify_per_draw_coverage(label: &str, frame: &RenderedFrame) {
    assert_eq!(frame.draws.len(), 4, "{label} draw count");
    for (index, draw) in frame.draws.iter().enumerate() {
        assert!(
            draw.visible_pixels > 0,
            "{label} draw {} covered no pixels",
            index + 1
        );
    }
}
