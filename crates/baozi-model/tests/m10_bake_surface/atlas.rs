use baozi_core::{TexcoordChannel, TextureChannel, TextureChannelSwizzle};

use super::*;

const WHITE: [u8; 4] = [255; 4];

fn white_box(size: [f64; 3]) -> Value {
    let mut input = recipe(
        json!({"op": "box", "size": size}),
        Value::Null,
        Value::Null,
        128,
    );
    input["materials"]["paint"]["base_color"] = json!([1, 1, 1, 1]);
    input["materials"]["paint"]["metallic"] = json!(0.2);
    input
}

fn triangle_uv(map: &BakedMap<'_>, first: usize, weights: Vec3D) -> [f64; 2] {
    let uvs = [first, first + 1, first + 2].map(|i| map.corner_uv(i));
    std::array::from_fn(|axis| dot(uvs.map(|uv| uv[axis]), weights))
}

fn nearest(map: &BakedMap<'_>, uv: [f64; 2]) -> [u8; 4] {
    let [x, y] = uv.map(|u| (u * map.size[0] as f64).floor() as usize);
    map.pixel(x.min(map.size[0] - 1), y.min(map.size[1] - 1))
}

fn bilinear(map: &BakedMap<'_>, uv: [f64; 2], mip: u32) -> [f64; 4] {
    let block = 1 << mip;
    let side = map.size[0] / block;
    let position = uv.map(|v| v * side as f64 - 0.5);
    let origin = position.map(f64::floor);
    let [tx, ty] = std::array::from_fn(|i| position[i] - origin[i]);
    let blocks = std::array::from_fn::<_, 4, _>(|i| {
        let index = |axis: usize, offset: usize| {
            (origin[axis] as isize + offset as isize).clamp(0, side as isize - 1) as usize
        };
        let [x, y] = [index(0, i % 2) * block, index(1, i / 2) * block];
        let mut sum = [0.0; 4];
        for dy in 0..block {
            for dx in 0..block {
                for (sum, byte) in sum.iter_mut().zip(map.pixel(x + dx, y + dy)) {
                    *sum += f64::from(byte);
                }
            }
        }
        sum.map(|sum| sum / (block * block) as f64)
    });
    std::array::from_fn(|c| {
        let [a, b, c, d] = blocks.map(|v| v[c]);
        (a * (1.0 - tx) + b * tx) * (1.0 - ty) + (c * (1.0 - tx) + d * tx) * ty
    })
}

#[test]
fn conservative_rasterization_fills_the_entire_thin_box() {
    let model = build(&white_box([2.0, 2.0, 0.001]));
    let map = BakedMap::new(&model.scene, "finished", TextureRole::BaseColor);
    let mut thin_triangles = 0;
    for first in (0..map.primitive.corner_count()).step_by(3) {
        let points = positions(map.primitive, [first, first + 1, first + 2]);
        thin_triangles += usize::from(points.iter().any(|p| p[2] != points[0][2]));
        for weights in [
            [1.0 / 3.0; 3],
            [0.98, 0.01, 0.01],
            [0.01, 0.98, 0.01],
            [0.01, 0.01, 0.98],
        ] {
            let uv = triangle_uv(&map, first, weights);
            assert_eq!(nearest(&map, uv), WHITE, "triangle {first}, UV {uv:?}");
        }
    }
    assert_eq!(thin_triangles, 8);
}

#[test]
fn uniform_maps_stay_constant_at_uv_corners_through_mip_two() {
    let model = build(&white_box([2.0; 3]));
    for (role, expected) in [
        (TextureRole::BaseColor, WHITE),
        (TextureRole::MetallicRoughness, [255, 204, 51, 255]),
    ] {
        let map = BakedMap::new(&model.scene, "finished", role);
        for i in 0..map.primitive.corner_count() {
            let uv = map.corner_uv(i);
            for mip in 0..=2 {
                let actual = bilinear(&map, uv, mip);
                for (a, b) in actual.into_iter().zip(expected) {
                    assert!(
                        (a - f64::from(b)).abs() < 1e-9,
                        "{role:?} mip {mip} UV {uv:?}: {actual:?}"
                    );
                }
            }
        }
    }
}

