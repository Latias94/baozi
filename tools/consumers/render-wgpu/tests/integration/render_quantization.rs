use crate::common;

use baozi::scene::{Axis, Light, LightId, LocalAxes, Node, NodeId};
use baozi::{AssetPath, ImportMode, Importer, MemoryAssetIo, Scene};
use baozi_asset_consumer::{Result, evaluate, prepare_for_render};
use baozi_render_wgpu::{CameraInput, RenderSettings, RenderedFrame};
use image::ImageEncoder;
use serde_json::{Value, json};

const PHYSICAL: [[f32; 3]; 3] = [[-0.75, -0.75, 0.0], [0.75, -0.75, 0.0], [0.0, 0.75, 0.0]];
const MORPH_DIRECTION_OFFSET: f32 = 63.0 / 127.0;

struct Witness {
    time: f64,
    shift: [f32; 3],
    normal: [f32; 3],
    rgba: [f32; 4],
}

// Source-space physical controls and independent lit sRGB texture anchors.
const SAMPLES: [Witness; 3] = [
    Witness {
        time: 0.0,
        shift: [0.0; 3],
        normal: [0.0, 0.0, 1.0],
        rgba: [0.069_145_21, 0.018_849_89, 0.164_257_62, 1.0],
    },
    Witness {
        time: 1.0,
        shift: [0.125, 0.0625, 0.125],
        normal: [0.0, -0.240_736_99, 0.970_590_4],
        rgba: [0.067_175_75, 0.018_382_12, 0.159_448_33, 1.0],
    },
    Witness {
        time: 2.0,
        shift: [0.25, 0.125, 0.25],
        normal: [0.0, -0.444_389_85, 0.895_833_5],
        rgba: [0.062_181_4, 0.017_195_9, 0.147_252_53, 1.0],
    },
];

fn append_view(binary: &mut Vec<u8>, views: &mut Vec<Value>, bytes: &[u8], stride: usize) -> usize {
    while !binary.len().is_multiple_of(4) {
        binary.push(0xa5);
    }
    let mut view = json!({"buffer": 0, "byteOffset": binary.len(), "byteLength": bytes.len()});
    if stride != 0 {
        view["byteStride"] = json!(stride);
    }
    let index = views.len();
    views.push(view);
    binary.extend_from_slice(bytes);
    index
}

