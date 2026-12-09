use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, Material, PbrMetallicRoughness, Scene, ShadingModel,
};
use baozi_eval::preview::{PreviewInspection, PreviewMode, PreviewView, render_scene_preview};

use crate::{bare, inspect, named, part, pixel, quad};

fn unlit(base_color: [f32; 4]) -> Material {
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color,
        ..Default::default()
    });
    material.shading_model = ShadingModel::Unlit;
    material
}

fn layers(focus: Material, context: Material) -> Scene {
    let mut scene = Scene::new();
    for (name, z, material) in [("target", 0.0, focus), ("context", 0.024, context)] {
        let mut surface = quad([-0.03; 2], [0.03; 2], z);
        surface.material = Some(scene.add_material(material));
        part(&mut scene, named(name), None, surface);
    }
    scene
}

#[test]
fn shaded_ghosts_keep_their_blend_modes_at_full_and_partial_opacity() {
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Shaded);
    let focus = PreviewInspection::default().with_focus_part("target");
    for mode in [
        BlendMode::PremultipliedAlpha,
        BlendMode::Additive,
        BlendMode::Multiply,
    ] {
        let mut context = unlit([0.25, 0.375, 0.125, 0.5]);
        context.alpha_mode = AlphaMode::Blend(mode);
        let mut scene = layers(unlit([0.375, 0.25, 0.5, 1.0]), context);
        let ordinary = render_scene_preview(&scene, &config, None).unwrap();
        let full_ghost = inspect(&scene, config, &focus.clone().with_ghost_alpha(1.0));
        assert!(
            full_ghost.image == ordinary.image,
            "{mode:?} at full opacity"
        );

        let half_ghost = inspect(&scene, config, &focus.clone().with_ghost_alpha(0.5));
        let color = &mut scene.materials[1]
            .pbr_metallic_roughness
            .as_mut()
            .unwrap()
            .base_color;
        color[3] *= 0.5;
        if mode == BlendMode::PremultipliedAlpha {
            for channel in &mut color[..3] {
                *channel *= 0.5;
            }
        }
        let attenuated = render_scene_preview(&scene, &config, None).unwrap();
        assert!(
            half_ghost.image == attenuated.image,
            "{mode:?} at half opacity"
        );
    }
}

#[test]
fn shaded_focus_composites_context_and_ssao_over_hdr_color_in_linear_light() {
    let mut emissive = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.0, 0.0, 0.0, 1.0],
        ..Default::default()
    });
    emissive.emissive = [1.0, 0.5, 0.25];
    emissive.emissive_strength = 2.0;
    let mut scene = layers(emissive, unlit([0.0, 0.0, 0.0, 1.0]));
    // The focused shelf, within the AO radius, darkens the HDR surface under the ghost.
    let mut shelf = quad([-0.03; 2], [0.0, 0.03], 0.002);
    shelf.material = scene.meshes[0].primitives[0].material;
    scene.meshes[0].primitives.push(shelf);
    let config = bare(PreviewView::Front)
        .with_mode(PreviewMode::Shaded)
        .with_studio_ibl(true);
    let options = PreviewInspection::default()
        .with_focus_part("target")
        .with_ghost_alpha(0.5);
    let clear = inspect(&scene, config, &options);
    assert_eq!(pixel(&clear.image, 82, 64), [255, 188, 137, 255]);

    let occluded = inspect(&scene, config.with_ssao(true), &options);
    let [red, green, blue, alpha] = pixel(&occluded.image, 82, 64);
    assert!(red < 255, "the focused shelf must cast ambient occlusion");
    let [red, green, blue] = ColorInterpretation::srgb_to_linear_rgb(
        [red, green, blue].map(|channel| f32::from(channel) / 255.0),
    );
    // After SSAO all three channels retain their linear ratios within 8-bit quantization.
    assert!((red - 2.0 * green).abs() < 0.015, "{red} {green}");
    assert!((green - 2.0 * blue).abs() < 0.015, "{green} {blue}");
    assert_eq!(alpha, 255);
}
