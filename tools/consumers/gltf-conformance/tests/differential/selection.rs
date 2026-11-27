use baozi_core::{MeshId, TexcoordValues};
use baozi_format_gltf::{GltfOptions, GltfSceneSelection};
use baozi_gltf_conformance_consumer::importer;
use baozi_import::{AssetPath, ImportMode, ImportReport};
use gltf::mesh::util::{ReadColors, ReadTexCoords};

use super::{assert_float_rows, assert_normalized, glb, read_files};

const SOURCE: &str = "models/selected.gltf";
const GLB_SOURCE: &str = "models/selected.glb";
const SELECTED: &str = "models/selected.bin";
const OTHER: &str = "models/other.bin";
const OTHER_POSITIONS: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

#[test]
fn sparse_interleaved_geometry_matches_in_glb_data_uri_and_sidecar() {
    let importer = importer().unwrap().with_mode(ImportMode::Strict);
    let bin_json = DOCUMENT.replacen(r#""uri": "selected.bin", "#, "", 1);
    let bytes = glb(&bin_json, BIN);
    let reference = gltf::Gltf::from_slice(&bytes).unwrap();
    let blob = reference.blob.as_deref().unwrap();
    assert_eq!(blob.len(), 92);
    assert_eq!(&blob[..89], BIN);
    assert_eq!(&blob[89..], &[0; 3]);
    let report = importer.read_bytes(GLB_SOURCE, &bytes).unwrap();
    assert_loaded_assets(&report, &[GLB_SOURCE]);
    assert_default_geometry(&report, &reference, &blob[..89]);

    let document = DOCUMENT.replacen("selected.bin", DATA_URI, 1);
    let reference = gltf::Gltf::from_slice(document.as_bytes()).unwrap();
    let report = importer.read_bytes(SOURCE, document.as_bytes()).unwrap();
    assert_loaded_assets(&report, &[SOURCE]);
    assert_default_geometry(&report, &reference, BIN);

    // The sidecar for scene zero is absent from this import's asset namespace.
    let reference = gltf::Gltf::from_slice(DOCUMENT.as_bytes()).unwrap();
    let report = read_files(
        &importer,
        SOURCE,
        &[(SOURCE, DOCUMENT.as_bytes()), (SELECTED, BIN)],
    );
    assert_loaded_assets(&report, &[SOURCE, SELECTED]);
    assert_default_geometry(&report, &reference, BIN);
}

#[test]
fn sparse_position_without_base_view_matches_implicit_zero_rows() {
    let document = r#"{
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"mode": 0, "attributes": {"POSITION": 0}}]}],
        "buffers": [{"byteLength": 28}],
        "bufferViews": [
            {"buffer": 0, "byteLength": 2},
            {"buffer": 0, "byteOffset": 4, "byteLength": 24}
        ],
        "accessors": [{
            "componentType": 5126, "count": 5, "type": "VEC3",
            "min": [0, 0, -2.5], "max": [3, 1.25, 6.5],
            "sparse": {"count": 2, "indices": {"bufferView": 0, "componentType": 5121},
                "values": {"bufferView": 1}}
        }]
    }"#;
    let mut binary = vec![1, 3, 0, 0];
    binary.extend(
        [[-0.0, 1.25, -2.5], [3.0, -0.0, 6.5]]
            .into_iter()
            .flatten()
            .flat_map(f32::to_le_bytes),
    );
    let bytes = glb(document, &binary);
    let reference = gltf::Gltf::from_slice(&bytes).unwrap();
    let source_mesh = reference.meshes().next().unwrap();
    let source = source_mesh.primitives().next().unwrap();
    let accessor = source.get(&gltf::Semantic::Positions).unwrap();
    assert!(accessor.view().is_none());
    let reader = source.reader(|buffer| {
        assert_eq!(buffer.index(), 0);
        reference.blob.as_deref()
    });

    let report = importer()
        .unwrap()
        .with_mode(ImportMode::Strict)
        .read_bytes("zero-base.glb", &bytes)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let positions = report.scene.meshes[0].primitives[0]
        .positions
        .as_f32()
        .unwrap();
    assert_float_rows(positions, reader.read_positions().unwrap());
    assert_float_rows(
        positions,
        [
            [0.0; 3],
            [-0.0, 1.25, -2.5],
            [0.0; 3],
            [3.0, -0.0, 6.5],
            [0.0; 3],
        ],
    );
}

