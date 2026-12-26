//! Sketch and local image authoring through the recipe compiler.

use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, GeometryRoleFlags, ImageData, Scene, TextureRole,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{
    ExternalAssetResolver, MemoryAssetResolver, NoopAssetResolver, image_content_digest,
};
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, check_recipe_bzi, format_recipe_bzi, format_source_bzi,
    parse_recipe_bzi,
};
use baozi_model::{CompiledModel, ModelBudget, ModelErrorKind, Recipe, compile_recipe};

#[path = "../m10_decal/scene_sample.rs"]
mod scene_sample;
use scene_sample::SurfacePoint;
use scene_sample::png::{DecodedPng, decode_png};

const EYE: &str = r#"bzi 1
option up_axis = +Y
material backing { base_color: [0.018, 0.009, 0.028, 1] }
let almond = circle(17mm, 64) | translate_2d(0mm, -8mm) | intersect_2d(circle(17mm, 64) | translate_2d(0mm, 8mm))
body = box(44mm, 2mm, 44mm) | paint_material(top, backing)
sclera = body | project_decal(top, projector, sketch { profile: almond, fill: [0.96, 0.95, 1, 1], gradient: linear { start: [0, 0.76], end: [0, 0.46], color_a: [0.31, 0.37, 0.65, 0.8], color_b: [1, 1, 1, 0] }, stroke: [0.14, 0.055, 0.16, 1], stroke_width: 0.018 }, RESOLUTION, 2, mode = MODE)
iris = sclera | project_decal(top, projector, sketch { profile: circle(7mm, 48), gradient: linear { start: [0, 0.685], end: [0, 0.315], color_a: [0.014, 0.04, 0.15, 1], color_b: [0.03, 0.85, 0.65, 1] } }, RESOLUTION, 2, mode = MODE)
pupil = iris | project_decal(top, projector, sketch { profile: circle(3.4mm, 36) | translate_2d(0mm, 0.8mm), gradient: radial { center: [0.5, 0.52], radius: 0.1, color_a: [0.004, 0.002, 0.012, 1], color_b: [0.009, 0.009, 0.055, 1] } }, RESOLUTION, 2, mode = MODE)
lash = pupil | project_decal(top, projector, sketch { profile: profile { outer: [ [-16mm, 1mm], [-12mm, 5mm], [-8mm, 7.9mm], [-4mm, 9.1mm], [0mm, 9.8mm], [4mm, 9.6mm], [8mm, 8.5mm], [12mm, 6.6mm], [16mm, 4.8mm], [13mm, 4.7mm], [8mm, 7.6mm], [4mm, 8.7mm], [0mm, 8.9mm], [-4mm, 8.5mm], [-8mm, 7.4mm], [-12mm, 4.7mm] ], holes: [] }, stroke: [0.036, 0.012, 0.049, 1], stroke_width: 0.036 }, RESOLUTION, 2, mode = MODE)
glint = lash | project_decal(top, projector, sketch { profile: circle(1.65mm, 28) | translate_2d(-2.1mm, 3.05mm), fill: [1, 1, 1, 1] }, RESOLUTION, 2, mode = MODE)
eye = glint | project_decal(top, projector, sketch { profile: circle(0.8mm, 20) | translate_2d(2.9mm, -2.8mm), fill: [0.71, 0.97, 1, 0.84] }, RESOLUTION, 2, mode = MODE)
root { source: eye, name: finished }
"#;
const PROJECTOR: &str = "planar { origin: [0mm, 1mm, 0mm], u_axis: [1, 0, 0], v_axis: [0, 0, -1], width: 38mm, height: 38mm, max_depth: 1mm, front_facing_only: true }";

fn parse(source: &str) -> ParsedBziRecipe {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap()
}

fn build(recipe: &Recipe, resolver: &mut dyn ExternalAssetResolver) -> CompiledModel {
    compile_recipe(
        recipe,
        &Default::default(),
        &Default::default(),
        resolver,
        CsgControl::default(),
    )
    .unwrap()
}

