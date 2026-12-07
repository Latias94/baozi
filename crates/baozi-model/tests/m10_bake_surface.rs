use baozi_core::{
    AttributeDomain, CancellationToken, ColorInterpretation, Image, ImageData, Material,
    PixelFormat, Primitive, Scene, TexcoordValues, Texture, TextureBinding, TextureRole,
    TopologyKind, UvOrigin,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{MemoryAssetResolver, NoopAssetResolver};
use baozi_model::math::{Vec3D, cross, dot, length, sub};
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

const WEAR_WIDTH: f64 = 0.4;
const PAINT_ROUGHNESS: f32 = 0.8;

#[path = "m10_bake_surface/atlas.rs"]
mod atlas;

fn wear() -> Value {
    json!({
        "wear_color": [0.8, 0.8, 0.8], "wear_roughness": 0.2, "wear_metallic": 1.0,
        "dihedral_threshold_deg": 30.0, "wear_width_m": WEAR_WIDTH, "intensity": 1.0
    })
}

fn ao(samples: u32) -> Value {
    json!({
        "ao_darkening": 0.0, "ao_roughness_boost": 0.0,
        "ray_samples": samples, "max_distance_m": 0.65
    })
}

fn recipe(source: Value, edge_wear: Value, cavity_ao: Value, resolution: u32) -> Value {
    json!({
        "schema_version": 1,
        "materials": {"paint": {
            "base_color": [0.15, 0.4, 0.2, 1.0], "roughness": PAINT_ROUGHNESS, "metallic": 0.0
        }},
        "defs": {
            "stock": source,
            "painted": {"op": "paint_material", "source": "stock", "selector": "all", "material": "paint"},
            "baked": {
                "op": "bake_surface_maps", "source": "painted", "resolution": resolution, "gutter_px": 4,
                "edge_wear": edge_wear, "cavity_ao": cavity_ao
            }
        },
        "roots": [{"source": "baked", "name": "finished"}]
    })
}

fn stock_box() -> Value {
    json!({"op": "box", "size": [2.0, 2.0, 2.0]})
}

fn compile(
    input: &Value,
    budget: &ModelBudget,
    control: CsgControl<'_>,
) -> Result<CompiledModel, ModelError> {
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(input).unwrap(), budget)?;
    compile_recipe(
        &recipe,
        budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        control,
    )
}

fn build(input: &Value) -> CompiledModel {
    compile(input, &ModelBudget::default(), CsgControl::default()).unwrap()
}

#[test]
fn convex_wear_uses_a_smooth_falloff_in_local_meters() {
    let input = recipe(stock_box(), wear(), Value::Null, 256);
    let model = build(&input);
    let orm = BakedMap::orm(&model.scene, "finished");
    for distance in [0.1, 0.2, 0.32, 0.5, 0.89] {
        let (sample, position) = orm.at([1.0 - distance, 1.0, 0.17]);
        let distance = 1.0 - position[0];
        let t = (1.0 - distance / WEAR_WIDTH).max(0.0);
        let weight = t * t * (3.0 - 2.0 * t);
        assert!((f64::from(sample[2]) / 255.0 - weight).abs() < 0.01);
        let roughness = f64::from(PAINT_ROUGHNESS) * (1.0 - weight) + 0.2 * weight;
        assert!((f64::from(sample[1]) / 255.0 - roughness).abs() < 0.01);
        assert_eq!(sample[0], 255);
    }

    let mut at_threshold = input;
    at_threshold["defs"]["baked"]["edge_wear"]["dihedral_threshold_deg"] = json!(90.0);
    let model = build(&at_threshold);
    assert_eq!(
        BakedMap::orm(&model.scene, "finished")
            .at([0.9, 1.0, 0.17])
            .0[2],
        0
    );
}