fn float_bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn scene(quantized: bool, skinned: bool) -> Result<Scene> {
    let mut binary = Vec::new();
    let mut views = Vec::new();
    let mut vertices = Vec::new();
    if quantized {
        for position in [[10_i16, -6, 4], [34, -6, 4], [22, 18, 4]] {
            vertices.extend(position.into_iter().flat_map(i16::to_le_bytes));
            // Interleaved I16 position, padded I8 normal, I8 tangent and signed I16 UV1.
            vertices.extend_from_slice(&[0xa5, 0xa5, 0, 0, 127, 0xa5, 127, 0, 0, 128]);
            vertices.extend_from_slice(&(-3_i16).to_le_bytes());
            vertices.extend_from_slice(&5_i16.to_le_bytes());
        }
    } else {
        for position in [[-0.75, -0.75, 0.0], [0.75, -0.75, 0.0], [0.0, 0.75, 0.0]] {
            vertices.extend(float_bytes(&[
                position[0],
                position[1],
                position[2],
                0.0,
                0.0,
                1.0,
                1.0,
                0.0,
                0.0,
                -1.0,
                0.75,
                0.25,
            ]));
        }
    }
    append_view(
        &mut binary,
        &mut views,
        &vertices,
        if quantized { 20 } else { 48 },
    );
    let mut accessors = vec![
        json!({"bufferView": 0, "componentType": if quantized {5122} else {5126},
            "count": 3, "type": "VEC3",
            "min": if quantized {json!([10,-6,4])} else {json!([-0.75,-0.75,0])},
            "max": if quantized {json!([34,18,4])} else {json!([0.75,0.75,0])}}),
        json!({"bufferView": 0, "byteOffset": if quantized {8} else {12},
            "componentType": if quantized {5120} else {5126}, "normalized": quantized,
            "count": 3, "type": "VEC3"}),
        json!({"bufferView": 0, "byteOffset": if quantized {12} else {24},
            "componentType": if quantized {5120} else {5126}, "normalized": quantized,
            "count": 3, "type": "VEC4"}),
        json!({"bufferView": 0, "byteOffset": if quantized {16} else {40},
            "componentType": if quantized {5122} else {5126}, "count": 3, "type": "VEC2"}),
    ];
    let mut document = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {
            "POSITION": 0, "NORMAL": 1, "TANGENT": 2, "TEXCOORD_1": 3}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorFactor": [1,1,1,1],
            "metallicFactor": 0, "roughnessFactor": 1,
            "baseColorTexture": {"index": 0, "texCoord": 1}}}],
        "textures": [{"source": 0, "sampler": 0}], "images": [{"uri": "quadrants.png"}],
        "samplers": [{"magFilter": 9728, "minFilter": 9728, "wrapS": 10497, "wrapT": 10497}]
    });
    if quantized {
        document["extensionsUsed"] = json!(["KHR_mesh_quantization", "KHR_texture_transform"]);
        document["extensionsRequired"] = document["extensionsUsed"].clone();
        document["nodes"][0]["translation"] = json!([-1.375, -0.375, -0.25]);
        document["nodes"][0]["scale"] = json!([0.0625, 0.0625, 0.0625]);
        document["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] =
            json!({"KHR_texture_transform": {"offset": [1.125,-0.375], "scale": [0.125,0.125]}});
    }
    if skinned {
        // Bound meshes use D in the inverse bind, with a distinct nonidentity mesh M.
        document["scenes"][0]["nodes"] = json!([0, 1]);
        document["nodes"] = json!([
            {"mesh": 0, "skin": 0, "translation": [0.25,-0.125,0.5], "scale": [2,1,0.5]},
            {"name": "animated-joint"}
        ]);
        let mut influences = Vec::new();
        for _ in 0..3 {
            influences.extend_from_slice(&[0; 4]);
            influences.extend(float_bytes(&[1.0, 0.0, 0.0, 0.0]));
        }
        let view = append_view(&mut binary, &mut views, &influences, 20);
        accessors.extend([
            json!({"bufferView": view, "componentType": 5121, "count": 3, "type": "VEC4"}),
            json!({"bufferView": view, "byteOffset": 4, "componentType": 5126, "count": 3, "type": "VEC4"}),
        ]);
        document["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = json!(4);
        document["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] = json!(5);
        let bind = if quantized {
            [
                0.0625, 0.0, 0.0, 0.0, 0.0, 0.0625, 0.0, 0.0, 0.0, 0.0, 0.0625, 0.0, -1.375,
                -0.375, -0.25, 1.0,
            ]
        } else {
            [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ]
        };
        let view = append_view(&mut binary, &mut views, &float_bytes(&bind), 0);
        accessors
            .push(json!({"bufferView": view, "componentType": 5126, "count": 1, "type": "MAT4"}));
        document["skins"] = json!([{"joints": [1], "inverseBindMatrices": 6}]);
        let mut deltas = Vec::new();
        for _ in 0..3 {
            if quantized {
                deltas.extend_from_slice(&[
                    2, 0, 254, 255, 4, 0, 0xa5, 0xa5, 0, 193, 0, 0xa5, 0, 63, 0, 0xa5,
                ]);
            } else {
                deltas.extend(float_bytes(&[
                    0.125,
                    -0.125,
                    0.25,
                    0.0,
                    -MORPH_DIRECTION_OFFSET,
                    0.0,
                    0.0,
                    MORPH_DIRECTION_OFFSET,
                    0.0,
                ]));
            }
        }
        let view = append_view(
            &mut binary,
            &mut views,
            &deltas,
            if quantized { 16 } else { 36 },
        );
        for (offset, component, normalized) in [
            (0, if quantized { 5122 } else { 5126 }, false),
            (
                if quantized { 8 } else { 12 },
                if quantized { 5120 } else { 5126 },
                quantized,
            ),
            (
                if quantized { 12 } else { 24 },
                if quantized { 5120 } else { 5126 },
                quantized,
            ),
        ] {
            let mut accessor = json!({"bufferView": view, "byteOffset": offset,
                "componentType": component, "normalized": normalized, "count": 3, "type": "VEC3"});
            if offset == 0 {
                let bounds = if quantized {
                    json!([2, -2, 4])
                } else {
                    json!([0.125, -0.125, 0.25])
                };
                accessor["min"] = bounds.clone();
                accessor["max"] = bounds;
            }
            accessors.push(accessor);
        }
        document["meshes"][0]["weights"] = json!([0.0]);
        document["meshes"][0]["primitives"][0]["targets"] =
            json!([{"POSITION": 7, "NORMAL": 8, "TANGENT": 9}]);
        for (values, count, shape) in [
            (vec![0.0, 2.0], 2, "SCALAR"),
            (vec![0.0, 1.0], 2, "SCALAR"),
            (vec![0.0, 0.0, 0.0, 0.125, 0.25, 0.0], 2, "VEC3"),
        ] {
            let view = append_view(&mut binary, &mut views, &float_bytes(&values), 0);
            accessors.push(
                json!({"bufferView": view, "componentType": 5126, "count": count, "type": shape}),
            );
        }
        accessors[10]["min"] = json!([0]);
        accessors[10]["max"] = json!([2]);
        document["animations"] = json!([{
            "samplers": [{"input": 10, "output": 11, "interpolation": "LINEAR"},
                         {"input": 10, "output": 12, "interpolation": "LINEAR"}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "weights"}},
                         {"sampler": 1, "target": {"node": 1, "path": "translation"}}]
        }]);
    }
    // glTF attribute sets are contiguous. Keep an independently valued, inactive
    // UV0 control so selecting it accidentally cannot reproduce the UV1 sample.
    let uv0 = accessors.len();
    accessors.push(json!({"componentType": 5126, "count": 3, "type": "VEC2"}));
    document["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(uv0);
    document["buffers"] = json!([{"uri": "mesh.bin", "byteLength": binary.len()}]);
    document["bufferViews"] = json!(views);
    document["accessors"] = json!(accessors);
    let mut io = MemoryAssetIo::new();
    let path = AssetPath::new("scene.gltf")?;
    io.insert(path.clone(), serde_json::to_vec(&document)?);
    io.insert(AssetPath::new("mesh.bin")?, binary);
    // UV0 or an omitted transform selects red. Exactly one transform selects purple.
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        &[
            255, 0, 0, 255, 128, 64, 192, 255, 0, 255, 0, 255, 0, 0, 255, 255,
        ],
        2,
        2,
        image::ExtendedColorType::Rgba8,
    )?;
    io.insert(AssetPath::new("quadrants.png")?, png);
    let mut scene = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &path)?
        .scene;
    prepare_for_render(&mut scene)?;
    Ok(scene)
}

