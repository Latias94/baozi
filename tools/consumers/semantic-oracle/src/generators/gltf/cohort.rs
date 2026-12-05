//! Procedural reference assets shared by downstream exporter tests.

use baozi::{ImportMode, Importer, Scene};
use baozi_core::{AlphaMode, ColorInterpretation, ImageData, TextureRole};
use serde_json::json;

use crate::{
    AnimationProbeTruth, CornerTruth, InstanceGroundTruth, OrientedFaceTruth, SemanticGroundTruth,
    SkinnedVertexTruth,
};

use super::{
    BASIS_POINTS, MaterialSpec, check_materials, corner,
    document::{ARRAY_BUFFER, Asset, BufferBuilder, Layout, U16, Vertex, translation_clip},
};

const QUAD_TRIANGLES: [[usize; 3]; 2] = [[0, 1, 2], [0, 2, 3]];
const CUBE_POINTS: [[f32; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [1.0, 0.0, 1.0],
    [1.0, 1.0, 1.0],
    [0.0, 1.0, 1.0],
];
const CUBE_FACES: [[usize; 4]; 6] = [
    [4, 5, 6, 7],
    [1, 0, 3, 2],
    [0, 4, 7, 3],
    [5, 1, 2, 6],
    [0, 1, 5, 4],
    [7, 6, 2, 3],
];
const CUBE_NORMALS: [[f32; 3]; 6] = [
    [0., 0., 1.],
    [0., 0., -1.],
    [-1., 0., 0.],
    [1., 0., 0.],
    [0., -1., 0.],
    [0., 1., 0.],
];
const TILE_COLORS: [[u8; 4]; 4] = [
    [241, 41, 67, 255],
    [32, 210, 87, 200],
    [55, 79, 236, 128],
    [238, 163, 25, 72],
];
const VERTEX_COLORS: [[u8; 4]; 4] = [
    [210, 88, 56, 255],
    [39, 214, 103, 249],
    [51, 76, 231, 222],
    [237, 178, 49, 189],
];
const TILE_UV: [[u8; 2]; 4] = [[19, 193], [228, 222], [210, 33], [45, 54]];
const SECOND_UV: [[u16; 2]; 4] = [[4071, 43759], [27819, 42424], [33021, 7191], [13507, 9812]];
const CUBE_MATERIAL: MaterialSpec = MaterialSpec::new(
    "Asymmetric albedo",
    [0.875, 0.75, 0.625, 1.0],
    0.375,
    0.625,
    AlphaMode::Opaque,
    false,
);
const SKIN_MATERIAL: MaterialSpec = MaterialSpec::new(
    "Bend surface",
    [0.5, 0.75, 0.875, 1.0],
    0.125,
    0.75,
    AlphaMode::Opaque,
    false,
);
const SKIN_POINTS: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
];
const MESH_NODE: &str = "SkinMesh";
const ROOT_JOINT: &str = "RootJoint";
const TIP_JOINT: &str = "TipJoint";

pub(crate) fn textured_cohort_scene() -> Scene {
    let vertices: Vec<_> = CUBE_FACES
        .iter()
        .flat_map(|face| {
            face.iter().enumerate().map(|(index, &point)| Vertex {
                position: CUBE_POINTS[point],
                uv0: TILE_UV[index],
                uv1: SECOND_UV[index],
                color8: VERTEX_COLORS[index],
                color16: VERTEX_COLORS[index].map(|value| u16::from(value) * 257),
            })
        })
        .collect();
    let normals: Vec<_> = CUBE_NORMALS
        .into_iter()
        .flat_map(|normal| [normal; 4])
        .collect();
    let triangles: Vec<_> = (0..CUBE_FACES.len())
        .flat_map(|face| QUAD_TRIANGLES.map(|triangle| triangle.map(|corner| 4 * face + corner)))
        .collect();
    let mut buffer = BufferBuilder::default();
    let mut attributes = buffer
        .interleaved_vertices(&vertices, false)
        .attributes(false);
    attributes["NORMAL"] = json!(buffer.floats(&normals, "VEC3", Some(ARRAY_BUFFER)));
    let indices = triangle_indices(&mut buffer, &triangles);
    let texture = asymmetric_png();
    let image_view = buffer.view(texture.iter().copied());
    let mut material = CUBE_MATERIAL.gltf_material();
    material["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": 0, "texCoord": 0});
    let asset = buffer.finish(json!({
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"name": "TexturedCube", "mesh": 0}],
        "meshes": [{"name": "Asymmetric cube", "primitives": [{"attributes": attributes, "indices": indices, "material": 0}]}],
        "materials": [material], "textures": [{"source": 0}],
        "images": [{"name": "Asymmetric tile", "bufferView": image_view, "mimeType": "image/png"}],
    }));
    let scene = import_cohort(&asset);
    let mut paint = CUBE_MATERIAL.truth();
    paint.texture_slots.push((TextureRole::BaseColor, 0));
    let faces = triangles
        .into_iter()
        .map(|triangle| OrientedFaceTruth {
            corners: triangle
                .map(|index| {
                    let vertex = vertices[index];
                    CornerTruth {
                        normal: Some(normals[index].map(f64::from)),
                        ..corner(vertex, vertex.position.map(f64::from), false)
                    }
                })
                .into(),
            material: Some(paint.clone()),
        })
        .collect();
    let truth = SemanticGroundTruth::new(vec![InstanceGroundTruth::from_faces(faces)]);
    assert_eq!(truth.instances[0].signed_volume_m3, Some(1.0));
    truth.verify(&scene).expect("textured cube semantics");
    check_materials(&scene, &[CUBE_MATERIAL]);
    assert_eq!(scene.textures.len(), 1);
    assert_eq!(scene.images.len(), 1);
    let binding = scene.materials[0].binding(TextureRole::BaseColor).unwrap();
    assert_eq!(binding.uv_set, 0);
    assert_eq!(binding.color_interpretation, ColorInterpretation::SrgbColor);
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &scene[scene[binding.texture].image].data
    else {
        panic!("missing authored albedo payload");
    };
    assert_eq!(bytes.as_ref(), texture);
    assert_eq!(media_type.as_deref(), Some("image/png"));
    scene
}