fn assert_formats(source: &str, recipe: &Recipe) {
    let budget = ModelBudget::default();
    let text = Default::default();
    let report = check_recipe_bzi(
        source,
        &Default::default(),
        &budget,
        &text,
        &Default::default(),
        CsgControl::default(),
        &NullResolver,
    );
    assert!(report.passed(), "{report:?}");
    let authored = format_source_bzi(source, &budget, &text).unwrap();
    let expanded = format_recipe_bzi(recipe, &budget, &text).unwrap();
    for formatted in [&authored, &expanded] {
        assert_eq!(
            parse(formatted).recipe().digest().unwrap(),
            recipe.digest().unwrap()
        );
    }
    assert_eq!(
        format_source_bzi(&authored, &budget, &text).unwrap(),
        authored
    );
}

fn triangles(scene: &Scene) -> usize {
    scene
        .mesh_instances
        .iter()
        .map(|instance| {
            scene[instance.mesh]
                .primitives
                .iter()
                .map(|primitive| primitive.face_count())
                .sum::<usize>()
        })
        .sum()
}

fn card_images(scene: &Scene) -> Vec<DecodedPng> {
    scene
        .mesh_instances
        .iter()
        .filter(|instance| instance.collision_role == GeometryRoleFlags::DECAL_OVERLAY)
        .map(|instance| {
            let [primitive] = scene[instance.mesh].primitives.as_slice() else {
                panic!("one draw per card")
            };
            let material = &scene[primitive.material.unwrap()];
            assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
            decode(
                &scene[scene[material.binding(TextureRole::BaseColor).unwrap().texture].image].data,
            )
        })
        .collect()
}

fn decode(data: &ImageData) -> DecodedPng {
    let ImageData::Encoded { bytes, .. } = data else {
        panic!("expected a baked PNG")
    };
    decode_png(bytes).unwrap()
}

fn stack(layers: impl IntoIterator<Item = [u8; 4]>) -> [u8; 4] {
    let mut final_pixel = [0.0; 4];
    for pixel in layers {
        let alpha = f32::from(pixel[3]) / 255.0;
        for channel in 0..3 {
            let linear =
                ColorInterpretation::srgb_to_linear_channel(f32::from(pixel[channel]) / 255.0);
            final_pixel[channel] = linear * alpha + final_pixel[channel] * (1.0 - alpha);
        }
        final_pixel[3] = alpha + final_pixel[3] * (1.0 - alpha);
    }
    let alpha = final_pixel[3];
    let byte = |channel: f32| (channel * 255.0).round() as u8;
    if alpha == 0.0 {
        return [0; 4];
    }
    std::array::from_fn(|i| {
        if i == 3 {
            byte(alpha)
        } else {
            byte(ColorInterpretation::linear_to_srgb_channel(
                final_pixel[i] / alpha,
            ))
        }
    })
}