#[test]
fn explicit_scene_loads_only_its_sidecar_and_remaps_its_mesh() {
    let binary: Vec<_> = OTHER_POSITIONS
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    let importer = importer()
        .unwrap()
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions {
            scene_selection: GltfSceneSelection::Index(0),
            ..Default::default()
        });
    let report = read_files(
        &importer,
        SOURCE,
        &[(SOURCE, DOCUMENT.as_bytes()), (OTHER, &binary)],
    );
    assert_loaded_assets(&report, &[SOURCE, OTHER]);
    assert!(report.diagnostics.is_empty());

    let reference = gltf::Gltf::from_slice(DOCUMENT.as_bytes()).unwrap();
    let source = reference.scenes().next().unwrap();
    assert_eq!(report.scene.name.as_deref(), Some("Other"));
    assert_eq!(report.scene.name.as_deref(), source.name());
    let source_mesh = source.nodes().next().unwrap().mesh().unwrap();
    assert_eq!(source_mesh.index(), 1);
    let primitive = source_mesh.primitives().next().unwrap();
    let reader = primitive.reader(|buffer| (buffer.index() == 1).then_some(binary.as_slice()));

    assert_eq!(report.scene.meshes.len(), 1);
    assert_eq!(report.scene.mesh_instances.len(), 1);
    assert_eq!(report.scene.mesh_instances[0].mesh, MeshId(0));
    let mesh = &report.scene[MeshId(0)];
    assert_eq!(mesh.name.as_deref(), source_mesh.name());
    let positions = mesh.primitives[0].positions.as_f32().unwrap();
    assert_float_rows(positions, OTHER_POSITIONS);
    assert_float_rows(positions, reader.read_positions().unwrap());
}

fn assert_loaded_assets(report: &ImportReport, expected: &[&str]) {
    let loaded: Vec<_> = report.loaded_assets.iter().map(AssetPath::as_str).collect();
    assert_eq!(loaded.as_slice(), expected);
}

fn assert_default_geometry(report: &ImportReport, reference: &gltf::Gltf, binary: &[u8]) {
    assert_eq!(report.format.id, "gltf");
    assert!(report.diagnostics.is_empty());
    let source = reference.default_scene().unwrap();
    assert_eq!(source.index(), 1);
    assert_eq!(report.scene.name.as_deref(), Some("Chosen"));
    assert_eq!(report.scene.name.as_deref(), source.name());
    let source_mesh = source.nodes().next().unwrap().mesh().unwrap();
    let primitive = source_mesh.primitives().next().unwrap();
    let reader = primitive.reader(|buffer| (buffer.index() == 0).then_some(binary));

    assert_eq!(report.scene.nodes.len(), 2);
    assert_eq!(report.scene.mesh_instances.len(), 2);
    assert!(
        report
            .scene
            .mesh_instances
            .iter()
            .all(|instance| instance.mesh == MeshId(0))
    );
    assert_eq!(report.scene.meshes.len(), 1);
    let mesh = &report.scene[MeshId(0)];
    assert_eq!(mesh.name.as_deref(), source_mesh.name());
    assert_eq!(mesh.primitives.len(), 1);
    let primitive = &mesh.primitives[0];
    let positions = primitive.positions.as_f32().unwrap();
    // The sparse overlay replaces only vertex one. Vertex zero retains its signed zero.
    assert_float_rows(
        positions,
        [[-0.0, 1.25, -2.5], [-3.0, 4.0, 5.0], [-7.25, 8.5, 9.75]],
    );
    assert_float_rows(positions, reader.read_positions().unwrap());
    let indices = primitive.indices.as_deref().unwrap();
    assert_eq!(indices, [2, 0, 1]);
    let source_indices: Vec<_> = reader.read_indices().unwrap().into_u32().collect();
    assert_eq!(indices, source_indices.as_slice());

    let ReadColors::RgbaU8(colors) = reader.read_colors(0).unwrap() else {
        panic!("expected U8 colors");
    };
    let colors: Vec<_> = colors.map(|row| row.map(u16::from)).collect();
    assert_eq!(
        colors,
        [[0, 64, 128, 255], [255, 0, 127, 255], [3, 200, 17, 255]]
    );
    assert_normalized(&primitive.colors[0].values, &colors, 255);

    let ReadTexCoords::U8(uvs) = reader.read_tex_coords(0).unwrap() else {
        panic!("expected U8 texture coordinates");
    };
    let uvs: Vec<_> = uvs.map(|row| row.map(u16::from)).collect();
    assert_eq!(uvs, [[0, 255], [64, 128], [255, 0]]);
    let TexcoordValues::Vec2(uv_values) = &primitive.texcoords[0].values else {
        panic!("expected two-component texture coordinates");
    };
    assert_normalized(uv_values, &uvs, 255);
}

