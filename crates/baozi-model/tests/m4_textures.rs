use baozi_core::{
    AlphaMode, AttributeDomain, BlendMode, ColorInterpretation, ImageData, ShadingModel,
    TextureBinding, TextureChannelSwizzle, TextureRole,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::material::MaterialDef;
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

fn compile(input: Value, budget: &ModelBudget) -> Result<CompiledModel, baozi_model::ModelError> {
    let recipe = Recipe::from_json_bounded(
        &serde_json::to_vec(&input).unwrap(),
        &ModelBudget::default(),
    )?;
    compile_recipe(
        &recipe,
        budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn encoded<'a>(model: &'a CompiledModel, name: &str) -> &'a [u8] {
    let image = model
        .scene
        .images
        .iter()
        .find(|image| image.name.as_deref() == Some(name))
        .unwrap();
    let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = &image.data
    else {
        panic!("expected embedded PNG");
    };
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert!(uri.is_none());
    bytes
}

#[test]
fn png_pixel_bytes_and_stored_block_boundaries() {
    for (width, height) in [(1, 1), (64, 255), (64, 256)] {
        let model = compile(
            json!({
                "schema_version": 1,
                "textures": {
                    "rgba": {"kind": "checker", "width": width, "height": height, "tiles": [1, 1],
                             "color_a": [0.25, 0.5, 1.0, 0.5], "color_b": [0, 0, 0, 0]},
                    "rgb": {"kind": "normal_map", "width": width, "height": height,
                            "height_source": {"kind": "sine", "cycles": [1, 1]},
                            "strength": 0.0}
                }
            }),
            &ModelBudget::default(),
        )
        .unwrap();
        let texels = width * height;
        for (name, expected) in [
            ("rgb", [128, 128, 255].as_slice()),
            ("rgba", [137, 188, 255, 128].as_slice()),
        ] {
            let decoded = decode_png(encoded(&model, name)).unwrap();
            assert_eq!((decoded.width, decoded.height), (width, height));
            assert_eq!(decoded.channels, expected.len());
            assert_eq!(decoded.pixels, expected.repeat(texels));
            let blocks = match (name, width, height) {
                ("rgba", 64, 255) => vec![65_535],
                ("rgba", 64, 256) => vec![65_535, 257],
                _ => vec![(width * expected.len() + 1) * height],
            };
            assert_eq!(decoded.blocks, blocks);
        }
    }
}

#[test]
fn independent_decoder_rejects_truncated_and_corrupt_pngs() {
    let model = compile(
        json!({
            "schema_version": 1,
            "textures": {"pixel": {"kind": "metallic_roughness", "width": 1, "height": 1,
                                   "occlusion": 0.2, "roughness": 0.4, "metallic": 0.8}}
        }),
        &ModelBudget::default(),
    )
    .unwrap();
    let png = encoded(&model, "pixel");
    assert_eq!(decode_png(png).unwrap().pixels, [51, 102, 204, 255]);
    for length in 0..png.len() {
        assert!(decode_png(&png[..length]).is_none(), "prefix {length}");
    }
    for index in [26, 46, png.len() - 1] {
        let mut corrupt = png.to_vec();
        corrupt[index] ^= 1;
        assert!(decode_png(&corrupt).is_none(), "corrupt byte {index}");
    }
}

#[test]
fn texture_budget_bills_pixels_scanlines_and_png_cumulatively() {
    let texture = json!({"kind": "metallic_roughness", "width": 1, "height": 1,
                         "occlusion": 0.25, "roughness": 0.5, "metallic": 0.75});
    let recipe = json!({"schema_version": 1, "textures": {"one": texture, "two": texture}});
    let budget = ModelBudget::default();
    assert_eq!(
        (
            budget.max_textures,
            budget.max_texture_dimension,
            budget.max_total_texture_bytes,
        ),
        (64, 1024, 32 * 1024 * 1024)
    );
    let model = compile(
        recipe.clone(),
        &ModelBudget {
            max_textures: 2,
            max_texture_dimension: 1,
            max_total_texture_bytes: 164,
            ..budget.clone()
        },
    )
    .unwrap();
    assert_eq!(encoded(&model, "one").len(), 73);
    assert_eq!(model.stats.usage.textures, 2);
    assert_eq!(model.stats.usage.texture_bytes, 164);
    for denied_budget in [
        ModelBudget {
            max_textures: 1,
            ..budget.clone()
        },
        ModelBudget {
            max_texture_dimension: 0,
            ..budget.clone()
        },
        ModelBudget {
            max_total_texture_bytes: 163,
            ..budget.clone()
        },
        ModelBudget {
            max_memory_bytes: model.stats.usage.memory_bytes - 1,
            ..budget
        },
    ] {
        assert_eq!(
            compile(recipe.clone(), &denied_budget).unwrap_err().kind,
            ModelErrorKind::BudgetExceeded
        );
    }
}

#[test]
fn shared_texture_materials_bill_all_five_bindings_per_material() {
    let mut input = json!({
        "schema_version": 1,
        "textures": {"pixel": {"kind":"metallic_roughness", "width":1, "height":1,
                                "occlusion":1.0, "roughness":0.5, "metallic":0.0}},
        "materials": {"a":{}, "b":{}, "c":{}, "d":{}}
    });
    let budget = ModelBudget::default();
    let plain = compile(input.clone(), &budget).unwrap().stats.usage;
    let slot = json!({"texture":"pixel"});
    for material in input["materials"].as_object_mut().unwrap().values_mut() {
        *material = json!({
            "base_color_texture":slot, "metallic_roughness_texture":slot, "normal_texture":slot,
            "emissive_texture":slot, "occlusion_texture":slot
        });
    }
    let bound = compile(input.clone(), &budget).unwrap().stats.usage;
    assert_eq!(bound.textures, 1);
    assert_eq!(bound.texture_bytes, plain.texture_bytes);
    let serialized_delta = bound.recipe_bytes - plain.recipe_bytes;
    let bindings = 4 * 5 * size_of::<TextureBinding>();
    let expected = plain.memory_bytes + serialized_delta + bindings;
    assert_eq!(bound.memory_bytes, expected);
    let tight = ModelBudget {
        max_memory_bytes: expected - 1,
        ..budget
    };
    let error = compile(input, &tight).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(error.message.contains("memory bytes"), "{error}");
}

#[test]
fn texture_sizes_and_material_references_are_validated() {
    let mut recipe = json!({
        "schema_version": 1,
        "textures": {"tile": {"kind": "checker", "width": 0, "height": 1, "tiles": [1, 1],
                              "color_a": [1, 1, 1, 1], "color_b": [0, 0, 0, 1]}},
        "materials": {"surface": {"base_color_texture": {"texture": "tile"}}},
        "defs": {"panel": {"op": "box", "size": [1, 1, 1]}},
        "roots": [{"source": "panel", "material": "surface"}]
    });
    let budget = ModelBudget::default();
    assert_eq!(
        compile(recipe.clone(), &budget).unwrap_err().kind,
        ModelErrorKind::InvalidRecipe
    );
    recipe["textures"]["tile"]["width"] = json!(1025);
    assert_eq!(
        compile(recipe.clone(), &budget).unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
    recipe["textures"]["tile"]["width"] = json!(1);
    recipe["materials"]["surface"]["base_color_texture"]["uv_set"] = json!(1);
    assert_eq!(
        compile(recipe.clone(), &budget).unwrap_err().kind,
        ModelErrorKind::InvalidRecipe
    );
    recipe["materials"]["surface"]["base_color_texture"] = json!({"texture": "missing"});
    assert_eq!(
        compile(recipe, &budget).unwrap_err().kind,
        ModelErrorKind::UnknownReference
    );
}

#[test]
fn srgb_color_and_orm_roles_keep_distinct_channels_and_share_the_image() {
    use TextureRole::{BaseColor, Emissive, MetallicRoughness, Normal, Occlusion};
    let model = compile(
        json!({
            "schema_version": 1,
            "textures": {
                "paint": {"kind": "checker", "width": 1, "height": 1, "tiles": [1, 1],
                          "color_a": [0.25, 0.5, 1.0, 0.5], "color_b": [0, 0, 0, 1]},
                "orm": {"kind": "metallic_roughness", "width": 1, "height": 1,
                        "occlusion": 0.2, "roughness": 0.4, "metallic": 0.8},
                "normal": {"kind": "normal_map", "width": 1, "height": 4,
                           "height_source": {"kind": "sine", "cycles": [0, 1]}, "strength": 0.5}
            },
            "materials": {
                "coat": {
                    "alpha_mode": {"mode": "mask"}, "unlit": true,
                    "emissive_strength": 2, "ior": 1.25, "transmission": 0.75,
                    "clearcoat": 0.5, "clearcoat_roughness": 0.25,
                    "base_color_texture": {"texture": "paint", "rotation_deg": 90,
                                           "offset": [0.25, 0.5], "scale": [2, 3]},
                    "emissive_texture": {"texture": "paint"},
                    "metallic_roughness_texture": {"texture": "orm"},
                    "occlusion_texture": {"texture": "orm"}, "occlusion_strength": 0.25,
                    "normal_texture": {"texture": "normal"}, "normal_scale": 0.5
                }
            },
            "defs": {"panel": {"op": "box", "size": [1, 1, 1]}},
            "roots": [{"source": "panel", "material": "coat"}, {"source": "panel"}]
        }),
        &ModelBudget::default(),
    )
    .unwrap();
    let scene = &model.scene;
    let material = scene
        .materials
        .iter()
        .find(|material| material.name.as_deref() == Some("coat"))
        .unwrap();
    assert_eq!(scene.images.len(), 3);
    assert_eq!(scene.textures.len(), 3);
    for (role, color, swizzle, strength) in [
        (
            BaseColor,
            ColorInterpretation::SrgbColor,
            TextureChannelSwizzle::RGBA,
            1.0,
        ),
        (
            Emissive,
            ColorInterpretation::SrgbColor,
            TextureChannelSwizzle::RGB,
            1.0,
        ),
        (
            MetallicRoughness,
            ColorInterpretation::Data,
            TextureChannelSwizzle::BLUE_GREEN,
            1.0,
        ),
        (
            Occlusion,
            ColorInterpretation::Data,
            TextureChannelSwizzle::RED,
            0.25,
        ),
        (
            Normal,
            ColorInterpretation::Data,
            TextureChannelSwizzle::RGB,
            0.5,
        ),
    ] {
        let binding = material.binding(role).unwrap();
        assert_eq!(binding.uv_set, 0);
        assert_eq!(binding.color_interpretation, color);
        assert_eq!(binding.swizzle, swizzle);
        assert_eq!(binding.strength, strength);
    }
    let mr = material.binding(MetallicRoughness).unwrap();
    let ao = material.binding(Occlusion).unwrap();
    assert_eq!(scene[mr.texture].image, scene[ao.texture].image);
    assert_eq!(
        decode_png(encoded(&model, "orm")).unwrap().pixels,
        [51, 102, 204, 255]
    );
    let transform = material.binding(BaseColor).unwrap().transform;
    assert_eq!(transform.rotation, std::f32::consts::FRAC_PI_2);
    assert_eq!(transform.offset.to_array(), [0.25, 0.5]);
    assert_eq!(transform.scale.to_array(), [2.0, 3.0]);
    assert_eq!(transform.pivot.to_array(), [0.0; 2]);
    assert_eq!(material.shading_model, ShadingModel::Unlit);
    assert_eq!(material.alpha_mode, AlphaMode::Mask { cutoff: 0.5 });
    assert_eq!(material.emissive_strength, 2.0);
    assert_eq!(material.ior, Some(1.25));
    assert_eq!(material.transmission.unwrap().factor, 0.75);
    assert_eq!(material.clearcoat.unwrap().factor, 0.5);
    assert_eq!(material.clearcoat.unwrap().roughness, 0.25);

    let mut tangent_streams = 0;
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        let bound = primitive
            .material
            .is_some_and(|id| scene[id].binding(Normal).is_some());
        assert_eq!(primitive.tangents.is_some(), bound);
        if let Some(tangents) = &primitive.tangents {
            tangent_streams += 1;
            assert_eq!(tangents.domain, AttributeDomain::Vertex);
            assert_eq!(tangents.values.len(), primitive.positions.len());
        }
    }
    assert!(tangent_streams > 0);
    assert_eq!(
        decode_png(encoded(&model, "normal")).unwrap().pixels,
        [128, 170, 248, 128, 85, 248, 128, 85, 248, 128, 170, 248]
    );
}

#[test]
fn mirrored_directional_normal_map_preserves_the_reflected_tangent_frame() {
    use baozi_model::math::{cross, dot, length, mul_scalar};

    let model = compile(
        json!({
            "schema_version":1,
            "defs": {
                "panel":{"op":"box","size":[4,2,1]},
                "mirror":{"op":"mirror","source":"panel","axis":"x"}
            },
            "textures":{"relief":{"kind":"normal_map","width":8,"height":8,
                "height_source":{"kind":"sine","cycles":[1,2]},"strength":0.375}},
            "materials":{"panel":{"normal_texture":{"texture":"relief"}}},
            "roots":[{"source":"panel","material":"panel"},{"source":"mirror","material":"panel"}]
        }),
        &ModelBudget::default(),
    )
    .unwrap();
    let [original, mirrored] = model.scene.meshes.as_slice() else {
        panic!("expected two panels")
    };
    let panel = &original.primitives[0];
    let mirror = &mirrored.primitives[0];
    let panel_tangents = &panel.tangents.as_ref().unwrap().values;
    let mirror_tangents = &mirror.tangents.as_ref().unwrap().values;
    let panel_normals = &panel.normals.as_ref().unwrap().values;
    let mirror_normals = &mirror.normals.as_ref().unwrap().values;
    let reflect = |[x, y, z]: [f64; 3]| [-x, y, z];
    for (corner, &normal) in panel_normals.iter().enumerate() {
        let vertex = panel.vertex_index(corner);
        let position = panel.positions.get_f64(vertex);
        let normal = normal.map(f64::from);
        let [x, y, z, sign] = panel_tangents[vertex].map(f64::from);
        let tangent = [x, y, z];
        assert!((length(tangent) - 1.0).abs() < 1e-6);
        assert!(dot(normal, tangent).abs() < 1e-6);
        assert_eq!(sign.abs(), 1.0);
        let matching = (0..mirror.corner_count())
            .find(|&candidate| {
                mirror.positions.get_f64(mirror.vertex_index(candidate)) == reflect(position)
                    && mirror_normals[candidate].map(f64::from) == reflect(normal)
            })
            .unwrap();
        let [mx, my, mz, msign] = mirror_tangents[mirror.vertex_index(matching)].map(f64::from);
        let mirror_tangent = [mx, my, mz];
        assert_eq!(mirror_tangent, reflect(tangent));
        assert_eq!(msign, -sign);
        let bitangent = mul_scalar(cross(normal, tangent), sign);
        let mirror_bitangent = mul_scalar(cross(reflect(normal), mirror_tangent), msign);
        assert_eq!(mirror_bitangent, reflect(bitangent));
    }
}

#[test]
fn authored_effective_defaults_keep_legacy_canonical_identity() {
    let recipe = |material| {
        Recipe::from_json_bounded(
            &serde_json::to_vec(&json!({"schema_version": 1, "materials": {"mat": material}}))
                .unwrap(),
            &ModelBudget::default(),
        )
        .unwrap()
    };
    let legacy = recipe(json!({}));
    let explicit = recipe(json!({
        "emissive_strength": 1, "ior": 1.5, "transmission": -0.0,
        "clearcoat": 0, "clearcoat_roughness": 0,
        "unlit": false, "alpha_mode": {"mode": "opaque"},
        "normal_scale": 1, "occlusion_strength": 1,
        "base_color_texture": null
    }));
    assert_eq!(
        legacy.to_canonical_json().unwrap(),
        explicit.to_canonical_json().unwrap()
    );
    assert_eq!(legacy.digest().unwrap(), explicit.digest().unwrap());
    assert_eq!(
        serde_json::to_value(&legacy.materials["mat"]).unwrap(),
        json!({"base_color": [1.0, 1.0, 1.0, 1.0], "metallic": 0.0,
               "roughness": 1.0, "emissive": [0.0, 0.0, 0.0], "double_sided": false})
    );
}

#[test]
fn alpha_blend_and_invalid_material_factors_report_the_recipe_contract() {
    let blend: MaterialDef =
        serde_json::from_value(json!({"alpha_mode": {"mode": "blend"}})).unwrap();
    let material = blend.lower("blend", &Default::default()).unwrap();
    assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    for invalid in [
        json!({"alpha_mode": {"mode": "mask", "cutoff": -0.25}}),
        json!({"metallic": 1.25}),
        json!({"occlusion_strength": 1.25}),
        json!({"clearcoat_roughness": -0.1}),
        json!({"ior": 0.5}),
    ] {
        let material: MaterialDef = serde_json::from_value(invalid).unwrap();
        assert_eq!(
            material.validate().unwrap_err().kind,
            ModelErrorKind::InvalidRecipe
        );
    }
}

#[test]
fn checker_samples_pixel_centers_and_brush_seed_is_stable_across_builds() {
    let model = |seed: u64| {
        compile(
            json!({
                "schema_version": 1,
                "textures": {
                    "check": {"kind": "checker", "width": 3, "height": 1, "tiles": [2, 1],
                              "color_a": [0, 0, 0, 1], "color_b": [1, 1, 1, 1]},
                    "brush": {"kind": "brushed_metal", "width": 3, "height": 8, "streaks": 8,
                              "seed": seed, "color_a": [0, 0, 0, 1], "color_b": [1, 1, 1, 1]},
                    "height": {"kind": "normal_map", "width": 1, "height": 8,
                               "height_source": {"kind": "brushed_metal", "seed": seed, "streaks": 8}}
                }
            }),
            &ModelBudget::default(),
        )
        .unwrap()
    };
    let first = model(u64::MAX);
    assert_eq!(encoded(&first, "brush"), encoded(&model(u64::MAX), "brush"));
    assert_ne!(
        encoded(&first, "brush"),
        encoded(&model(u64::MAX - 1), "brush")
    );
    let brush = decode_png(encoded(&first, "brush")).unwrap();
    for (row, gray) in brush
        .pixels
        .as_chunks::<12>()
        .0
        .iter()
        .zip([244, 198, 154, 198, 227, 241, 203, 199])
    {
        assert_eq!(row.as_slice(), [gray, gray, gray, 255].repeat(3).as_slice());
    }
    assert_eq!(
        decode_png(encoded(&first, "height")).unwrap().pixels,
        [
            128, 124, 255, 128, 10, 178, 128, 127, 255, 128, 238, 190, 128, 228, 206, 128, 56, 233,
            128, 28, 207, 128, 226, 208,
        ]
    );
    assert_eq!(
        decode_png(encoded(&first, "check")).unwrap().pixels,
        [0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255]
    );
}

#[test]
fn stripes_grid_gradient_and_brick_sample_at_pixel_centers() {
    let black = [0, 0, 0, 255];
    let white = [255; 4];
    let model = compile(
        json!({
            "schema_version": 1,
            "textures": {
                "stripes": {"kind": "stripes", "width": 2, "height": 3, "axis": "v", "count": 2,
                            "color_a": [0, 0, 0, 1], "color_b": [1, 1, 1, 1]},
                "grid": {"kind": "grid", "width": 4, "height": 4, "tiles": [1, 1], "line_width": 0.25,
                         "color_a": [0, 0, 0, 1], "color_b": [1, 1, 1, 1]},
                "gradient": {"kind": "gradient", "width": 2, "height": 1,
                             "color_a": [0, 0, 0, 0], "color_b": [1, 1, 1, 1]},
                "brick": {"kind": "brick", "width": 8, "height": 2, "tiles": [2, 2], "mortar_width": 0.25,
                          "brick_color": [0, 0, 0, 1], "mortar_color": [1, 1, 1, 1]}
            }
        }),
        &ModelBudget::default(),
    )
    .unwrap();
    for (name, expected) in [
        (
            "stripes",
            [black, black, white, white, white, white].concat(),
        ),
        (
            "grid",
            [
                white, white, white, white, white, black, black, white, white, black, black, white,
                white, white, white, white,
            ]
            .concat(),
        ),
        ("gradient", vec![137, 137, 137, 64, 225, 225, 225, 191]),
        (
            "brick",
            [
                white, black, black, white, white, black, black, white, black, white, white, black,
                black, white, white, black,
            ]
            .concat(),
        ),
    ] {
        assert_eq!(
            decode_png(encoded(&model, name)).unwrap().pixels,
            expected,
            "{name}"
        );
    }
}

struct DecodedPng {
    width: usize,
    height: usize,
    channels: usize,
    pixels: Vec<u8>,
    blocks: Vec<usize>,
}

fn decode_png(input: &[u8]) -> Option<DecodedPng> {
    let mut input = input.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let header = png_chunk(&mut input, b"IHDR")?;
    let width = usize::try_from(u32::from_be_bytes(header.get(..4)?.try_into().ok()?)).ok()?;
    let height = usize::try_from(u32::from_be_bytes(header.get(4..8)?.try_into().ok()?)).ok()?;
    let channels = match header.get(8..)? {
        [8, 2, 0, 0, 0] => 3,
        [8, 6, 0, 0, 0] => 4,
        _ => return None,
    };
    if width == 0 || height == 0 {
        return None;
    }
    let stride = width.checked_mul(channels)?.checked_add(1)?;
    let payload = png_chunk(&mut input, b"IDAT")?;
    if !png_chunk(&mut input, b"IEND")?.is_empty() || !input.is_empty() {
        return None;
    }
    let (checksum_input, checksum) = payload.split_at_checked(payload.len().checked_sub(4)?)?;
    let [cmf, flags, body @ ..] = checksum_input else {
        return None;
    };
    if cmf & 15 != 8
        || cmf >> 4 > 7
        || flags & 32 != 0
        || u16::from_be_bytes([*cmf, *flags]) % 31 != 0
    {
        return None;
    }
    let filtered_len = height.checked_mul(stride)?;
    let mut filtered = Vec::new();
    let mut blocks = Vec::new();
    let mut body = body;
    loop {
        let [tag, len_lo, len_hi, not_lo, not_hi, data @ ..] = body else {
            return None;
        };
        let len = u16::from_le_bytes([*len_lo, *len_hi]);
        if *tag > 1 || len != !u16::from_le_bytes([*not_lo, *not_hi]) {
            return None;
        }
        let (block, remainder) = data.split_at_checked(usize::from(len))?;
        filtered.extend_from_slice(block);
        blocks.push(block.len());
        if filtered.len() > filtered_len {
            return None;
        }
        body = remainder;
        if *tag == 1 {
            break;
        }
    }
    if !body.is_empty() || filtered.len() != filtered_len {
        return None;
    }
    let (mut sum, mut weighted) = (1u64, filtered.len() as u64);
    for (index, byte) in filtered.iter().enumerate() {
        sum += u64::from(*byte);
        weighted += u64::from(*byte) * (filtered.len() - index) as u64;
    }
    let adler = ((weighted % 65_521) << 16) | (sum % 65_521);
    if checksum != (adler as u32).to_be_bytes() {
        return None;
    }
    let mut pixels = Vec::new();
    for row in filtered.chunks_exact(stride) {
        pixels.extend_from_slice(row.strip_prefix(&[0])?);
    }
    Some(DecodedPng {
        width,
        height,
        channels,
        pixels,
        blocks,
    })
}

fn png_chunk<'a>(input: &mut &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let (length, contents) = input.split_at_checked(4)?;
    let length = usize::try_from(u32::from_be_bytes(length.try_into().ok()?)).ok()?;
    let (covered, trailer) = contents.split_at_checked(length.checked_add(4)?)?;
    let data = covered.strip_prefix(tag)?;
    let (expected, remainder) = trailer.split_at_checked(4)?;
    let mut crc = u32::MAX;
    for &byte in covered {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0xedb8_8320
            };
        }
    }
    if expected != (!crc).to_be_bytes() {
        return None;
    }
    *input = remainder;
    Some(data)
}