fn external_operation(scene: Scene, operation: Value) -> Result<CompiledModel, ModelError> {
    let doc = json!({
        "schema_version": 1,
        "defs": {"stock": {"op": "external_solid", "logical_ref": "stock"}, "finish": operation},
        "roots": [{"source": "finish", "name": "finished"}]
    });
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(&doc).unwrap(), &budget)?;
    let mut assets = MemoryAssetResolver::new();
    assets.insert("stock", scene);
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut assets,
        CsgControl::default(),
    )
}

fn external_box(prepared: bool) -> Scene {
    build(&json!({
        "schema_version": 1,
        "defs": {"box": stock_box(), "atlas": {"op": "auto_uv", "source": "box",
            "resolution": 128, "gutter_px": 8}},
        "roots": [{"source": if prepared { "atlas" } else { "box" }}]
    }))
    .scene
}

fn split_triangles(scene: &mut Scene, mut assign: impl FnMut(usize, &mut Primitive)) {
    let original = &scene.meshes[0].primitives[0];
    let uv = original.texcoord(0).unwrap();
    let TexcoordValues::Vec2(uvs) = &uv.values else {
        panic!("expected UV0")
    };
    scene.meshes[0].primitives = (0..original.corner_count())
        .step_by(3)
        .map(|first| {
            let corners = [first, first + 1, first + 2];
            let mut primitive = Primitive::new(
                TopologyKind::Triangles,
                positions(original, corners).to_vec().into(),
            );
            primitive.material = original.material;
            let uvs = corners.map(|i| match uv.domain {
                AttributeDomain::Corner => uvs[i],
                AttributeDomain::Vertex => uvs[original.vertex_index(i)],
                _ => panic!("expected corner or vertex UVs"),
            });
            primitive.texcoords.push(TexcoordChannel::new(
                AttributeDomain::Corner,
                TexcoordValues::Vec2(uvs.to_vec()),
            ));
            assign(first / 3, &mut primitive);
            primitive
        })
        .collect();
}

fn bake(gutter_px: u32) -> Value {
    json!({"op": "bake_surface_maps", "source": "stock", "resolution": 128, "gutter_px": gutter_px})
}

fn decal() -> Value {
    json!({"op": "project_decal", "source": "stock", "face_selector": "top", "resolution": 128,
        "gutter_px": 4, "projection": {"kind": "planar", "origin": [0, 1, 0], "u_axis": [1, 0, 0],
            "v_axis": [0, 0, -1], "width_m": 2.2, "height_m": 2.2, "max_depth_m": 0.1,
            "front_facing_only": true},
        "pattern": {"kind": "caution_stripes", "color_a": [1, 0, 0, 1], "color_b": [1, 0, 0, 1],
            "count": 2, "angle_deg": 0}})
}

fn texture(
    scene: &mut Scene,
    material: baozi_core::MaterialId,
    role: TextureRole,
    data: ImageData,
) -> baozi_core::TextureId {
    let mut image = Image::new(data);
    image.name = Some("External pattern".into());
    let image = scene.add_image(image);
    let id = scene.add_texture(Texture::new(image));
    scene[material].bindings.push(TextureBinding::new(role, id));
    id
}