pub(crate) fn skinned_cohort_scene() -> (Scene, Vec<AnimationProbeTruth>) {
    let mut buffer = BufferBuilder::default();
    let positions = buffer.floats(&SKIN_POINTS, "VEC3", Some(ARRAY_BUFFER));
    buffer.bounds(positions, &SKIN_POINTS);
    let normals = buffer.floats(&[[0.0, 0.0, 1.0]; 4], "VEC3", Some(ARRAY_BUFFER));
    let joints = buffer.joints(&[[0; 4], [0; 4], [1, 0, 0, 0], [1, 0, 0, 0]]);
    let weights = buffer.floats(
        &[
            [1., 0., 0., 0.],
            [1., 0., 0., 0.],
            [0.75, 0.25, 0., 0.],
            [1., 0., 0., 0.],
        ],
        "VEC4",
        Some(ARRAY_BUFFER),
    );
    let indices = triangle_indices(&mut buffer, &QUAD_TRIANGLES);
    let inverse_binds = buffer.floats(
        &[
            [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
            ],
            [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., -1., 0., 1.,
            ],
        ],
        "MAT4",
        None,
    );
    let animation = translation_clip(
        &mut buffer,
        "Two-bone bend",
        [0.0, 2.0],
        [
            (1, "LINEAR", [[0.0; 3], [1.0, 0.0, 0.0]]),
            (2, "LINEAR", [[0.0, 1.0, 0.0], [0.0, 1.0, 2.0]]),
        ],
    );
    let asset = buffer.finish(json!({
        "scene": 0, "scenes": [{"nodes": [0, 1]}],
        "nodes": [
            {"name": MESH_NODE, "mesh": 0, "skin": 0},
            {"name": ROOT_JOINT, "children": [2]},
            {"name": TIP_JOINT, "translation": [0.0, 1.0, 0.0]},
        ],
        "skins": [{"name": "Two-bone rig", "joints": [1, 2], "skeleton": 1, "inverseBindMatrices": inverse_binds}],
        "meshes": [{"name": "Skinned quad", "primitives": [{
            "attributes": {"POSITION": positions, "NORMAL": normals, "JOINTS_0": joints, "WEIGHTS_0": weights},
            "indices": indices, "material": 0,
        }]}],
        "materials": [SKIN_MATERIAL.gltf_material()], "animations": [animation],
    }));
    let scene = import_cohort(&asset);
    let faces = QUAD_TRIANGLES
        .into_iter()
        .map(|triangle| OrientedFaceTruth {
            corners: triangle
                .map(|index| CornerTruth {
                    position_m: SKIN_POINTS[index].map(f64::from),
                    normal: Some([0.0, 0.0, 1.0]),
                    ..CornerTruth::default()
                })
                .into(),
            material: Some(SKIN_MATERIAL.truth()),
        })
        .collect();
    let mut truth = SemanticGroundTruth::new(vec![InstanceGroundTruth::from_faces(faces)]);
    for time in [0.0, 1.0, 2.0] {
        let root_x = time / 2.0;
        let tip_z = time;
        truth.animation_probes.extend([
            probe(time, ROOT_JOINT, [root_x, 0.0, 0.0], None),
            probe(time, TIP_JOINT, [root_x, 1.0, tip_z], None),
            probe(
                time,
                MESH_NODE,
                [0.0; 3],
                Some(SkinnedVertexTruth {
                    primitive_index: 0,
                    local_position_m: [1.0, 1.0, 0.0],
                    world_position_m: [1.0 + root_x, 1.0, 0.75 * tip_z],
                }),
            ),
        ]);
    }
    assert_eq!(scene.skins.len(), 1);
    assert_eq!(scene.skins[0].joints.len(), 2);
    truth
        .verify(&scene)
        .expect("two-bone skin and animation semantics");
    (scene, truth.animation_probes)
}

fn probe(
    time_seconds: f64,
    node: &str,
    translation: [f64; 3],
    skinned_vertex: Option<SkinnedVertexTruth>,
) -> AnimationProbeTruth {
    AnimationProbeTruth {
        clip_index: 0,
        time_seconds,
        node_name: node.into(),
        skin_joint: skinned_vertex.is_none(),
        world_from_local: BASIS_POINTS
            .map(|point| std::array::from_fn(|axis| point[axis] + translation[axis])),
        skinned_vertex,
    }
}

fn triangle_indices(buffer: &mut BufferBuilder, triangles: &[[usize; 3]]) -> usize {
    let bytes = triangles
        .iter()
        .flatten()
        .flat_map(|&index| (index as u16).to_le_bytes());
    buffer.indices(bytes, U16, 3 * triangles.len())
}

fn import_cohort(asset: &Asset) -> Scene {
    let glb = asset.encode(Layout::Glb);
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("cohort.glb", &glb)
        .expect("strict glTF cohort import");
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene
}

fn asymmetric_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("asymmetric PNG header");
    writer
        .write_image_data(TILE_COLORS.as_flattened())
        .expect("asymmetric RGBA pixels");
    writer.finish().expect("asymmetric PNG trailer");
    bytes
}
