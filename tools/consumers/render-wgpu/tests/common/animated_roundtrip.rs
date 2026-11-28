use baozi::{Exporter, Importer, Scene};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::RenderSettings;

use crate::common;

pub fn verify_readback(
    mut scene: Scene,
    importer: &Importer,
    clip: Option<usize>,
    times: &[f64],
    settings: RenderSettings,
) {
    // Isolate indexed geometry and deformation from Legacy material conversion.
    scene.materials.clear();
    for primitive in scene
        .meshes
        .iter_mut()
        .flat_map(|mesh| &mut mesh.primitives)
    {
        primitive.material = None;
    }
    prepare_for_render(&mut scene).unwrap();
    let (glb, _) = Exporter::default()
        .export_to_bytes("roundtrip.glb", &scene)
        .unwrap();
    let mut roundtrip = importer.read_bytes("roundtrip.glb", &glb).unwrap().scene;
    prepare_for_render(&mut roundtrip).unwrap();

    let renderer = common::renderer();
    let mut previous = None;
    for &time in times {
        let reference = renderer.render(&scene, clip, time, settings).unwrap();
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
