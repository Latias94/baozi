use baozi_core::SharedBytes;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi_core::{
    ColorChannel, CustomAttribute, ImageData, Mat4, MorphDelta, MorphTargetDeltas, MorphTargetInfo,
    NodeId, Primitive, TexcoordChannel,
};
use baozi_format_gltf::GltfImporter;
use baozi_import::{
    AssetHandle, AssetIo, AssetPath, AssetStream, FormatRegistry, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, ImportReport, Importer, IoError, MemoryAssetIo,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

const VERTICES: usize = 48;
const TEXTURED_POINT_BYTES: u64 = (size_of::<Primitive>()
    + size_of::<TexcoordChannel>()
    + size_of::<[f32; 3]>()
    + size_of::<[f32; 2]>()) as u64;

#[derive(Default)]
struct Bin {
    bytes: Vec<u8>,
    views: Vec<Value>,
}

impl Bin {
    fn view(&mut self, bytes: impl IntoIterator<Item = u8>) -> usize {
        let offset = self.bytes.len().next_multiple_of(4);
        self.bytes.resize(offset, 0);
        self.bytes.extend(bytes);
        let view = self.views.len();
        self.views.push(json!({
            "buffer": 0, "byteOffset": offset, "byteLength": self.bytes.len() - offset
        }));
        view
    }

    fn floats<const N: usize>(&mut self, rows: impl IntoIterator<Item = [f32; N]>) -> usize {
        self.view(rows.into_iter().flatten().flat_map(f32::to_le_bytes))
    }

    fn glb(mut self, mut doc: Value) -> Vec<u8> {
        doc["buffers"] = json!([{"byteLength": self.bytes.len()}]);
        doc["bufferViews"] = json!(self.views);
        let mut json = serde_json::to_vec(&doc).unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        let mut glb = b"glTF\x02\0\0\0".to_vec();
        glb.extend(((28 + json.len() + self.bytes.len()) as u32).to_le_bytes());
        glb.extend((json.len() as u32).to_le_bytes());
        glb.extend(b"JSON");
        glb.extend(json);
        glb.extend((self.bytes.len() as u32).to_le_bytes());
        glb.extend(b"BIN\0");
        glb.extend(self.bytes);
        glb
    }
}

fn positions(bin: &mut Bin, count: usize) -> Value {
    let view = bin.floats((0..count).map(|vertex| [vertex as f32, 0.0, 0.0]));
    json!({
        "bufferView": view, "componentType": 5126, "type": "VEC3", "count": count,
        "min": [0, 0, 0], "max": [count - 1, 0, 0]
    })
}

fn read(
    glb: &[u8],
    max_total_bytes: u64,
    max_image_bytes: u64,
) -> Result<ImportReport, ImportError> {
    limited_importer(max_total_bytes, max_image_bytes).read_bytes("generated.glb", glb)
}

fn limited_importer(max_total_bytes: u64, max_image_bytes: u64) -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats)
        .with_mode(ImportMode::Strict)
        .with_limits(
            ImportLimits::default()
                .with_max_total_bytes(max_total_bytes)
                .with_max_image_bytes(max_image_bytes),
        )
}

fn assert_limit(error: ImportError, resource: &str, maximum: u64, actual: u64) {
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: observed, maximum: limit, actual: used
            } if (*observed, *limit, *used) == (resource, maximum, actual)
        ),
        "expected {resource}: {actual} exceeds {maximum}, got {error}"
    );
}

