use std::collections::BTreeSet;

use baozi_core::{
    AttributeDomain, Axis, CancellationToken, ClearcoatFactors, LogicalMesh, Material,
    PbrMetallicRoughness, Scene, ShadingModel, TypedAttribute,
};
use baozi_eval::EvalError;
use baozi_eval::preview::{
    PreviewError, PreviewLayout, PreviewMode, PreviewView, ShadingStyle, VisualDiffConfig,
    VisualOrthoFrustum, capture_scene_comparison, compare_scene_visuals,
    preflight_visual_comparison, render_scene_preview,
};

use crate::{bare, cuboid, pixel, quad};

#[test]
fn orbit_angles_use_the_scene_axes_and_report_exact_millidegrees() {
    let mut scene = Scene::new();
    scene.space.up_axis = Some(Axis::PosZ);
    scene.space.front_axis = Some(Axis::PosX);
    scene.add_mesh(LogicalMesh::new(vec![cuboid(
        [-1.0, -2.0, -0.5],
        [1.0, 2.0, 0.5],
    )]));
    let render = |view| render_scene_preview(&scene, &bare(view), None).unwrap();
    for (azimuth, view) in [
        (0.0, PreviewView::Front),
        (90.0, PreviewView::Right),
        (-90.0, PreviewView::Left),
        (180.0, PreviewView::Back),
    ] {
        let orbit = PreviewView::orbit_deg(azimuth, 0.0).unwrap();
        assert_eq!(render(orbit).image, render(view).image);
    }
    let orbit = PreviewView::orbit_deg(35.1249, -20.25).unwrap();
    let output = render(orbit);
    assert_ne!(output.image, render(PreviewView::Iso).image);
    assert!(output.report.coverage.covered_pixel_count > 3000);
    assert_eq!(output.report.layout, PreviewLayout::Single(orbit));
    let panel = &output.report.panels[0];
    assert_eq!(
        panel.view,
        PreviewView::Orbit {
            azimuth_millideg: 35_125,
            elevation_millideg: -20_250
        }
    );
    assert_eq!(panel.label, "ORBIT(35.125,-20.25)");

    let hud = render_scene_preview(&scene, &bare(orbit).with_show_overlay(true), None).unwrap();
    // Check the ink cells for the opening parenthesis, decimal point, comma, and closing parenthesis.
    for index in [5, 8, 12, 19] {
        let left = 11 + 6 * index;
        assert!(
            (left..left + 5)
                .any(|x| { (10..17).any(|y| pixel(&hud.image, x, y) == [231, 238, 248, 255]) })
        );
    }
}

#[test]
fn orbit_poles_have_fixed_vertical_axes_at_every_azimuth() {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(vec![cuboid([-1.0; 3], [1.0; 3])]));
    scene.add_mesh(LogicalMesh::new(vec![cuboid(
        [-0.2, -1.2, 0.4],
        [0.2, 1.2, 0.8],
    )]));
    let render = |azimuth, elevation| {
        let view = PreviewView::orbit_deg(azimuth, elevation).unwrap();
        render_scene_preview(&scene, &bare(view).with_mode(PreviewMode::PartId), None).unwrap()
    };
    for elevation in [90.0, -90.0] {
        let at_pole = render(0.0, elevation);
        for azimuth in [-180.0, -73.0, 42.0, 180.0] {
            assert_eq!(at_pole.image, render(azimuth, elevation).image);
        }
        assert!(at_pole.report.coverage.covered_pixel_count > 10_000);
        assert_eq!(pixel(&at_pole.image, 80, 30), [0x8d, 0xc7, 0xe9, 255]);
        assert_eq!(pixel(&at_pole.image, 80, 98), [0xef, 0x90, 0x70, 255]);
    }
}

#[test]
fn orbit_validates_both_forms_and_is_rejected_by_visual_diff() {
    for angles in [
        (180.0001, 0.0),
        (0.0, -90.0001),
        (f64::NAN, 0.0),
        (0.0, f64::INFINITY),
    ] {
        assert!(matches!(
            PreviewView::orbit_deg(angles.0, angles.1),
            Err(PreviewError::InvalidConfig(_))
        ));
    }
    let scene = Scene::new();
    for (azimuth_millideg, elevation_millideg) in [(180_001, 0), (0, -90_001)] {
        let view = PreviewView::Orbit {
            azimuth_millideg,
            elevation_millideg,
        };
        assert!(matches!(
            render_scene_preview(&scene, &bare(view), None),
            Err(PreviewError::InvalidConfig(_))
        ));
    }
    let orbit = PreviewView::orbit_deg(35.0, 20.0).unwrap();
    let mut diff = VisualDiffConfig::default();
    diff.layout = PreviewLayout::Single(orbit);
    let cancel = CancellationToken::default();
    for error in [
        capture_scene_comparison(&scene, &diff, &cancel).unwrap_err(),
        compare_scene_visuals(&scene, &scene, &diff, &cancel).unwrap_err(),
        preflight_visual_comparison([&scene, &scene], &diff, &cancel).unwrap_err(),
        VisualOrthoFrustum::fit(None, orbit, 160, 128).unwrap_err(),
    ] {
        assert!(matches!(error, EvalError::InvalidData(message) if message.contains("orbit")));
    }
}

fn studio_card() -> Scene {
    let mut scene = Scene::new();
    let mut card = quad([-1.0; 2], [1.0; 2], 0.0);
    card.material = Some(scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness {
            base_color: [0.12, 0.12, 0.12, 1.0],
            roughness: 0.12,
            metallic: 1.0,
        },
    )));
    scene.add_mesh(LogicalMesh::new(vec![card]));
    scene
}