#[test]
fn layered_eye_round_trips_and_preserves_metric_footprint_in_both_modes() {
    let eye = |mode: &str, resolution: &str| {
        EYE.replace("projector", PROJECTOR)
            .replace("MODE", mode)
            .replace("RESOLUTION", resolution)
    };
    let stock = parse("bzi 1\nbody = box(44mm, 2mm, 44mm)\nroot {source: body}");
    let stock = triangles(&build(stock.recipe(), &mut NoopAssetResolver).scene);
    let source = eye("atlas", "256");
    let parsed = parse(&source);
    assert_formats(&source, parsed.recipe());
    let atlas = build(parsed.recipe(), &mut NoopAssetResolver);
    assert_eq!(triangles(&atlas.scene), stock);
    assert!(
        atlas
            .scene
            .mesh_instances
            .iter()
            .all(|instance| instance.collision_role != GeometryRoleFlags::DECAL_OVERLAY)
    );
    assert!(
        SurfacePoint::locate(&atlas.scene, "finished", [0.0, 0.001, 0.0])
            .image(TextureRole::BaseColor)
            .is_some()
    );

    let source = eye("mesh_card", "256");
    let parsed = parse(&source);
    assert_formats(&source, parsed.recipe());
    let cards = build(parsed.recipe(), &mut NoopAssetResolver);
    let card_meshes = cards
        .scene
        .mesh_instances
        .iter()
        .filter(|instance| instance.collision_role == GeometryRoleFlags::DECAL_OVERLAY);
    let ranges: Vec<_> = card_meshes
        .map(|instance| {
            let [primitive] = cards.scene[instance.mesh].primitives.as_slice() else {
                panic!("single card draw")
            };
            let mut min = [f64::INFINITY; 3];
            let mut max = [f64::NEG_INFINITY; 3];
            for i in 0..primitive.positions.len() {
                let point = primitive.positions.get_f64(i);
                for axis in 0..3 {
                    min[axis] = min[axis].min(point[axis]);
                    max[axis] = max[axis].max(point[axis]);
                }
            }
            for axis in [0, 2] {
                assert!(
                    (max[axis] - min[axis] - 0.038).abs() < 1e-7,
                    "{min:?} {max:?}"
                );
            }
            min[1]
        })
        .collect();
    assert_eq!(ranges.len(), 6);
    assert!(ranges.windows(2).all(|pair| pair[1] > pair[0]));

    let images = card_images(&cards.scene);
    assert_eq!(images.len(), 6);
    assert!(
        images
            .iter()
            .all(|image| [image.width, image.height] == [256, 256])
    );
    let texel = |x: f64, y: f64| {
        [(0.5 + x / 38.0) * 256.0, (0.5 - y / 38.0) * 256.0].map(|value| value as usize)
    };
    let card_pixel = |image: &DecodedPng, x: f64, y: f64| {
        let [x, y] = texel(x, y);
        image.pixel(x, y)
    };
    assert_eq!(card_pixel(&images[1], 6.6, 0.0)[3], 255);
    assert_eq!(card_pixel(&images[1], 7.5, 0.0)[3], 0);
    assert!(
        images[1]
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|rgba| (1..255).contains(&rgba[3]))
    );
    let colors = [
        (9.5, 0.0),
        (4.0, 5.0),
        (0.0, -5.0),
        (0.0, 0.0),
        (0.0, 9.35),
        (-2.1, 3.05),
    ];
    for (x, y) in colors {
        let expected = stack(images.iter().map(|image| card_pixel(image, x, y)));
        let actual =
            SurfacePoint::locate(&atlas.scene, "finished", [x / 1000.0, 0.001, -y / 1000.0])
                .texture(TextureRole::BaseColor)
                .unwrap()
                .0;
        assert_eq!(expected[3], 255, "{x}, {y}");
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(&channel, target)| channel.abs_diff(target) <= 22),
            "{x}, {y}: {actual:?} != {expected:?}"
        );
    }
    let assembled = |x, y| stack(images.iter().map(|image| card_pixel(image, x, y)));
    assert!(assembled(0.0, -5.0)[1] > assembled(4.0, 5.0)[1] + 45);
    assert!(assembled(0.0, 0.0)[1] < 40);
    assert!(assembled(0.0, 9.35)[0] < 100);
    assert_eq!(assembled(-2.1, 3.05), [255; 4]);
    assert_eq!(assembled(18.0, 0.0), [0; 4]);

    if let Some(path) = std::env::var_os("BAOZI_SKETCH_EYE_PREVIEW") {
        let recipe = parse(&eye("mesh_card", "512"));
        let model = build(recipe.recipe(), &mut NoopAssetResolver);
        save_preview(path, &card_images(&model.scene));
    }
}

fn save_preview(path: std::ffi::OsString, images: &[DecodedPng]) {
    let mut pixels = Vec::new();
    for y in 0..512 {
        for x in 0..512 {
            pixels.extend(stack(images.iter().map(|image| image.pixel(x, y))));
        }
    }
    let mut resolver = MemoryAssetResolver::new();
    resolver
        .insert_image_rgba8("preview.png", 512, 512, pixels)
        .unwrap();
    let recipe = parse("bzi 1\ntexture preview = image { path: \"preview.png\" }\n");
    let preview = build(recipe.recipe(), &mut resolver);
    let ImageData::Encoded { bytes, .. } = &preview.scene.images[0].data else {
        panic!("expected a PNG")
    };
    std::fs::write(path, bytes).unwrap();
}

const ASSETS: &str = r#"bzi 1
option up_axis = +Y
texture raster = image { path: "./eye.png" }
texture vector = svg { path: "./eye.svg", width: 40, height: 32, background: [0, 0, 0.25, 0.5] }
material raster_material { base_color_texture: { texture: raster } }
material vector_material { base_color_texture: { texture: vector } }
body = box(30mm, 2mm, 30mm)
image_card = body | project_decal(top, planar { origin: [0mm, 1mm, 0mm], u_axis: [1, 0, 0], v_axis: [0, 0, -1], width: 20mm, height: 20mm, max_depth: 1mm, front_facing_only: true }, image { path: "./eye.png", tint: [1, 1, 1, 0.5] }, 64, 2, mode = mesh_card)
svg_card = image_card | project_decal(top, planar { origin: [0mm, 1mm, 0mm], u_axis: [1, 0, 0], v_axis: [0, 0, -1], width: 20mm, height: 20mm, max_depth: 1mm, front_facing_only: true }, svg { path: "./eye.svg" }, 64, 2, mode = mesh_card)
root { source: svg_card, name: finished, material: raster_material }
root { source: body, translate: [40mm, 0mm, 0mm], material: vector_material }
"#;