#[test]
fn reversing_the_cap_diagonal_preserves_baked_wear() {
    let outer = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
    let mut rotated = outer;
    rotated.rotate_left(1);
    let extruded = |outer| {
        build(&recipe(
            json!({"op": "extrude", "height": 2.0, "profile": {"outer": outer}}),
            wear(),
            Value::Null,
            256,
        ))
    };
    let a = extruded(outer);
    let b = extruded(rotated);
    let [a, b] = [&a, &b].map(|model| BakedMap::orm(&model.scene, "finished"));
    assert_ne!(cap_diagonal(a.primitive), cap_diagonal(b.primitive));
    for p in [[0.89, 1.0, 0.17], [0.12, 1.0, 0.14], [0.12, 1.0, -0.14]] {
        let [a, b] = [&a, &b].map(|orm| orm.at(p).0[2]);
        assert!(a.abs_diff(b) <= 16, "wear differs at {p:?}: {a} versus {b}");
        if p[0] < 0.5 {
            assert_eq!([a, b], [0, 0]);
        }
    }
}

#[test]
fn concave_crease_occludes_rays_and_stays_unworn() {
    let mut cavity = ao(32);
    cavity["ao_darkening"] = json!(0.75);
    let input = recipe(
        json!({"op": "extrude", "height": 2.0, "profile": {
            "outer": [[-2,-2], [2,-2], [2,0], [0,0], [0,2], [-2,2]]
        }}),
        wear(),
        cavity,
        256,
    );
    let model = build(&input);
    let orm = BakedMap::orm(&model.scene, "finished");
    let crease = orm.at([0.1, 0.06, 0.0]).0;
    let flat = orm.at([1.12, 0.06, 0.0]).0;
    let convex = orm.at([1.88, 0.06, 0.0]).0;
    assert!(crease[0] < 204, "crease visibility: {}", crease[0]);
    assert_eq!(flat[0], 255);
    assert_eq!([crease[2], flat[2]], [0, 0]);
    assert!(convex[2] > 160);
    assert_eq!(crease[1], flat[1]);

    let base = BakedMap::new(&model.scene, "finished", TextureRole::BaseColor);
    let [crease_rgb, flat_rgb] = [[0.1, 0.06, 0.0], [1.12, 0.06, 0.0]].map(|p| base.at(p).0);
    for channel in 0..3 {
        assert!(crease_rgb[channel] < flat_rgb[channel]);
    }
    assert_eq!([crease_rgb[3], flat_rgb[3]], [255, 255]);

    let repeat = build(&input);
    assert!(orm.bytes == BakedMap::orm(&repeat.scene, "finished").bytes);
}

#[test]
fn baking_keeps_the_unbaked_siblings_material() {
    let mut input = recipe(stock_box(), wear(), ao(4), 64);
    let alone = build(&input);
    input["roots"].as_array_mut().unwrap().push(json!({
        "source": "painted", "name": "sibling", "transform": {"translate": [2.2, 0.0, 0.0]}
    }));
    let model = build(&input);
    let scene = &model.scene;
    let finished = primitive(scene, "finished").material.unwrap();
    let sibling = primitive(scene, "sibling").material.unwrap();
    assert_ne!(finished, sibling);
    let original = &scene[sibling];
    let factors = original.pbr_metallic_roughness.unwrap();
    assert_eq!(factors.base_color, [0.15, 0.4, 0.2, 1.0]);
    assert_eq!(factors.metallic, 0.0);
    assert_eq!(factors.roughness, PAINT_ROUGHNESS);
    assert!(original.binding(TextureRole::Occlusion).is_none());

    let baked = &scene[finished];
    let factors = baked.pbr_metallic_roughness.unwrap();
    assert_eq!(factors.metallic, 1.0);
    assert_eq!(factors.roughness, 1.0);
    assert_eq!(factors.base_color, [1.0; 4]);
    let mr = image(scene, baked, TextureRole::MetallicRoughness);
    assert_eq!(mr, image(scene, baked, TextureRole::Occlusion));
    assert_eq!(baked.binding(TextureRole::Occlusion).unwrap().strength, 1.0);
    assert!(
        BakedMap::orm(scene, "finished").bytes == BakedMap::orm(&alone.scene, "finished").bytes
    );
}