fn render(quantized: bool, skinned: bool, sample: &Witness) -> Result<RenderedFrame> {
    let mut scene = scene(quantized, skinned)?;
    assert_eq!(scene.mesh_instances.len(), 1);
    assert_eq!(scene.mesh_instances[0].skin.is_some(), skinned);
    let clip = skinned.then_some(0);
    let pose = evaluate(&scene, clip, sample.time)?;
    let [draw] = pose.draws.as_slice() else {
        panic!("expected one draw");
    };
    let primitive = &scene[scene[draw.instance].mesh].primitives[draw.primitive];
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
    for (vertex, base) in PHYSICAL.into_iter().enumerate() {
        let world = std::array::from_fn(|lane| base[lane] + sample.shift[lane]);
        common::near(draw.positions[vertex], wgpu_space(world), 0.00001);
        common::near(
            draw.normals.as_ref().unwrap()[vertex],
            wgpu_space(sample.normal),
            0.00001,
        );
    }
    let axes = LocalAxes {
        right: Axis::NegX,
        up: Axis::PosY,
        forward: Axis::PosZ,
    };
    let camera = common::camera(&mut scene, [0.0, 0.0, -2.0], axes, 1.0);
    let light = NodeId(scene.nodes.len().try_into()?);
    scene.nodes.push({
        let mut node = Node::new();
        node.lights = vec![LightId(0)];
        node
    });
    scene.roots.push(light);
    scene.lights.push({
        let mut light = Light::default();
        light.local_axes = axes;
        light.color = [1.0; 3];
        light.intensity = 1.0;
        light
    });
    let frame = common::renderer().render(
        &scene,
        clip,
        sample.time,
        RenderSettings {
            width: 64,
            height: 64,
            camera: CameraInput::Node(camera),
        },
    )?;
    Ok(frame)
}

fn wgpu_space([x, y, z]: [f32; 3]) -> [f32; 3] {
    [-x, y, -z]
}

fn compare_frames(quantized: &RenderedFrame, float: &RenderedFrame, sample: &Witness) {
    for frame in [quantized, float] {
        assert!(frame.draws[0].visible_pixels > 500);
        assert_eq!(frame.draws[0].index_count, 3);
        for y in 29..33 {
            for x in 29..33 {
                common::near(frame.pixel(x, y).unwrap(), sample.rgba, 0.001);
            }
        }
        assert_eq!(frame.pixel(2, 2).unwrap(), [0.0; 4]);
        let edge = if sample.time == 0.0 {
            sample.rgba
        } else {
            [0.0; 4]
        };
        common::near(frame.pixel(12, 50).unwrap(), edge, 0.001);
    }
    assert_eq!(quantized.draw_ids, float.draw_ids);
    for (&left, &right) in quantized.linear_rgba.iter().zip(&float.linear_rgba) {
        common::near(left, right, 0.0005);
    }
}

#[test]
fn quantized_static_uv_and_lighting_match_physical_float() -> Result<()> {
    let sample = &SAMPLES[0];
    compare_frames(
        &render(true, false, sample)?,
        &render(false, false, sample)?,
        sample,
    );
    Ok(())
}

#[test]
fn quantized_skin_and_morph_match_float_at_keys_and_midpoint() -> Result<()> {
    let mut blue = Vec::new();
    for sample in &SAMPLES {
        let quantized = render(true, true, sample)?;
        compare_frames(&quantized, &render(false, true, sample)?, sample);
        blue.push(quantized.pixel(31, 31).unwrap()[2]);
    }
    assert!(blue.windows(2).all(|pair| pair[0] - pair[1] > 0.003));
    Ok(())
}