#[test]
fn continuous_author_uvs_split_at_a_coplanar_material_boundary() {
    let mut scene = external_box(true);
    let white = scene.meshes[0].primitives[0].material.unwrap();
    scene[white]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color = [1.0; 4];
    let mut red = scene[white].clone();
    red.pbr_metallic_roughness.as_mut().unwrap().base_color = [1.0, 0.0, 0.0, 1.0];
    let red = scene.add_material(red);
    let mut painted = false;
    split_triangles(&mut scene, |_, primitive| {
        if !painted && positions(primitive, [0, 1, 2]).iter().all(|p| p[1] == 1.0) {
            primitive.material = Some(red);
            painted = true;
        }
    });
    assert!(painted);
    let model = external_operation(scene, bake(4)).unwrap();
    let scene = &model.scene;
    let top: Vec<_> = scene.meshes[0]
        .primitives
        .iter()
        .flat_map(|p| {
            (0..p.corner_count()).step_by(3).filter_map(move |i| {
                let points = positions(p, [i, i + 1, i + 2]);
                points.iter().all(|p| p[1] == 1.).then_some((p, i, points))
            })
        })
        .collect();
    assert_eq!(top.len(), 2);
    let mut colors = Vec::new();
    for (index, &(primitive, first, points)) in top.iter().enumerate() {
        let opposite = points
            .iter()
            .position(|p| !top[1 - index].2.contains(p))
            .unwrap();
        let map = BakedMap::for_primitive(scene, primitive, TextureRole::BaseColor);
        let color = nearest(&map, triangle_uv(&map, first, [1.0 / 3.0; 3]));
        colors.push(color);
        let mut weights = [0.4999; 3];
        weights[opposite] = 0.0002;
        let sample = bilinear(&map, triangle_uv(&map, first, weights), 0);
        assert_eq!(
            sample.map(|v| v.round() as u8),
            color,
            "bilinear seam sample {sample:?}"
        );
    }
    colors.sort_unstable();
    assert_eq!(colors, [[255, 0, 0, 255], WHITE]);
}

#[test]
fn bake_accepts_a_small_exact_determinant_and_shades_finite_texels() {
    let mut scene = external_box(true);
    let tiny = 2.0_f32.powi(-60);
    split_triangles(&mut scene, |i, p| {
        let uvs = if i == 0 {
            [[0.375, 0.375], [0.0, 0.0], [tiny, 0.0]]
        } else {
            let x = 0.5 + ((i - 1) % 4) as f32 * 0.125;
            let y = 0.5 + ((i - 1) / 4) as f32 * 0.125;
            [[x, y], [x + 0.03125, y], [x, y + 0.03125]]
        };
        p.texcoords[0].values = TexcoordValues::Vec2(uvs.to_vec());
    });
    let material = scene.meshes[0].primitives[0].material.unwrap();
    scene[material]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color = [1.0; 4];
    let model = external_operation(scene, bake(0)).unwrap();
    let map = BakedMap::new(&model.scene, "finished", TextureRole::BaseColor);
    assert_eq!(nearest(&map, [0.25, 0.25]), WHITE);
    assert!((0..map.primitive.corner_count()).any(|i| map.corner_uv(i) == [f64::from(tiny), 0.0]));
}

#[test]
fn rebake_uses_linear_rgb_strength_and_swizzles_color_before_transfer() {
    let mut scene = external_box(false);
    let material = scene.meshes[0].primitives[0].material.unwrap();
    scene[material]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color = [1.0; 4];
    texture(
        &mut scene,
        material,
        TextureRole::BaseColor,
        ImageData::Pixels {
            width: 1,
            height: 1,
            format: PixelFormat::Rgba8,
            bytes: [128, 255, 255, 255].into(),
        },
    );
    let binding = scene[material].bindings.last_mut().unwrap();
    binding.strength = 0.5;
    use TextureChannel::{Alpha, Blue, Green, Red};
    binding.swizzle = TextureChannelSwizzle::Four([Alpha, Green, Blue, Red]);
    let model = external_operation(scene, bake(4)).unwrap();
    let [r, g, b, a] = BakedMap::new(&model.scene, "finished", TextureRole::BaseColor)
        .at([0.0, 1.0, 0.0])
        .0;
    for v in [r, g, b] {
        assert!(
            (ColorInterpretation::srgb_to_linear_channel(f32::from(v) / 255.) - 0.5).abs() < 0.004
        );
    }
    assert_eq!(a, 128);
}

#[test]
fn rebake_rejects_invalid_float_texels_on_sampled_lanes() {
    for invalid in [f32::NAN, f32::INFINITY, -0.25, 1.25] {
        let mut scene = external_box(false);
        let material = scene.meshes[0].primitives[0].material.unwrap();
        scene[material].name = Some("External paint".into());
        texture(
            &mut scene,
            material,
            TextureRole::BaseColor,
            ImageData::Pixels {
                width: 1,
                height: 1,
                format: PixelFormat::Rgba32Float,
                bytes: [invalid, 1., 1., 1.]
                    .into_iter()
                    .flat_map(f32::to_le_bytes)
                    .collect::<Vec<_>>()
                    .into(),
            },
        );
        let error = external_operation(scene, bake(4)).unwrap_err();
        for label in ["BaseColor", "External pattern", "External paint"] {
            assert!(error.message.contains(label), "{error}");
        }
    }
}