#[test]
fn geometry_budget_counts_distinct_mesh_allocations_but_not_instances() {
    let mut bin = Bin::default();
    let positions = positions(&mut bin, VERTICES);
    let indices = bin.view(0..VERTICES as u8);
    let normals = bin.floats([[0.0, 0.0, 1.0]; VERTICES]);
    let tangents = bin.floats([[1.0, 0.0, 0.0, 1.0]; VERTICES]);
    let uv = bin.view([[0, 0, 255, 255]; VERTICES].into_iter().flatten());
    let color = bin.view([[255, 128, 0, 255]; VERTICES].into_iter().flatten());
    let labels = bin.view([[0, 1, 2, 3]; VERTICES].into_iter().flatten());
    let primitive = json!({
        "attributes": {
            "POSITION": 0, "NORMAL": 2, "TANGENT": 3, "TEXCOORD_0": 4, "COLOR_0": 5, "_LABEL": 6
        },
        "indices": 1, "mode": 0
    });
    let glb = bin.glb(json!({
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0, 1, 2]}],
        "nodes": [{"mesh": 0}, {"mesh": 1}, {"mesh": 0}],
        "meshes": [
            {"name": "source points", "primitives": [primitive]},
            {"name": "preview points", "primitives": [primitive]}
        ],
        "accessors": [
            positions,
            {"bufferView": indices, "componentType": 5121, "type": "SCALAR", "count": VERTICES},
            {"bufferView": normals, "componentType": 5126, "type": "VEC3", "count": VERTICES},
            {"bufferView": tangents, "componentType": 5126, "type": "VEC4", "count": VERTICES},
            {"bufferView": uv, "componentType": 5123, "type": "VEC2", "count": VERTICES, "normalized": true},
            {"bufferView": color, "componentType": 5121, "type": "VEC4", "count": VERTICES, "normalized": true},
            {"bufferView": labels, "componentType": 5121, "type": "VEC4", "count": VERTICES}
        ]
    }));
    let vertex_and_index = size_of::<(
        [f32; 3],
        u32,
        [f32; 3],
        [f32; 4],
        [f32; 2],
        [f32; 4],
        [u32; 4],
    )>();
    let mesh = size_of::<Primitive>()
        + size_of::<TexcoordChannel>()
        + size_of::<ColorChannel>()
        + size_of::<CustomAttribute>()
        + VERTICES * vertex_and_index;
    let total = glb.len() as u64 + (2 * mesh) as u64;
    let scene = read(&glb, total, u64::MAX).unwrap().scene;
    assert_eq!(scene.meshes.len(), 2);
    assert_eq!(scene.mesh_instances.len(), 3);
    assert_limit(
        read(&glb, total - 1, u64::MAX).unwrap_err(),
        "glTF decoded bytes",
        total - 1,
        total,
    );
}

fn skinned_morph_glb(has_base: bool) -> Vec<u8> {
    let mut bin = Bin::default();
    let positions = positions(&mut bin, VERTICES);
    let joints = bin.view([0; VERTICES * 4]);
    let weights = bin.view([[255, 0, 0, 0]; VERTICES].into_iter().flatten());
    let morph_indices = bin.view([7]);
    let morph_values = bin.floats([[0.0, 0.0, 1.0]]);
    let mut morph = json!({
        "componentType": 5126, "type": "VEC3", "count": VERTICES,
        "min": [0, 0, 0], "max": [0, 0, 1],
        "sparse": {"count": 1, "indices": {"bufferView": morph_indices, "componentType": 5121},
            "values": {"bufferView": morph_values}}
    });
    if has_base {
        morph["bufferView"] = json!(bin.floats([[0.0; 3]; VERTICES]));
    }
    bin.glb(json!({
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [{"mesh": 0, "skin": 0}, {}],
        "skins": [{"joints": [1]}],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2},
            "targets": [{"POSITION": 3}], "mode": 0
        }]}],
        "accessors": [
            positions,
            {"bufferView": joints, "componentType": 5121, "type": "VEC4", "count": VERTICES},
            {"bufferView": weights, "componentType": 5121, "type": "VEC4", "count": VERTICES, "normalized": true},
            morph
        ]
    }))
}