#[test]
fn rewrapping_resamples_procedural_base_color_in_original_uvs() {
    let mut input = recipe(stock_box(), Value::Null, Value::Null, 128);
    input["textures"] = json!({
        "ramp": {"kind": "gradient", "width": 64, "height": 2,
            "color_a": [0, 0, 0, 0.25], "color_b": [1, 1, 1, 0.75]},
        "metal": {"kind": "metallic_roughness", "width": 1, "height": 1,
            "occlusion": 0.2, "roughness": 0.5, "metallic": 0.8}
    });
    input["materials"]["paint"] = json!({
        "base_color": [0.5, 0.3, 0.8, 0.9], "roughness": 0.6, "metallic": 0.5,
        "base_color_texture": {"texture": "ramp", "scale": [0.25, 1], "offset": [0.125, 0]},
        "metallic_roughness_texture": {"texture": "metal"},
        "occlusion_texture": {"texture": "metal"}, "occlusion_strength": 0.5
    });
    let model = build(&input);
    let base = BakedMap::new(&model.scene, "finished", TextureRole::BaseColor);
    let orm = BakedMap::orm(&model.scene, "finished");
    for z in [-0.8, 0.0, 0.75] {
        let (pixel, position) = base.at([0.27, 1.0, z]);
        let u = (0.125 + (position[2] + 1.0) * 0.25) as f32;
        let [r, g, b] =
            [0.5, 0.3, 0.8].map(|factor| ColorInterpretation::linear_to_srgb_channel(u * factor));
        let expected = [r, g, b, 0.9 * (0.25 + 0.5 * u)].map(|c| (255.0 * c).round() as u8);
        for (actual, expected) in pixel.into_iter().zip(expected) {
            assert!(actual.abs_diff(expected) <= 2, "{pixel:?}");
        }
        let [ao, roughness, metallic, _] = orm.at([0.27, 1.0, z]).0;
        assert_eq!(ao, 153);
        assert!(roughness.abs_diff(77) <= 1);
        assert_eq!(metallic, 102);
    }
}

#[test]
fn external_solid_rebakes_decoded_data_and_rejects_undecoded_images() {
    let mut input = recipe(
        json!({"op": "external_solid", "logical_ref": "stock"}),
        Value::Null,
        Value::Null,
        64,
    );
    input["defs"]["baked"]["source"] = json!("stock");
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(&input).unwrap(), &budget).unwrap();
    let mut imported = build(&json!({
        "schema_version": 1, "defs": {"stock": stock_box()}, "roots": [{"source": "stock"}]
    }))
    .scene;
    let material = imported.meshes[0].primitives[0].material.unwrap();
    let albedo = imported.add_image(Image::new(ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: [128, 64, 255, 160].into(),
    }));
    let texture = imported.add_texture(Texture::new(albedo));
    imported[material]
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let mut resolver = MemoryAssetResolver::new();
    let compile = |resolver: &mut MemoryAssetResolver| {
        compile_recipe(
            &recipe,
            &budget,
            &CompileOptions::default(),
            resolver,
            CsgControl::default(),
        )
    };

    resolver.insert("stock", imported.clone());
    let baked = compile(&mut resolver).unwrap();
    let base = BakedMap::new(&baked.scene, "finished", TextureRole::BaseColor);
    assert_eq!(base.at([0.0, 1.0, 0.0]).0, [128, 64, 255, 160]);

    imported[albedo].data = ImageData::Encoded {
        bytes: base.bytes.into(),
        media_type: Some("image/png".into()),
        uri: None,
    };
    resolver.insert("stock", imported);
    let err = compile(&mut resolver).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert_eq!(err.node.as_deref(), Some("baked"));
    assert!(err.message.contains("decoded pixels"), "{err}");
}

#[test]
fn rejects_invalid_kernel_parameters() {
    let input = recipe(stock_box(), wear(), ao(4), 64);
    for (option, field, value) in [
        ("edge_wear", "dihedral_threshold_deg", json!(180.1)),
        ("edge_wear", "wear_width_m", json!(0)),
        ("edge_wear", "intensity", json!(1.1)),
        ("cavity_ao", "ray_samples", json!(3)),
        ("cavity_ao", "max_distance_m", json!(-1.0)),
    ] {
        let mut invalid = input.clone();
        invalid["defs"]["baked"][option][field] = value;
        let error = compile(&invalid, &ModelBudget::default(), CsgControl::default()).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe, "{error}");
    }
}