#[test]
fn decal_on_a_reused_atlas_needs_only_selected_materials_decoded() {
    let mut scene = external_box(true);
    let solid = scene.meshes[0].primitives[0].material.unwrap();
    let textured = scene.add_material(scene[solid].clone());
    texture(
        &mut scene,
        textured,
        TextureRole::BaseColor,
        ImageData::Encoded {
            bytes: vec![1, 2, 3].into(),
            media_type: Some("image/png".into()),
            uri: None,
        },
    );
    split_triangles(&mut scene, |_, primitive| {
        if positions(primitive, [0, 1, 2]).iter().any(|v| v[1] != 1.0) {
            primitive.material = Some(textured);
        }
    });
    let model = external_operation(scene, decal()).unwrap();
    let scene = &model.scene;
    for p in &scene.meshes[0].primitives {
        let binding = scene[p.material.unwrap()]
            .binding(TextureRole::BaseColor)
            .unwrap();
        let image = &scene[scene[binding.texture].image];
        if (0..p.corner_count()).all(|i| p.positions.get_f64(p.vertex_index(i))[1] == 1.) {
            assert_eq!(
                BakedMap::for_primitive(scene, p, TextureRole::BaseColor)
                    .at([0., 1., 0.])
                    .0,
                [255, 0, 0, 255]
            );
        } else {
            assert!(
                matches!(&image.data, ImageData::Encoded {bytes, ..} if bytes.as_ref() == [1, 2, 3])
            );
        }
    }
}

#[test]
fn uv0_normal_and_emissive_are_rejected_only_when_repacking() {
    for (role, field) in [
        (TextureRole::Normal, "normal_texture"),
        (TextureRole::Emissive, "emissive_texture"),
    ] {
        let mut input = white_box([2.0; 3]);
        input["textures"] = json!({
            "normal": {"kind": "normal_map", "width": 16, "height": 16,
                "height_source": {"kind": "diamond_knurl", "cells_u": 2, "cells_v": 2, "depth_bp": 500}},
            "glow": {"kind": "checker", "width": 1, "height": 1, "color_a": [1, 1, 1, 1], "color_b": [1, 1, 1, 1], "tiles": [1, 1]}
        });
        input["materials"]["paint"][field] =
            json!({"texture": if role == TextureRole::Normal {"normal"} else {"glow"}});
        for mut operation in [bake(4), decal()] {
            operation["source"] = json!("painted");
            input["defs"]["baked"] = operation;
            let e = compile(&input, &ModelBudget::default(), CsgControl::default()).unwrap_err();
            assert!(e.message.contains(&format!("{role:?}")), "{e}");

            let mut prepared = input.clone();
            prepared["defs"]["atlas"] =
                json!({"op": "auto_uv", "source": "stock", "resolution": 128, "gutter_px": 8});
            prepared["defs"]["painted"]["source"] = json!("atlas");
            prepared["roots"]
                .as_array_mut()
                .unwrap()
                .push(json!({"source": "painted", "name": "original"}));
            let model = build(&prepared);
            let scene = &model.scene;
            let original = primitive(scene, "original");
            let binding = scene[original.material.unwrap()].binding(role).unwrap();
            let node = scene
                .nodes
                .iter()
                .find(|n| n.name.as_deref() == Some("finished"))
                .unwrap();
            for p in &scene[scene[node.mesh_instances[0]].mesh].primitives {
                assert_eq!(scene[p.material.unwrap()].binding(role), Some(binding));
            }
            if prepared["defs"]["baked"]["op"] == "bake_surface_maps" {
                assert_eq!(primitive(scene, "finished").texcoords, original.texcoords);
            }
        }
    }
}