#[test]
fn shaded_styles_distinguish_cel_bands_from_a_smooth_matcap() {
    let mut scene = studio_card();
    let toward_key = [-0.85, 0.16, 0.52];
    let away_from_key = [0.85, -0.16, 0.52];
    scene.meshes[0].primitives[0].normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![toward_key, away_from_key, away_from_key, toward_key],
    ));
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Shaded);
    assert_eq!(config.shading_style, ShadingStyle::Pbr);
    let render =
        |style| render_scene_preview(&scene, &config.with_shading_style(style), None).unwrap();
    let pbr = render(ShadingStyle::Pbr);
    let toon = render(ShadingStyle::Toon);
    let matcap = render(ShadingStyle::Matcap);
    assert_eq!(toon.report, pbr.report);
    assert_eq!(matcap.report, pbr.report);
    // These columns are inside the card and their normals stay outside the rim band.
    let toon_bands: BTreeSet<_> = (26..134).map(|x| pixel(&toon.image, x, 64)).collect();
    assert_eq!(toon_bands.len(), 3, "{toon_bands:?}");
    let shadow = pixel(&toon.image, 132, 64);
    assert!(shadow[0] > shadow[1] && shadow[1] > shadow[2]);
    assert!(pixel(&toon.image, 26, 64)[0] > shadow[0]);
    let ceramic_tones: BTreeSet<_> = (26..134).map(|x| pixel(&matcap.image, x, 64)).collect();
    assert!(ceramic_tones.len() > 16, "{ceramic_tones:?}");
}

#[test]
fn matcap_lighting_follows_the_camera_frame() {
    let mut scene = studio_card();
    let config = bare(PreviewView::Front)
        .with_mode(PreviewMode::Shaded)
        .with_shading_style(ShadingStyle::Matcap);
    let card = &mut scene.meshes[0].primitives[0];
    card.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[-0.36, 0.48, 0.8]; 4],
    ));
    let front = render_scene_preview(&scene, &config, None).unwrap();

    // Turn the card and camera together from +Z to +X.
    let card = &mut scene.meshes[0].primitives[0];
    card.positions = vec![
        [0.0_f64, -1.0, 1.0],
        [0.0, -1.0, -1.0],
        [0.0, 1.0, -1.0],
        [0.0, 1.0, 1.0],
    ]
    .into();
    card.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.8, 0.48, 0.36]; 4],
    ));
    let right = render_scene_preview(
        &scene,
        &config.with_layout(PreviewLayout::Single(PreviewView::Right)),
        None,
    )
    .unwrap();
    assert_eq!(front.image, right.image);
}

fn card_pixel(scene: &Scene, azimuth: f64, elevation: f64, studio_ibl: bool) -> [u8; 4] {
    let config = bare(PreviewView::orbit_deg(azimuth, elevation).unwrap())
        .with_mode(PreviewMode::Shaded)
        .with_studio_ibl(studio_ibl);
    pixel(
        &render_scene_preview(scene, &config, None).unwrap().image,
        80,
        64,
    )
}

#[test]
fn studio_reflections_follow_world_softboxes_as_the_camera_orbits() {
    let mut scene = studio_card();
    for metallic in [1.0, 0.0] {
        scene.materials[0]
            .pbr_metallic_roughness
            .as_mut()
            .unwrap()
            .metallic = metallic;
        // A flat front-facing mirror reflects these cameras into the warm key, cool fill,
        // and the floor respectively. A camera-locked environment cannot make that sweep.
        let warm = card_pixel(&scene, 49.0, -34.0, true);
        let cool = card_pixel(&scene, -59.0, -16.0, true);
        let floor = card_pixel(&scene, 49.0, 34.0, true);
        assert!(
            warm[0] > warm[2] + 15 && warm[0] > floor[0] + 20,
            "{metallic}: {warm:?} {floor:?}"
        );
        assert!(
            cool[2] > cool[0] + 15 && cool[2] > floor[2] + 20,
            "{metallic}: {cool:?} {floor:?}"
        );
        assert_ne!(warm, card_pixel(&scene, 49.0, -34.0, false));
        assert_ne!(cool, card_pixel(&scene, -59.0, -16.0, false));
        // Roll the declared environment around the world Z axis. A centered square still
        // reflects the warm softbox at the same scene-relative azimuth/elevation.
        scene.space.up_axis = Some(Axis::NegY);
        assert_eq!(warm, card_pixel(&scene, 49.0, -34.0, true));
        scene.space.up_axis = None;
    }
}

#[test]
fn studio_roughness_clearcoat_and_unlit_have_independent_effects() {
    let mut scene = studio_card();
    let warm = |scene: &Scene| card_pixel(scene, 49.0, -34.0, true);
    let polished = warm(&scene);
    let mr = scene.materials[0].pbr_metallic_roughness.as_mut().unwrap();
    mr.roughness = 0.82;
    let rough = warm(&scene);
    assert!(polished[0] > rough[0] + 20);
    scene.materials[0].clearcoat = Some(ClearcoatFactors {
        factor: 1.0,
        roughness: 0.05,
    });
    assert!(warm(&scene)[0] > rough[0] + 15);
    scene.materials[0].shading_model = ShadingModel::Unlit;
    for (azimuth, elevation) in [(49.0, -34.0), (-59.0, -16.0)] {
        let config = bare(PreviewView::orbit_deg(azimuth, elevation).unwrap())
            .with_mode(PreviewMode::Shaded);
        let legacy = render_scene_preview(&scene, &config, None).unwrap().image;
        let studio = render_scene_preview(&scene, &config.with_studio_ibl(true), None)
            .unwrap()
            .image;
        assert_eq!(legacy, studio);
    }
}
