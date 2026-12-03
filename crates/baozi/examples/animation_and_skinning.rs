//! Sample skinning, morphs, and inherited visibility, then export a baked static pose.
//! An optional vertex unifier handles inputs that store normals on face corners.

use std::error::Error;

use baozi::eval::{BakeOptions, EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::postprocess::UnifyAndJoinVertices;
use baozi::scene::{AnimationClipId, Primitive};
use baozi::{
    CancellationToken, Exporter, ImportLimits, Importer, PassContext, PostProcessErrorKind, Scene,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn Error>> {
    let token = CancellationToken::new();
    let limits = ImportLimits::for_desktop();
    let importer = Importer::default()
        .with_cancellation(token.clone())
        .with_limits(limits);
    let scene = load(&importer)?;
    let clip = AnimationClipId::new(0);
    let animation = scene
        .animation(clip)
        .ok_or("expected at least one animation clip")?;
    let (instance, draw) = scene
        .mesh_instances_iter()
        .filter(|(_, draw)| !scene[draw.mesh].primitives.is_empty())
        .filter(|(_, draw)| {
            draw.instance_transforms
                .as_ref()
                .is_none_or(|placements| !placements.is_empty())
        })
        .max_by_key(|(_, draw)| draw.skin.is_some())
        .ok_or("expected a placed mesh with at least one primitive")?;

    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let mut palette = Vec::new();
    let mut deformed = EvaluatedPrimitive::default();
    let bake_time = animation.duration.min(f64::from(f32::MAX)) as f32;
    for time in [0.0, f64::from(bake_time)] {
        evaluator.evaluate_clip(&scene, clip, time, &mut pose)?;
        pose.skin_palette_for_instance(&scene, instance, &mut palette)?;
        let weights = pose.morph_weights(instance).unwrap_or_default();
        let visibility =
            scene.compute_effective_visibility_with(|node| pose.local_visibility()[node.index()]);
        evaluator.deform_positions_f64_at(&scene, &pose, instance, 0, 0, &mut deformed)?;
        let visible = visibility[draw.node.index()];
        let joint_origin = palette
            .first()
            .map(|matrix| matrix.transform_point3_f64([0.0; 3]));
        let bounds = extrema(deformed.positions_f64());
        println!("{time:.3}s  visible={visible}  morph weights={weights:?}");
        println!(
            "  first joint origin in mesh space={joint_origin:?}  CPU world bounds={bounds:?}"
        );
    }

    let context = PassContext::new().with_cancellation(token.clone());
    let unify = |primitive: &Primitive, vertices, indices| {
        UnifyAndJoinVertices::unify_primitive(primitive, vertices, indices, &context).map_err(
            |error| match error.kind() {
                PostProcessErrorKind::Cancelled => EvalError::Cancelled,
                PostProcessErrorKind::Allocation(_) => EvalError::Allocation,
                _ => EvalError::InvalidData("could not unify baked vertex frames"),
            },
        )
    };
    let mut options = BakeOptions::default().with_vertex_unifier(&unify);
    options.max_meshes = limits.max_meshes;
    options.max_vertices = limits.max_vertices;
    options.max_indices = limits.max_indices;
    options.cancellation = Some(token.clone());
    let baked = evaluator.bake_clip_with(&scene, clip, bake_time, &options)?;
    let (bytes, report) = Exporter::default()
        .with_cancellation(token)
        .export_to_bytes("baked.glb", &baked)?;
    println!("Baked {bake_time:.3}s into {} GLB bytes", bytes.len());
    for diagnostic in &report.diagnostics {
        eprintln!("{diagnostic}");
    }
    Ok(())
}

fn load(importer: &Importer) -> Result<Scene, Box<dyn Error>> {
    #[cfg(not(target_family = "wasm"))]
    if let Some(path) = std::env::args_os().nth(1) {
        return Ok(importer.read_file(path)?.into_scene());
    }
    let gltf = animated_gltf();
    Ok(importer.read_bytes("wave.gltf", &gltf)?.into_scene())
}

fn extrema(positions: &[[f64; 3]]) -> Option<([f64; 3], [f64; 3])> {
    let (&first, rest) = positions.split_first()?;
    Some(rest.iter().fold((first, first), |(min, max), point| {
        (
            std::array::from_fn(|axis| min[axis].min(point[axis])),
            std::array::from_fn(|axis| max[axis].max(point[axis])),
        )
    }))
}

fn animated_gltf() -> Vec<u8> {
    let mut buffer = GltfBuffer::default();
    let positions = buffer.add(
        json!({"componentType":5126, "count":3, "type":"VEC3", "min":[0,0,0], "max":[1,1,0]}),
        f32_bytes([0., 0., 0., 1., 0., 0., 0., 1., 0.]),
    );
    let joints = buffer.add(
        json!({"componentType":5121, "count":3, "type":"VEC4"}),
        [0; 12],
    );
    let weights = buffer.add(
        json!({"componentType":5126, "count":3, "type":"VEC4"}),
        f32_bytes([1., 0., 0., 0.].repeat(3)),
    );
    let morph = buffer.add(
        json!({"componentType":5126, "count":3, "type":"VEC3", "min":[0,0,0], "max":[0,0,1]}),
        f32_bytes([0., 0., 0., 0., 0., 0., 0., 0., 1.]),
    );
    let times = buffer.add(
        json!({"componentType":5126, "count":2, "type":"SCALAR", "min":[0], "max":[1]}),
        f32_bytes([0., 1.]),
    );
    let joint_translation = buffer.add(
        json!({"componentType":5126, "count":2, "type":"VEC3"}),
        f32_bytes([0., 0., 0., 0.75, 0., 0.]),
    );
    let morph_weights = buffer.add(
        json!({"componentType":5126, "count":2, "type":"SCALAR"}),
        f32_bytes([0., 1.]),
    );
    let visibility = buffer.add(
        json!({"componentType":5121, "count":2, "type":"SCALAR"}),
        [1, 0],
    );
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(&buffer.bytes)
    );
    json!({
        "asset": {"version":"2.0"},
        "extensionsUsed": ["KHR_animation_pointer", "KHR_node_visibility"],
        "scene": 0,
        "scenes": [{"nodes":[0, 2]}],
        "nodes": [
            {"name":"Visibility parent", "children":[1], "extensions":{"KHR_node_visibility":{"visible":true}}},
            {"name":"Skinned triangle", "mesh":0, "skin":0},
            {"name":"Joint"}
        ],
        "skins": [{"joints":[2]}],
        "meshes": [{"weights":[0], "primitives":[{
            "attributes":{"POSITION":positions, "JOINTS_0":joints, "WEIGHTS_0":weights},
            "targets":[{"POSITION":morph}]
        }]}],
        "animations": [{
            "name":"Lift and hide",
            "samplers":[
                {"input":times, "output":joint_translation, "interpolation":"LINEAR"},
                {"input":times, "output":morph_weights, "interpolation":"LINEAR"},
                {"input":times, "output":visibility, "interpolation":"STEP"}
            ],
            "channels":[
                {"sampler":0, "target":{"node":2, "path":"translation"}},
                {"sampler":1, "target":{"node":1, "path":"weights"}},
                {"sampler":2, "target":{"path":"pointer", "extensions":{"KHR_animation_pointer":{
                    "pointer":"/nodes/0/extensions/KHR_node_visibility/visible"
                }}}}
            ]
        }],
        "buffers":[{"uri":uri, "byteLength":buffer.bytes.len()}],
        "bufferViews":buffer.views,
        "accessors":buffer.accessors
    }).to_string().into_bytes()
}

fn f32_bytes(values: impl IntoIterator<Item = f32>) -> impl Iterator<Item = u8> {
    values.into_iter().flat_map(f32::to_le_bytes)
}

#[derive(Default)]
struct GltfBuffer {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl GltfBuffer {
    fn add(&mut self, mut accessor: Value, bytes: impl IntoIterator<Item = u8>) -> usize {
        let offset = self.bytes.len().next_multiple_of(4);
        self.bytes.resize(offset, 0);
        self.bytes.extend(bytes);
        accessor["bufferView"] = json!(self.views.len());
        self.views
            .push(json!({"buffer":0, "byteOffset":offset, "byteLength":self.bytes.len() - offset}));
        let index = self.accessors.len();
        self.accessors.push(accessor);
        index
    }
}