#[test]
fn rejects_material_parameters_outside_the_unit_interval() {
    let input = recipe(stock_box(), wear(), ao(4), 64);
    for (option, field, value) in [
        ("edge_wear", "wear_color", json!([0.5, -0.1, 0.5])),
        ("edge_wear", "wear_color", json!([0.5, 0.5, 1.1])),
        ("edge_wear", "wear_roughness", json!(-0.1)),
        ("edge_wear", "wear_metallic", json!(1.1)),
        ("cavity_ao", "ao_darkening", json!(1.1)),
        ("cavity_ao", "ao_roughness_boost", json!(-0.1)),
    ] {
        let mut invalid = input.clone();
        invalid["defs"]["baked"][option][field] = value;
        let error =
            compile(&invalid, &ModelBudget::default(), CsgControl::default()).expect_err(field);
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe, "{error}");
        assert!(error.message.contains(field), "{error}");
    }
}

#[test]
fn actual_ao_ray_work_obeys_the_recipe_budget() {
    let input = recipe(stock_box(), Value::Null, ao(32), 128);
    let mut fewer_rays = input.clone();
    fewer_rays["defs"]["baked"]["cavity_ao"]["ray_samples"] = json!(4);

    let budget = ModelBudget {
        max_triangles: 7_000,
        ..ModelBudget::default()
    };
    compile(&fewer_rays, &budget, CsgControl::default()).unwrap();
    let error = compile(&input, &budget, CsgControl::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(error.message.contains("work steps"), "{error}");
}

#[test]
fn cancelled_bake_returns_a_structured_error() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let input = recipe(stock_box(), wear(), ao(32), 128);
    let error = compile(
        &input,
        &ModelBudget::default(),
        CsgControl {
            cancel: Some(&cancel),
            deadline: None,
        },
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::Cancelled);
}

fn primitive<'a>(scene: &'a Scene, name: &str) -> &'a Primitive {
    let node = scene
        .nodes
        .iter()
        .find(|node| node.name.as_deref() == Some(name))
        .unwrap();
    let [instance] = node.mesh_instances.as_slice() else {
        panic!("expected one instance on {name}");
    };
    let [primitive] = scene[scene[*instance].mesh].primitives.as_slice() else {
        panic!("expected one material on {name}");
    };
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    primitive
}

fn cap_diagonal(primitive: &Primitive) -> [Vec3D; 2] {
    let caps: Vec<_> = (0..primitive.corner_count())
        .step_by(3)
        .map(|i| positions(primitive, [i, i + 1, i + 2]))
        .filter(|points| points.iter().all(|p| p[1] == 1.0))
        .collect();
    let [a, b] = caps.as_slice() else {
        panic!("expected two top triangles")
    };
    let mut diagonal: [Vec3D; 2] = a
        .iter()
        .copied()
        .filter(|p| b.contains(p))
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    diagonal.sort_by(|a, b| a[0].total_cmp(&b[0]));
    diagonal
}

fn image(scene: &Scene, material: &Material, role: TextureRole) -> baozi_core::ImageId {
    scene[material.binding(role).unwrap().texture].image
}

fn positions(primitive: &Primitive, corners: [usize; 3]) -> [Vec3D; 3] {
    corners.map(|corner| primitive.positions.get_f64(primitive.vertex_index(corner)))
}

struct BakedMap<'a> {
    bytes: &'a [u8],
    primitive: &'a Primitive,
    flip_v: bool,
    size: [usize; 2],
    channels: usize,
    scanlines: Vec<u8>,
}

impl<'a> BakedMap<'a> {
    fn orm(scene: &'a Scene, name: &str) -> Self {
        Self::new(scene, name, TextureRole::MetallicRoughness)
    }

    fn new(scene: &'a Scene, name: &str, role: TextureRole) -> Self {
        Self::for_primitive(scene, primitive(scene, name), role)
    }

    fn for_primitive(scene: &'a Scene, primitive: &'a Primitive, role: TextureRole) -> Self {
        let image = image(scene, &scene[primitive.material.unwrap()], role);
        let ImageData::Encoded {
            bytes, media_type, ..
        } = &scene[image].data
        else {
            panic!("expected an encoded atlas image");
        };
        assert_eq!(media_type.as_deref(), Some("image/png"));
        let (size, channels, scanlines) = stored_png(bytes);
        Self {
            bytes,
            primitive,
            size,
            channels,
            scanlines,
            flip_v: scene.space.uv_origin == Some(UvOrigin::BottomLeft),
        }
    }