#[test]
fn geometry_budget_counts_csr_and_the_retained_morph_representation() {
    let through_csr = (size_of::<NodeId>()
        + size_of::<Mat4>()
        + size_of::<Primitive>()
        + size_of::<MorphTargetInfo>()
        + size_of::<f32>()
        + VERTICES * size_of::<[f32; 3]>()
        + VERTICES * size_of::<([u32; 4], [f32; 4])>()
        + (VERTICES + 1) * size_of::<u32>()) as u64;
    for has_base in [false, true] {
        let glb = skinned_morph_glb(has_base);
        let morph_bytes = if has_base {
            VERTICES * size_of::<[f32; 3]>()
        } else {
            size_of::<u32>() + size_of::<[f32; 3]>()
        };
        let through_csr = glb.len() as u64 + through_csr;
        let total = through_csr + (size_of::<MorphTargetDeltas>() + morph_bytes) as u64;
        let scene = read(&glb, total, u64::MAX).unwrap().scene;
        let primitive = &scene.meshes[0].primitives[0];
        let rows = primitive.influences.as_ref().unwrap();
        assert_eq!(rows.offsets.len(), VERTICES + 1);
        assert_eq!(
            rows.row(0),
            Some((&[0, 0, 0, 0][..], &[1.0, 0.0, 0.0, 0.0][..]))
        );
        match (&primitive.morph_deltas[0].positions, has_base) {
            (Some(MorphDelta::Sparse { indices, values }), false) => {
                assert_eq!(indices, &[7]);
                assert_eq!(values, &[[0.0, 0.0, 1.0]]);
            }
            (Some(MorphDelta::Dense(values)), true) => {
                assert_eq!(values.len(), VERTICES);
                assert_eq!(values[7], [0.0, 0.0, 1.0]);
            }
            _ => panic!("unexpected morph representation"),
        }
        assert_limit(
            read(&glb, through_csr - 1, u64::MAX).unwrap_err(),
            "glTF decoded bytes",
            through_csr - 1,
            through_csr,
        );
        assert_limit(
            read(&glb, total - 1, u64::MAX).unwrap_err(),
            "glTF decoded bytes",
            total - 1,
            total,
        );
    }
}

#[test]
fn decoded_budget_combines_geometry_skin_and_animation() {
    let vertex_count = 64;
    let decoded = (size_of::<Primitive>()
        + vertex_count * size_of::<[f32; 3]>()
        + size_of::<NodeId>()
        + size_of::<Mat4>()
        + size_of::<f64>()
        + size_of::<[f32; 3]>()) as u64;
    for explicit_binds in [false, true] {
        let mut bin = Bin::default();
        let time = bin.floats([[0.0]]);
        let mut accessors = vec![
            json!({"componentType":5126,"type":"VEC3","count":vertex_count,"min":[0,0,0],"max":[0,0,0]}),
            json!({"bufferView":time,"componentType":5126,"type":"SCALAR","count":1,"min":[0],"max":[0]}),
            json!({"componentType":5126,"type":"VEC3","count":1}),
        ];
        let mut skin = json!({"joints":[2]});
        if explicit_binds {
            let bind = Mat4::IDENTITY.to_cols_array_2d();
            let view = bin.floats([bind, bind].into_iter().flatten());
            skin["inverseBindMatrices"] = json!(accessors.len());
            accessors.push(json!({"bufferView":view,"componentType":5126,"type":"MAT4","count":2}));
        }
        let glb = bin.glb(json!({
            "asset":{"version":"2.0"},
            "scenes":[{"nodes":[0,1,2]}],
            "nodes":[{"mesh":0,"skin":0},{"mesh":0,"skin":0},{}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"mode":0}]}],
            "skins":[skin],
            "accessors":accessors,
            "animations":[{"samplers":[{"input":1,"output":2}],
                "channels":[{"sampler":0,"target":{"node":2,"path":"translation"}}]}]
        }));
        let total = glb.len() as u64 + decoded;
        let scene = read(&glb, total, u64::MAX).unwrap().scene;
        assert_eq!(scene.mesh_instances.len(), 2);
        assert_eq!(scene.skins[0].inverse_bind_matrices, [Mat4::IDENTITY]);
        assert_eq!(scene.animations[0].channels[0].timestamps, [0.0]);
        let Err(error) = read(&glb, total - 1, u64::MAX) else {
            panic!("geometry, skin and animation exceeded the combined budget");
        };
        assert_limit(error, "glTF decoded bytes", total - 1, total);
    }
}

