use baozi::{ExportMode, Exporter, Importer, Scene};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::{RenderSettings, RenderedFrame};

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
    verify_with_materials(scene, importer, clip, times, settings, ExportMode::Lenient);
}

pub fn verify_with_materials(
    scene: Scene,
    importer: &Importer,
    clip: Option<usize>,
    times: &[f64],
    settings: RenderSettings,
    mode: ExportMode,
) -> Scene {
    verify_with_frame_check(scene, importer, clip, times, settings, mode, |_, _| {})
}

pub fn verify_with_frame_check(
    mut scene: Scene,
    importer: &Importer,
    clip: Option<usize>,
    times: &[f64],
    settings: RenderSettings,
    mode: ExportMode,
    verify_frame: impl Fn(&str, &RenderedFrame),
) -> Scene {
    let (glb, _) = Exporter::default()
        .with_mode(mode)
        .export_to_bytes("roundtrip.glb", &scene)
        .unwrap();
    let mut roundtrip = importer.read_bytes("roundtrip.glb", &glb).unwrap().scene;
    prepare_for_render(&mut scene).unwrap();
    prepare_for_render(&mut roundtrip).unwrap();

    let renderer = common::renderer();
    let mut previous = None;
    for (active_clip, time) in std::iter::once((None, 0.0)).chain(
        clip.into_iter()
            .flat_map(|index| times.iter().map(move |&time| (Some(index), time))),
    ) {
        let reference = renderer
            .render(&scene, active_clip, time, settings)
            .unwrap();
        let actual = renderer
            .render(&roundtrip, active_clip, time, settings)
            .unwrap();
        verify_frame("source", &reference);
        verify_frame("GLB", &actual);
        if let Some(previous) = previous.take()
            && active_clip.is_some()
        {
            assert_ne!(
                reference.draw_ids, previous,
                "animation did not move at {time}s"
            );
        }
        let covered = reference.draw_ids.iter().filter(|&&id| id != 0).count();
        assert!(
            covered > 24,
            "only {covered} covered pixels at {time}s for {:?}",
            scene
                .meshes
                .iter()
                .map(|mesh| &mesh.name)
                .collect::<Vec<_>>()
        );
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
        assert_eq!(
            reference.draws.len(),
            actual.draws.len(),
            "draw count at {time}s"
        );
        for (left, right) in reference.draws.iter().zip(&actual.draws) {
            assert_eq!(
                left.index_count, right.index_count,
                "index count at {time}s"
            );
        }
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
        if active_clip.is_some() {
            previous = Some(reference.draw_ids);
        }
    }
    roundtrip
}