    fn corner_uv(&self, corner: usize) -> [f64; 2] {
        let uv = &self.primitive.texcoords[0];
        let TexcoordValues::Vec2(values) = &uv.values else {
            panic!("expected UV0")
        };
        let index = match uv.domain {
            AttributeDomain::Vertex => self.primitive.vertex_index(corner),
            AttributeDomain::Corner => corner,
            _ => panic!("expected vertex or corner UVs"),
        };
        let [u, v] = values[index].map(f64::from);
        [u, if self.flip_v { 1.0 - v } else { v }]
    }

    fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let row_stride = self.size[0] * self.channels + 1;
        assert_eq!(self.scanlines[y * row_stride], 0);
        let start = y * row_stride + 1 + x * self.channels;
        self.scanlines[start..start + 4].try_into().unwrap()
    }

    fn at(&self, point: Vec3D) -> ([u8; 4], Vec3D) {
        let primitive = self.primitive;
        for i in (0..primitive.corner_count()).step_by(3) {
            let corners = [i, i + 1, i + 2];
            let pos = positions(primitive, corners);
            let weights = barycentric(pos, point);
            if (dot(
                sub(point, pos[0]),
                cross(sub(pos[1], pos[0]), sub(pos[2], pos[0])),
            ))
            .abs()
                > 1e-8
                || weights.iter().any(|weight| *weight < -1e-8)
            {
                continue;
            }
            let uv = corners.map(|corner| {
                let [u, v] = self.corner_uv(corner);
                [u, v, 0.0]
            });
            let target = blend(uv, weights);
            let [w, h] = self.size;
            let [x, y] = [target[0] * w as f64, target[1] * h as f64].map(|v| v.floor() as usize);
            assert!(x < w && y < h, "sample outside the atlas");
            let center = [
                (x as f64 + 0.5) / w as f64,
                (y as f64 + 0.5) / h as f64,
                0.0,
            ];
            return (self.pixel(x, y), blend(pos, barycentric(uv, center)));
        }
        panic!("no triangle covers {point:?}");
    }
}

fn barycentric([a, b, c]: [Vec3D; 3], p: Vec3D) -> Vec3D {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let n = cross(ab, ac);
    assert!(length(n) > 0.0);
    let inverse = 1.0 / dot(n, n);
    let v = dot(cross(sub(p, a), ac), n) * inverse;
    let w = dot(cross(ab, sub(p, a)), n) * inverse;
    [1.0 - v - w, v, w]
}

fn blend(vertices: [Vec3D; 3], weights: Vec3D) -> Vec3D {
    std::array::from_fn(|axis| dot(vertices.map(|v| v[axis]), weights))
}

// The model encoder writes unfiltered scanlines in stored DEFLATE blocks.
fn stored_png(bytes: &[u8]) -> ([usize; 2], usize, Vec<u8>) {
    let mut chunks = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n").unwrap();
    let (header, next) = png_chunk(chunks, b"IHDR");
    chunks = next;
    let w = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
    let h = u32::from_be_bytes(header[4..8].try_into().unwrap()) as usize;
    let channels = match &header[8..] {
        [8, 2, 0, 0, 0] => 3,
        [8, 6, 0, 0, 0] => 4,
        _ => panic!("expected RGB or RGBA PNG"),
    };
    let (payload, next) = png_chunk(chunks, b"IDAT");
    assert!(png_chunk(next, b"IEND").1.is_empty());
    let mut blocks = &payload[2..payload.len() - 4];
    let mut scanlines = Vec::new();
    loop {
        let final_flag = blocks[0];
        assert!(final_flag <= 1);
        let len = u16::from_le_bytes(blocks[1..3].try_into().unwrap());
        assert_eq!(len, !u16::from_le_bytes(blocks[3..5].try_into().unwrap()));
        let end = 5 + usize::from(len);
        scanlines.extend_from_slice(&blocks[5..end]);
        blocks = &blocks[end..];
        if final_flag == 1 {
            break;
        }
    }
    assert!(blocks.is_empty());
    assert_eq!(scanlines.len(), h * (w * channels + 1));
    ([w, h], channels, scanlines)
}

fn png_chunk<'a>(bytes: &'a [u8], tag: &[u8; 4]) -> (&'a [u8], &'a [u8]) {
    let len = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
    assert_eq!(&bytes[4..8], tag);
    (&bytes[8..8 + len], &bytes[12 + len..])
}