#[test]
fn image_view_cache_counts_distinct_ranges_and_shares_aliases() {
    let tile = STANDARD.decode(TILE_PNG).unwrap();
    let mut bin = Bin::default();
    let positions = positions(&mut bin, 1);
    let uv = bin.floats([[0.0, 0.0]]);
    let first_view = bin.view(tile.iter().copied());
    let alias_view = bin.views.len();
    bin.views.push(bin.views[first_view].clone());
    let second_view = bin.views.len();
    let mut overlapping_view = bin.views[first_view].clone();
    overlapping_view["byteLength"] = json!(tile.len() - 1);
    bin.views.push(overlapping_view);
    let glb = bin.glb(json!({
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0, "mode": 0
        }]}],
        "accessors": [
            positions,
            {"bufferView": uv, "componentType": 5126, "type": "VEC2", "count": 1}
        ],
        "materials": [{
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}},
            "emissiveTexture": {"index": 1}, "occlusionTexture": {"index": 2}
        }],
        "textures": [{"source": 0}, {"source": 1}, {"source": 2}],
        "images": [
            {"bufferView": first_view, "mimeType": "image/png"},
            {"bufferView": alias_view, "mimeType": "image/png"},
            {"bufferView": second_view, "mimeType": "image/png"}
        ]
    }));
    let image_bytes = tile.len() as u64;
    let distinct_bytes = 2 * image_bytes - 1;
    let maximum = glb.len() as u64 + TEXTURED_POINT_BYTES + distinct_bytes;
    let scene = read(&glb, maximum, distinct_bytes).unwrap().scene;
    let encoded: Vec<_> = scene
        .images
        .iter()
        .map(|image| match &image.data {
            ImageData::Encoded { bytes, .. } => bytes,
            _ => panic!("expected encoded image"),
        })
        .collect();
    assert_eq!(encoded.len(), 3);
    assert_eq!(encoded[0].as_ref(), tile.as_slice());
    assert!(SharedBytes::ptr_eq(encoded[0], encoded[1]));
    assert_eq!(encoded[2].as_ref(), &tile[..tile.len() - 1]);
    assert_limit(
        read(&glb, maximum - 1, distinct_bytes).unwrap_err(),
        "total bytes",
        maximum - 1,
        maximum,
    );
    assert_limit(
        read(&glb, maximum, distinct_bytes - 1).unwrap_err(),
        "image bytes",
        distinct_bytes - 1,
        distinct_bytes,
    );
    assert_limit(
        read(&glb, maximum, image_bytes - 1).unwrap_err(),
        "image bytes",
        image_bytes - 1,
        image_bytes,
    );
}

fn glb_with_image_uris(first_uri: &str, second_uri: &str) -> Vec<u8> {
    let mut bin = Bin::default();
    let positions = positions(&mut bin, 1);
    let coords = bin.floats([[0.0, 0.0]]);
    let image = bin.view([1, 2, 3, 4]);
    bin.glb(json!({
        "asset":{"version":"2.0"},
        "scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{
            "attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0,"mode":0
        }]}],
        "accessors":[positions,{"bufferView":coords,"componentType":5126,"type":"VEC2","count":1}],
        "materials":[{
            "pbrMetallicRoughness":{"baseColorTexture":{"index":0}},
            "emissiveTexture":{"index":1},"occlusionTexture":{"index":2}
        }],
        "textures":[{"source":0},{"source":1},{"source":2}],
        "images":[{"bufferView":image,"mimeType":"image/png"},{"uri":first_uri},{"uri":second_uri}]
    }))
}