const SVG: &str = r##"<svg width="8" height="8" viewBox="0 0 8 8" xmlns="http://www.w3.org/2000/svg">
<defs><linearGradient id="iris"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="rgb(0 0 255)"/></linearGradient></defs>
<g transform="translate(1,1)">
<path d="M0 0 H6 V6 H0 Z" fill="url(#iris)"/>
<circle cx="3" cy="3" r="1" fill="#0f0"/>
</g></svg>"##;

#[test]
fn local_png_and_svg_textures_and_decals_track_source_bytes_and_render_deterministically() {
    let parsed = parse(ASSETS);
    let recipe = parsed.recipe();
    assert_formats(ASSETS, recipe);
    assert_eq!(
        recipe
            .external_assets()
            .collect::<std::collections::BTreeSet<_>>(),
        ["./eye.png", "./eye.svg"].into()
    );
    let canonical_tags = ASSETS
        .replacen("image { path:", "external_image { logical_ref:", 1)
        .replacen("svg { path:", "external_svg { logical_ref:", 1);
    assert_eq!(
        recipe.digest().unwrap(),
        parse(&canonical_tags).recipe().digest().unwrap()
    );
    let raw = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [255, 0, 0, 255],
        [0, 255, 0, 255],
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert_image_rgba8("./eye.png", 2, 2, raw).unwrap();
    resolver.insert_svg("./eye.svg", SVG);
    let model = build(recipe, &mut resolver);
    assert_eq!(model.external_assets.len(), 2);
    assert_eq!(
        model.external_assets["./eye.svg"],
        image_content_digest(SVG.as_bytes(), CsgControl::default()).unwrap()
    );
    let native = |name: &str| {
        decode(
            &model
                .scene
                .images
                .iter()
                .find(|image| image.name.as_deref() == Some(name))
                .unwrap()
                .data,
        )
    };
    let raster = native("raster");
    assert_eq!([raster.width, raster.height], [2, 2]);
    assert_eq!(raster.pixel(0, 0), [255, 0, 0, 255]);
    assert_eq!(raster.pixel(1, 0), [0, 255, 0, 255]);
    let vector = native("vector");
    assert_eq!([vector.width, vector.height], [40, 32]);
    assert_eq!(vector.pixel(0, 0), [0, 0, 137, 128]);
    assert_eq!(vector.pixel(20, 16), [0, 255, 0, 255]);
    let cards = card_images(&model.scene);
    assert_eq!(cards.len(), 2);
    let center = cards[0].pixel(32, 32);
    assert_eq!([center[2], center[3]], [0, 128]);
    assert!(
        center[..2]
            .iter()
            .all(|channel| (183..=192).contains(channel)),
        "{center:?}"
    );
    assert_eq!(cards[1].pixel(32, 32), [0, 255, 0, 255]);
    assert_eq!(cards[1].pixel(0, 0), [0; 4]);
    let edge = |x| {
        let rgba = cards[1].pixel(x, 32);
        rgba[0] > rgba[2]
    };
    assert!(edge(12) && !edge(52));
    let again = build(recipe, &mut resolver);
    assert_eq!(again.scene.images, model.scene.images);
    assert_eq!(again.build_key, model.build_key);
    resolver.insert_svg("./eye.svg", format!("{SVG}\n"));
    let changed = build(recipe, &mut resolver);
    assert_eq!(changed.scene.images, model.scene.images);
    assert_ne!(changed.build_key, model.build_key);
    resolver
        .insert_image_rgba8("./eye.png", 2, 2, vec![255; 16])
        .unwrap();
    let changed_pixels = build(recipe, &mut resolver);
    assert_ne!(
        changed_pixels.external_assets["./eye.png"],
        model.external_assets["./eye.png"]
    );
    assert_ne!(changed_pixels.build_key, changed.build_key);
}

