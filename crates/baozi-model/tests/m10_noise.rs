use baozi_core::ImageData;
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    NullResolver, TextParseBudget, check_recipe_bzi, format_recipe_bzi, parse_recipe_bzi,
};
use baozi_model::texture::TextureDef;
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelErrorKind, Recipe, RecipeBuilder,
    compile_recipe,
};
use serde_json::{Value, json};

#[test]
fn builder_normalizes_signed_zero_in_m10_color_palettes() {
    let palette = [-0.0; 4];
    let recipe = RecipeBuilder::new()
        .texture(
            "grain",
            TextureDef::PerlinFbm {
                width: 1,
                height: 1,
                color_a: palette,
                color_b: palette,
                scale: 1,
                octaves: 1,
                persistence_bp: 500,
                seed: 0,
            },
        )
        .texture(
            "cells",
            TextureDef::WorleyCells {
                width: 1,
                height: 1,
                color_a: palette,
                color_b: palette,
                cells: 1,
                jitter_bp: 500,
                seed: 0,
            },
        )
        .build()
        .unwrap();
    for texture in recipe.textures.values() {
        let (color_a, color_b) = match texture {
            baozi_model::recipe::TextureDef::Procedural(
                TextureDef::PerlinFbm {
                    color_a, color_b, ..
                }
                | TextureDef::WorleyCells {
                    color_a, color_b, ..
                },
            ) => (color_a, color_b),
            _ => unreachable!(),
        };
        assert!(color_a.iter().chain(color_b).all(|c| c.to_bits() == 0));
    }
}

#[test]
fn noise_textures_round_trip_through_bzi_and_generate_deterministic_pngs() {
    let source = r#"bzi 1
texture grain = perlin_fbm {
    width: 13, height: 17, color_a: [0, 0, 0, 0], color_b: [1, 1, 1, 1],
    scale: 256, octaves: 6, persistence_bp: 900, seed: $(18446744073709551615)
}
texture cells = worley_cells {
    width: 13, height: 17, color_a: [0, 0, 0, 0], color_b: [1, 1, 1, 1],
    cells: 256, jitter_bp: 1000, seed: $(18446744073709551615)
}
texture relief = normal_map {
    width: 13, height: 17,
    height_source: { kind: "perlin_fbm", scale: 1, octaves: 1, persistence_bp: 100, seed: 4 }
}
texture pits = normal_map {
    width: 13, height: 17,
    height_source: { kind: "worley", cells: 1, jitter_bp: 0, seed: 4 }
}
texture grip = normal_map {
    width: 13, height: 17,
    height_source: { kind: "diamond_knurl", cells_u: 1, cells_v: 256, depth_bp: 1000 }
}
material grain_finish {base_color_texture: {texture: grain}, normal_texture: {texture: relief}}
material cell_finish {base_color_texture: {texture: cells}, normal_texture: {texture: pits}}
material grip_finish {normal_texture: {texture: grip}}
panel = box(1, 1, 1)
root {source: panel, material: grain_finish}
root {source: panel, material: cell_finish}
root {source: panel, material: grip_finish}
"#;
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let parse = |input: &str| parse_recipe_bzi(input, &budget, &limits, &templates).unwrap();
    let parsed = parse(source);
    let formatted = format_recipe_bzi(parsed.recipe(), &budget, &limits).unwrap();
    assert_eq!(
        parse(&formatted).recipe().textures,
        parsed.recipe().textures
    );
    assert!(matches!(
        parsed.recipe().textures["grain"],
        baozi_model::recipe::TextureDef::Procedural(TextureDef::PerlinFbm { seed: u64::MAX, .. })
    ));
    let digest = parsed.recipe().digest().unwrap();
    let checked = check_recipe_bzi(
        &formatted,
        &Default::default(),
        &budget,
        &limits,
        &templates,
        CsgControl::default(),
        &NullResolver,
    );
    assert_eq!(
        checked.lowered_digest.as_deref(),
        Some(digest.as_str()),
        "{:?}",
        checked.diagnostics
    );

    let compile = |recipe: &Recipe| {
        compile_recipe(
            recipe,
            &budget,
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap()
    };
    let model = compile(parsed.recipe());
    let replay = compile(parse(&formatted).recipe());
    assert_eq!(model.stats.usage.textures, 5);
    for (name, color_type) in [
        ("grain", 6),
        ("cells", 6),
        ("relief", 2),
        ("pits", 2),
        ("grip", 2),
    ] {
        let png = encoded_png(&model, name);
        assert_eq!(png[25], color_type);
        assert_eq!(png, encoded_png(&replay, name));
    }
    let other_source = source.replace("18446744073709551615", "18446744073709551614");
    let other_seed = compile(parse(&other_source).recipe());
    for name in ["grain", "cells"] {
        assert_ne!(encoded_png(&model, name), encoded_png(&other_seed, name));
    }
}

fn encoded_png<'a>(model: &'a CompiledModel, name: &str) -> &'a [u8] {
    let image = model
        .scene
        .images
        .iter()
        .find(|image| image.name.as_deref() == Some(name))
        .unwrap();
    let ImageData::Encoded { bytes, .. } = &image.data else {
        panic!("expected an embedded PNG");
    };
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    bytes
}

#[test]
fn noise_parameter_ranges_apply_to_color_and_height_sources() {
    let cases = [
        (
            json!({"kind":"perlin_fbm", "scale":1, "octaves":1, "persistence_bp":100, "seed":0}),
            Some("perlin_fbm"),
            &[
                ("scale", 0),
                ("scale", 257),
                ("octaves", 0),
                ("octaves", 7),
                ("persistence_bp", 99),
                ("persistence_bp", 901),
            ][..],
        ),
        (
            json!({"kind":"worley", "cells":1, "jitter_bp":0, "seed":0}),
            Some("worley_cells"),
            &[("cells", 0), ("cells", 257), ("jitter_bp", 1001)][..],
        ),
        (
            json!({"kind":"diamond_knurl", "cells_u":1, "cells_v":256, "depth_bp":0}),
            None,
            &[
                ("cells_u", 0),
                ("cells_u", 257),
                ("cells_v", 0),
                ("cells_v", 257),
                ("depth_bp", 1001),
            ][..],
        ),
    ];
    for (mut source, color_kind, invalid_values) in cases {
        let default = source.clone();
        for &(field, invalid) in invalid_values {
            source[field] = json!(invalid);
            let height =
                json!({"kind":"normal_map", "width":1, "height":1, "height_source":source});
            assert_invalid(height);
            if let Some(kind) = color_kind {
                let mut color = source.clone();
                color["kind"] = json!(kind);
                color["width"] = json!(1);
                color["height"] = json!(1);
                color["color_a"] = json!([0, 0, 0, 0]);
                color["color_b"] = json!([1, 1, 1, 1]);
                assert_invalid(color);
            }
            source[field] = default[field].clone();
        }
    }
}

fn assert_invalid(value: Value) {
    let definition = serde_json::from_value::<TextureDef>(value).unwrap();
    let error = RecipeBuilder::new()
        .texture("invalid", definition)
        .build()
        .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert_eq!(error.node.as_deref(), Some("invalid"));
}