#[test]
fn image_views_and_data_uris_share_a_budget_before_decoding() {
    let uri = "data:image/png;base64,%51%51%3D%3D";
    let glb = glb_with_image_uris(uri, uri);
    let scene = read(&glb, glb.len() as u64 + TEXTURED_POINT_BYTES + 5, 5)
        .unwrap()
        .scene;
    let [_, inline, alias] = scene.images.as_slice() else {
        panic!("expected one view and two inline images");
    };
    let (ImageData::Encoded { bytes, .. }, ImageData::Encoded { bytes: shared, .. }) =
        (&inline.data, &alias.data)
    else {
        panic!("expected encoded images");
    };
    assert_eq!(&**bytes, b"A");
    assert!(SharedBytes::ptr_eq(bytes, shared));

    let malformed = "data:image/png;base64,@Q==";
    let glb = glb_with_image_uris(malformed, malformed);
    let maximum = glb.len() as u64 + TEXTURED_POINT_BYTES + 5;
    assert_limit(read(&glb, maximum, 4).unwrap_err(), "image bytes", 4, 5);
    assert_limit(
        read(&glb, maximum - 1, 5).unwrap_err(),
        "total bytes",
        maximum - 1,
        maximum,
    );
}

#[test]
fn external_image_aliases_share_the_original_io_charge() {
    let glb = glb_with_image_uris("tile.png", "./tile.png");
    let maximum = glb.len() as u64 + TEXTURED_POINT_BYTES + 5;
    let path = AssetPath::new("model.glb").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), glb);
    io.insert(AssetPath::new("tile.png").unwrap(), &b"A"[..]);
    let report = limited_importer(maximum, 5).read_asset(&io, &path).unwrap();
    assert_eq!(report.scene.images.len(), 3);
    assert_eq!(report.loaded_assets().count(), 2);
    assert_limit(
        limited_importer(maximum, 4)
            .read_asset(&io, &path)
            .unwrap_err(),
        "image bytes",
        4,
        5,
    );
    assert_limit(
        limited_importer(maximum - 1, 5)
            .read_asset(&io, &path)
            .unwrap_err(),
        "total bytes",
        maximum - 1,
        maximum,
    );
}

#[test]
fn streamed_images_are_checked_against_the_aggregate_quota_before_reading() {
    struct ImageStream {
        cursor: Cursor<[u8; 1]>,
        read: Arc<AtomicUsize>,
    }

    impl Read for ImageStream {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let read = self.cursor.read(buffer)?;
            self.read.fetch_add(read, Ordering::Relaxed);
            Ok(read)
        }
    }

    impl Seek for ImageStream {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            self.cursor.seek(position)
        }
    }

    impl AssetStream for ImageStream {}

    struct StreamIo {
        primary: SharedBytes,
        image_read: Arc<AtomicUsize>,
    }

    impl AssetIo for StreamIo {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            match path.as_str() {
                "model.glb" => Ok(AssetHandle::Bytes(self.primary.clone())),
                "tile.png" => Ok(AssetHandle::Stream(Box::new(ImageStream {
                    cursor: Cursor::new(*b"A"),
                    read: self.image_read.clone(),
                }))),
                _ => Err(io::Error::from(io::ErrorKind::NotFound).into()),
            }
        }
    }

    let io = StreamIo {
        primary: glb_with_image_uris("tile.png", "./tile.png").into(),
        image_read: Arc::default(),
    };
    let path = AssetPath::new("model.glb").unwrap();
    let maximum = io.primary.len() as u64 + TEXTURED_POINT_BYTES + 5;
    assert_limit(
        limited_importer(maximum, 4)
            .read_asset(&io, &path)
            .unwrap_err(),
        "image bytes",
        4,
        5,
    );
    assert_eq!(io.image_read.load(Ordering::Relaxed), 0);
    let report = limited_importer(maximum, 5).read_asset(&io, &path).unwrap();
    assert_eq!(report.scene.images.len(), 3);
    assert_eq!(io.image_read.load(Ordering::Relaxed), 1);
}