// Eight prefix bytes, interleaved POSITION/COLOR, indices, a sparse patch, strided UVs, and a tail.
const BIN: &[u8] = &[
    0xa5, 0xa5, 0xa5, 0xa5, 0xa5, 0xa5, 0xa5, 0xa5, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0xa0, 0x3f,
    0x00, 0x00, 0x20, 0xc0, 0x00, 0x40, 0x80, 0xff, 0x00, 0x00, 0xf0, 0x41, 0x00, 0x00, 0xa0, 0xc1,
    0x00, 0x00, 0x20, 0x41, 0xff, 0x00, 0x7f, 0xff, 0x00, 0x00, 0xe8, 0xc0, 0x00, 0x00, 0x08, 0x41,
    0x00, 0x00, 0x1c, 0x41, 0x03, 0xc8, 0x11, 0xff, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x40, 0xc0, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00, 0xff, 0x00, 0x00,
    0x40, 0x80, 0x00, 0x00, 0xff, 0x00, 0x00, 0x00, 0x5a,
];

const DATA_URI: &str = concat!(
    "data:application/octet-stream;base64,",
    "paWlpaWlpaUAAACAAACgPwAAIMAAQID/AADwQQAAoMEAACBB/wB//wAA6MAAAAhBAAAcQQPIEf8CAAAAAQABAAAAQMAAAIBAAACgQAD/AABAgAAA/wAAAFo=",
);

const DOCUMENT: &str = r#"{
    "asset": {"version": "2.0"},
    "buffers": [{"uri": "selected.bin", "byteLength": 89}, {"uri": "other.bin", "byteLength": 36}],
    "bufferViews": [
        {"buffer": 0, "byteOffset": 8, "byteLength": 48, "byteStride": 16, "target": 34962},
        {"buffer": 0, "byteOffset": 56, "byteLength": 6, "target": 34963},
        {"buffer": 0, "byteOffset": 62, "byteLength": 1},
        {"buffer": 0, "byteOffset": 64, "byteLength": 12},
        {"buffer": 0, "byteOffset": 76, "byteLength": 12, "byteStride": 4, "target": 34962},
        {"buffer": 1, "byteLength": 36, "target": 34962}
    ],
    "accessors": [
        {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [-7.25, 1.25, -2.5], "max": [0, 8.5, 9.75],
            "sparse": {"count": 1, "indices": {"bufferView": 2, "componentType": 5121},
                "values": {"bufferView": 3}}},
        {"bufferView": 0, "byteOffset": 12, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC4"},
        {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"},
        {"bufferView": 4, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC2"},
        {"bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}
    ],
    "meshes": [
        {"name": "Selected mesh", "primitives": [
            {"attributes": {"POSITION": 0, "COLOR_0": 1, "TEXCOORD_0": 3}, "indices": 2}
        ]},
        {"name": "Other mesh", "primitives": [{"attributes": {"POSITION": 4}}]}
    ],
    "nodes": [{"mesh": 0}, {"mesh": 0, "translation": [2, 0, 0]}, {"mesh": 1}],
    "scenes": [{"name": "Other", "nodes": [2]}, {"name": "Chosen", "nodes": [0, 1]}],
    "scene": 1
}"#;