#[test]
fn external_svg_rejects_entities_and_remote_paint_resources() {
    let recipe = parse(ASSETS);
    let mut resolver = MemoryAssetResolver::new();
    resolver
        .insert_image_rgba8("./eye.png", 1, 1, vec![255; 4])
        .unwrap();
    for (input, diagnostic) in [
        (
            r#"<!DOCTYPE svg [<!ENTITY sample "payload">]><svg/>"#,
            "entity",
        ),
        (
            r#"<svg width="8" height="8"><rect width="8" height="8" fill="url(http://example.invalid/g)"/></svg>"#,
            "URL",
        ),
        (
            r#"<svg width="8" height="8"><image xlink:href="file:///sample.png"/></svg>"#,
            "image",
        ),
    ] {
        resolver.insert_svg("./eye.svg", input);
        let error = compile_recipe(
            recipe.recipe(),
            &Default::default(),
            &Default::default(),
            &mut resolver,
            CsgControl::default(),
        )
        .expect_err("SVG must be rejected");
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe, "{error}");
        assert!(error.message.contains(diagnostic), "{error}");
    }
}

#[test]
fn cylindrical_sketch_uses_arc_length_and_strokes_hole_boundaries() {
    let source = r#"bzi 1
option up_axis = +Y
material base { base_color: [0, 0, 1, 1] }
body = cylinder(20mm, 30mm, 9) | paint_material(sides, base)
ring = body | project_decal(sides, cylindrical {axis_origin: [0mm, 0mm, 0mm], axis_dir: [0, 1, 0], zero_angle_dir: [-1, 0, 0], angular_span_deg: 60deg, height_m: 24mm, min_radius_m: 18mm, max_radius_m: 22mm, front_facing_only: true}, sketch { profile: rect(8mm, 8mm) | difference_2d(circle(2mm, 36)), fill: [1, 0, 0, 1], stroke: [0, 1, 0, 1] }, 256, 2, mode = MODE)
root { source: ring, name: finished }
"#;
    let atlas = parse(&source.replace("MODE", "atlas"));
    let atlas = build(atlas.recipe(), &mut NoopAssetResolver);
    let radius = 0.02_f64;
    let apothem = radius * (std::f64::consts::PI / 9.0).cos();
    let atlas_pixel = |x: f64| {
        let angle = x / 1000.0 / radius;
        SurfacePoint::locate(
            &atlas.scene,
            "finished",
            [-apothem, 0.0, apothem * angle.tan()],
        )
        .texture(TextureRole::BaseColor)
        .unwrap()
        .0
    };
    assert_eq!(atlas_pixel(0.0), [0, 0, 255, 255]);
    assert_eq!(atlas_pixel(3.1), [255, 0, 0, 255]);
    assert_eq!(atlas_pixel(5.1), [0, 0, 255, 255]);

    let card = parse(&source.replace("MODE", "mesh_card"));
    let card = build(card.recipe(), &mut NoopAssetResolver);
    let images = card_images(&card.scene);
    assert_eq!(images.len(), 1);
    let arc = 60_f64.to_radians() * radius;
    let columns = (256.0 * arc / 0.024).round();
    let card_pixel = |x: f64| images[0].pixel((columns * (0.5 + x / 1000.0 / arc)) as usize, 128);
    assert_eq!(card_pixel(0.0), [0; 4]);
    assert_eq!(card_pixel(3.1), [255, 0, 0, 255]);
    assert_eq!(card_pixel(5.1), [0; 4]);
    let stroke = card_pixel(2.0);
    assert!(stroke[1] > 220 && stroke[3] > 200, "{stroke:?}");
}

#[test]
fn a_sketch_requires_at_least_one_paint() {
    let source = r#"bzi 1
option up_axis = +Y
body = box(40mm, 2mm, 30mm)
eye = body | project_decal(top, planar { origin: [0mm, 1mm, 0mm], u_axis: [1, 0, 0], v_axis: [0, 0, -1], width: 30mm, height: 20mm, max_depth: 1mm, front_facing_only: true }, sketch { profile: circle(7mm, 32) }, 128, 2)
root { source: eye }
"#;
    let error = parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
    )
    .expect_err("invalid sketch");
    assert!(
        error
            .to_string()
            .contains("requires at least one of fill, gradient, or stroke"),
        "{error}"
    );
}