const TILE_PNG: &str = concat!(
    "iVBORw0KGgoAAAANSUhEUgAAABQAAAAUCAIAAAAC64paAAAEz0lEQVR4AQHEBDv7AAAAAAwAFxgALiQARTAAXDwAc0gAilQA",
    "oWAAuGwAz3gA5oQA/ZAAFJwAK6gAQrQAWcAAcMwAh9gAnuQAtQAADAUMDBwYDDMkDEowDGE8DHhIDI9UDKZgDL1sDNR4DOuE",
    "DAKQDBmcDDCoDEe0DF7ADHXMDIzYDKPkDLoAABgKDBghGBg4JBhPMBhmPBh9SBiUVBirYBjCbBjZeBjwhBgHkBgenBg1qBhM",
    "tBhjwBh6zBiR2Bio5Bi/AAAkDwwkJhgkPSQkVDAkazwkgkgkmVQksGAkx2wk3ngk9YQkDJAkI5wkOqgkUbQkaMAkf8wkltgk",
    "reQkxAAAMBQMMCsYMEIkMFkwMHA8MIdIMJ5UMLVgMMxsMON4MPqEMBGQMCicMD+oMFa0MG3AMITMMJvYMLLkMMkAADwZDDww",
    "GDxHJDxeMDx1PDyMSDyjVDy6YDzRbDzoeDz/hDwWkDwtnDxEqDxbtDxywDyJzDyg2Dy35DzOAABIHgxINRhITCRIYzBIejxI",
    "kUhIqFRIv2BI1mxI7XhIBIRIG5BIMpxISahIYLRId8BIjsxIpdhIvORI0wAAVCMMVDoYVFEkVGgwVH88VJZIVK1UVMRgVNts",
    "VPJ4VAmEVCCQVDecVE6oVGW0VHzAVJPMVKrYVMHkVNgAAGAoDGA/GGBWJGBtMGCEPGCbSGCyVGDJYGDgbGD3eGAOhGAlkGA8",
    "nGBTqGBqtGCBwGCYzGCv2GDG5GDdAABsLQxsRBhsWyRscjBsiTxsoEhst1RszmBs5Wxs/HhsE4RsKpBsQZxsWKhsb7RshsBs",
    "ncxstNhsy+Rs4gAAeDIMeEkYeGAkeHcweI48eKVIeLxUeNNgeOpseAF4eBiEeC+QeEaceF2oeHS0eIvAeKLMeLnYeNDkeOcA",
    "AIQ3DIROGIRlJIR8MISTPISqSITBVITYYITvbIQGeIQdhIQ0kIRLnIRiqIR5tISQwISnzIS+2ITV5ITsAACQPAyQUxiQaiSQ",
    "gTCQmDyQr0iQxlSQ3WCQ9GyQC3iQIoSQOZCQUJyQZ6iQfrSQlcCQrMyQw9iQ2uSQ8QAAnEEMnFgYnG8knIYwnJ08nLRInMtU",
    "nOJgnPlsnBB4nCeEnD6QnFWcnGyonIO0nJrAnLHMnMjYnN/knPYAAKhGDKhdGKh0JKiLMKiiPKi5SKjQVKjnYKj+bKgVeKgs",
    "hKhDkKhanKhxqKiItKifwKi2zKjN2Kjk5Kj7AAC0Swy0Yhi0eSS0kDC0pzy0vki01VS07GC0A2y0Gni0MYS0SJC0X5y0dqi0",
    "jbS0pMC0u8y00ti06eS0AAAAwFAMwGcYwH4kwJUwwKw8wMNIwNpUwPFgwAhswB94wDaEwE2QwGScwHuowJK0wKnAwMDMwNfY",
    "wO7kwAUAAMxVDMxsGMyDJMyaMMyxPMzISMzfVMz2YMwNbMwkeMw7hMxSkMxpnMyAqMyXtMyuwMzFzMzc2Mzz5MwKAADYWgzY",
    "cRjYiCTYnzDYtjzYzUjY5FTY+2DYEmzYKXjYQITYV5DYbpzYhajYnLTYs8DYyszY4djY+OTYDwAA5F8M5HYY5I0k5KQw5Ls8",
    "5NJI5OlU5ABg5Bds5C545EWE5FyQ5HOc5Iqo5KG05LjA5M/M5ObY5P3k5BQcKi3/Sus9ewAAAABJRU5ErkJggg==",
);
