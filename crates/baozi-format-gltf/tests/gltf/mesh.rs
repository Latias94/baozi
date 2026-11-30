use baozi_core::TexcoordValues;
use baozi_format_gltf::{GltfOptions, GltfTangentsWithoutNormals};
use baozi_import::{
    ImportError, ImportErrorKind, ImportLimits, ImportMode, ImportReport, Importer,
};
use serde_json::{Value, json};

use super::{glb, importer, point_document, read};

struct Geometry {
    doc: Value,
    bin: Vec<u8>,
}

impl Geometry {
    fn new() -> Self {
        let mut doc = point_document();
        doc["scene"] = json!(0);
        doc["bufferViews"] = json!([]);
        Self {
            doc,
            bin: Vec::new(),
        }
    }

    fn accessor(&mut self, mut accessor: Value, bytes: &[u8]) -> usize {
        let views = self.doc["bufferViews"].as_array_mut().unwrap();
        accessor["bufferView"] = json!(views.len());
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        views.push(json!({"buffer":0,"byteOffset":self.bin.len(),"byteLength":bytes.len()}));
        self.bin.extend_from_slice(bytes);
        let accessors = self.doc["accessors"].as_array_mut().unwrap();
        let index = accessors.len();
        accessors.push(accessor);
        index
    }

    fn attribute(&mut self, name: &str, accessor: Value, bytes: &[u8]) {
        let index = self.accessor(accessor, bytes);
        self.doc["meshes"][0]["primitives"][0]["attributes"][name] = json!(index);
    }

    fn read(&self, importer: &Importer) -> Result<ImportReport, ImportError> {
        let mut doc = self.doc.clone();
        doc["buffers"] = json!([{"byteLength":self.bin.len()}]);
        let mut bin = self.bin.clone();
        bin.resize(bin.len().next_multiple_of(4), 0);
        importer.read_bytes("attributes.glb", &glb(&doc, &[(b"BIN\0", &bin)]))
    }
}

#[test]
fn index_limit_counts_only_explicit_indices() {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    doc["accessors"][0]["count"] = json!(3);
    doc["meshes"][0]["primitives"][0]["mode"] = json!(4);
    let limited = importer()
        .with_mode(ImportMode::Strict)
        .with_limits(ImportLimits {
            max_vertices: 100,
            max_indices: 0,
            ..Default::default()
        });
    let report = read(&limited, &doc).unwrap();
    assert!(report.scene.meshes[0].primitives[0].indices.is_none());

    doc["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"componentType":5121,"type":"SCALAR","count":3}));
    doc["meshes"][0]["primitives"][0]["indices"] = json!(1);
    let error = read(&limited, &doc).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "indices",
            actual: 3,
            maximum: 0,
        }
    ));
}

fn signed_bytes(component: u32, lanes: &[i16]) -> Vec<u8> {
    if component == 5120 {
        lanes
            .iter()
            .map(|&lane| i8::try_from(lane).unwrap().to_le_bytes()[0])
            .collect()
    } else {
        lanes.iter().flat_map(|lane| lane.to_le_bytes()).collect()
    }
}

#[test]
fn strict_import_can_discard_tangents_and_tangent_morphs_without_normals() {
    let mut mesh = Geometry::new();
    mesh.doc["meshes"][0]["primitives"][0]["mode"] = json!(4);
    let bytes = |values: &[f32]| {
        values
            .iter()
            .copied()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>()
    };
    mesh.attribute(
        "POSITION",
        json!({"type":"VEC3","count":3,"componentType":5126,"min":[0,0,0],"max":[1,1,0]}),
        &bytes(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
    );
    mesh.attribute(
        "TANGENT",
        json!({"type":"VEC4","count":3,"componentType":5126}),
        &bytes(&[1.0, 0.0, 0.0, 1.0].repeat(3)),
    );
    let tangent_delta = mesh.accessor(
        json!({"type":"VEC3","count":3,"componentType":5126}),
        &bytes(&[0.0, 0.125, 0.0].repeat(3)),
    );
    mesh.doc["meshes"][0]["primitives"][0]["targets"] = json!([{"TANGENT":tangent_delta}]);

    let strict = importer().with_mode(ImportMode::Strict);
    let error = mesh.read(&strict).unwrap_err();
    assert!(
        error.to_string().contains("TANGENT has no matching NORMAL"),
        "{error}"
    );

    let compatible = strict.with_option(GltfOptions {
        tangents_without_normals: GltfTangentsWithoutNormals::Ignore,
        ..Default::default()
    });
    let report = mesh.read(&compatible).unwrap();
    assert!(report.diagnostics.is_empty());
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions.get_f32(2), [0.0, 1.0, 0.0]);
    assert!(primitive.normals.is_none());
    assert!(primitive.tangents.is_none());
    assert!(primitive.morph_deltas[0].tangents.is_none());

    mesh.attribute(
        "NORMAL",
        json!({"type":"VEC3","count":3,"componentType":5126}),
        &bytes(&[0.0, 0.0, 1.0].repeat(3)),
    );
    let report = mesh.read(&compatible).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.tangents.as_ref().unwrap().values,
        [[1.0, 0.0, 0.0, 1.0]; 3]
    );
    assert!(primitive.morph_deltas[0].tangents.is_some());

    let normal = mesh.doc["meshes"][0]["primitives"][0]["attributes"]["NORMAL"]
        .as_u64()
        .unwrap() as usize;
    mesh.doc["accessors"][normal]["count"] = json!(2);
    let error = mesh.read(&compatible).unwrap_err();
    assert!(
        error.to_string().contains("wrong count or encoding"),
        "{error}"
    );
}

#[test]
fn quantized_mesh_preserves_decoded_positions_normals_tangents_and_uvs() {
    let strict = importer().with_mode(ImportMode::Strict);
    for (component, minimum, maximum, diagonal) in
        [(5120, -128, 127, 90), (5122, -32768, 32767, 23170)]
    {
        let mut mesh = Geometry::new();
        mesh.doc["extensionsUsed"] = json!(["KHR_mesh_quantization"]);
        mesh.doc["extensionsRequired"] = json!(["KHR_mesh_quantization"]);
        mesh.attribute(
            "POSITION",
            json!({"type":"VEC3","count":1,"componentType":component,
            "min":[-4,2,8],"max":[-4,2,8]}),
            &signed_bytes(component, &[-4, 2, 8]),
        );
        for (semantic, kind, lanes) in [
            ("NORMAL", "VEC3", &[diagonal, diagonal, 0][..]),
            ("TANGENT", "VEC4", &[0, diagonal, diagonal, minimum][..]),
            ("TEXCOORD_0", "VEC2", &[minimum, maximum / 2][..]),
        ] {
            mesh.attribute(
                semantic,
                json!({"type":kind,"count":1,"componentType":component,"normalized":true}),
                &signed_bytes(component, lanes),
            );
        }
        let report = mesh.read(&strict).unwrap();
        let primitive = &report.scene.meshes[0].primitives[0];
        assert_eq!(primitive.positions.get_f32(0), [-4.0, 2.0, 8.0]);
        let axis = f32::from(diagonal) / f32::from(maximum);
        let normal = primitive.normals.as_ref().unwrap().values[0];
        let tangent = primitive.tangents.as_ref().unwrap().values[0];
        assert_eq!(normal, [axis, axis, 0.0]);
        assert_eq!(tangent, [0.0, axis, axis, -1.0]);
        assert_eq!(
            primitive.texcoords[0].values,
            TexcoordValues::Vec2(vec![[-1.0, f32::from(maximum / 2) / f32::from(maximum),]])
        );
        assert!(
            !report
                .diagnostics
                .iter()
                .any(|diag| diag.code == "gltf-direction-length")
        );
    }
}

#[test]
fn direction_repair_is_component_aware_and_lenient_for_any_nonzero_length() {
    let strict = importer().with_mode(ImportMode::Strict);
    for (component, bytes, normalized) in [
        (5120, signed_bytes(5120, &[126, 0, 0]), true),
        (5122, signed_bytes(5122, &[32766, 0, 0]), true),
        (
            5126,
            [0.0f32, -8.0, 0.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
            false,
        ),
    ] {
        let mut mesh = Geometry::new();
        mesh.doc["extensionsUsed"] = json!(["KHR_mesh_quantization"]);
        mesh.doc["extensionsRequired"] = json!(["KHR_mesh_quantization"]);
        mesh.attribute(
            "NORMAL",
            json!({"type":"VEC3","count":1,"componentType":component,"normalized":normalized}),
            &bytes,
        );
        let error = mesh.read(&strict).unwrap_err();
        assert!(error.to_string().contains("non-unit direction"), "{error}");
        let report = mesh.read(&importer()).unwrap();
        let primitive = &report.scene.meshes[0].primitives[0];
        assert_eq!(
            primitive.normals.as_ref().unwrap().values[0],
            if normalized {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, -1.0, 0.0]
            }
        );
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diag| diag.code == "gltf-direction-length")
        );
    }
}

fn skinned_geometry(influences: &[([u8; 4], [u8; 4])]) -> Geometry {
    let mut mesh = Geometry::new();
    mesh.doc["nodes"] = Value::Array(
        std::iter::once(json!({"mesh":0,"skin":0}))
            .chain((0..8).map(|_| json!({})))
            .collect(),
    );
    mesh.doc["scenes"][0]["nodes"] = json!([0, 1, 2, 3, 4, 5, 6, 7, 8]);
    mesh.doc["skins"] = json!([{"joints":[1,2,3,4,5,6,7,8]}]);
    for (set, (joints, weights)) in influences.iter().enumerate() {
        mesh.attribute(
            &format!("JOINTS_{set}"),
            json!({"type":"VEC4","count":1,"componentType":5121}),
            joints,
        );
        mesh.attribute(
            &format!("WEIGHTS_{set}"),
            json!({"type":"VEC4","count":1,"componentType":5121,
            "normalized":true}),
            weights,
        );
    }
    mesh
}

#[test]
fn joint_indices_paired_with_zero_weight_do_not_reach_scene_validation() {
    let mesh = skinned_geometry(&[([0, 200, 201, 255], [255, 0, 0, 0])]);
    let strict = importer().with_mode(ImportMode::Strict);
    let report = mesh.read(&strict).unwrap();
    let rows = report.scene.meshes[0].primitives[0]
        .influences
        .as_ref()
        .unwrap();
    assert_eq!(rows.offsets, [0, rows.joints.len() as u32]);
    assert_eq!((rows.joints[0], rows.weights[0]), (0, 1.0));
    assert!(
        rows.joints
            .iter()
            .zip(&rows.weights)
            .all(|(&joint, &weight)| weight != 0.0 || joint == 0)
    );
    let invalid = skinned_geometry(&[([200, 0, 0, 0], [255, 0, 0, 0])]);
    assert!(invalid.read(&strict).is_err());
}

#[test]
fn skin_weight_rounding_scales_with_row_width_and_lenient_repairs_positive_sums() {
    let strict = importer().with_mode(ImportMode::Strict);
    let u8_weights = skinned_geometry(&[([0, 1, 2, 3], [33, 33, 32, 32]), ([4, 5, 6, 7], [32; 4])]);
    let mut u16_weights = skinned_geometry(&[([0, 1, 2, 3], [255, 0, 0, 0])]);
    let lanes: Vec<_> = [16_384u16; 4]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    u16_weights.attribute(
        "WEIGHTS_0",
        json!({"type":"VEC4","count":1,"componentType":5123,"normalized":true}),
        &lanes,
    );
    for mesh in [u8_weights, u16_weights] {
        let report = mesh.read(&strict).unwrap();
        let rows = report.scene.meshes[0].primitives[0]
            .influences
            .as_ref()
            .unwrap();
        assert!((rows.weights.iter().sum::<f32>() - 1.0).abs() < f32::EPSILON);
        assert!(
            report
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "gltf-skin-weight-rounding")
        );
    }

    let narrow = skinned_geometry(&[([0, 1, 2, 3], [65, 65, 64, 64])]);
    let error = narrow.read(&strict).unwrap_err();
    assert!(error.to_string().contains("do not sum to one"), "{error}");
    let underweight = skinned_geometry(&[([0, 1, 2, 3], [32, 32, 0, 0])]);
    let report = underweight.read(&importer()).unwrap();
    let rows = report.scene.meshes[0].primitives[0]
        .influences
        .as_ref()
        .unwrap();
    assert_eq!(&rows.weights[..2], &[0.5, 0.5]);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-skin-weight-rounding")
    );
    let zero = skinned_geometry(&[([0, 1, 2, 3], [0; 4])]);
    assert!(zero.read(&importer()).is_err());
}

#[test]
fn optional_custom_morph_attributes_are_skipped_only_in_lenient_mode() {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    doc["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION":0, "_CUSTOM":100}]);
    let report = read(&importer(), &doc).unwrap();
    assert_eq!(report.scene.meshes[0].morph_targets.len(), 1);
    assert!(
        report.scene.meshes[0].primitives[0].morph_deltas[0]
            .positions
            .is_some()
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-morph-custom")
    );
    let error = read(&importer().with_mode(ImportMode::Strict), &doc).unwrap_err();
    assert!(error.to_string().contains("_CUSTOM"), "{error}");
}

#[test]
fn noncontiguous_sets_keep_authored_names_and_shared_texture_binding_slots() {
    let mut mesh = Geometry::new();
    mesh.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    mesh.doc["materials"] = json!([{"emissiveTexture":{"index":0, "texCoord":0,
        "extensions":{"KHR_texture_transform":{"texCoord":3}}}}]);
    mesh.doc["textures"] = json!([{"source":0}]);
    mesh.doc["images"] = json!([{"uri":"data:image/png,%01"}]);
    mesh.doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    let uv = json!({"type":"VEC2","count":1,"componentType":5126});
    let color = json!({"type":"VEC3","count":1,"componentType":5126});
    mesh.attribute("TEXCOORD_0", uv.clone(), &[0; 8]);
    mesh.attribute(
        "TEXCOORD_3",
        uv.clone(),
        &[0.25f32, 0.75]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    mesh.attribute("COLOR_2", color.clone(), &[0; 12]);
    mesh.attribute("COLOR_5", color, &[0; 12]);
    let mut second = mesh.doc["meshes"][0]["primitives"][0].clone();
    let attrs = second["attributes"].as_object_mut().unwrap();
    let source = attrs.remove("TEXCOORD_0").unwrap();
    attrs.insert("TEXCOORD_1".into(), source);
    let bytes: Vec<_> = [-2.0f32, 3.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    second["attributes"]["TEXCOORD_3"] = json!(mesh.accessor(uv, &bytes));
    mesh.doc["meshes"][0]["primitives"]
        .as_array_mut()
        .unwrap()
        .push(second);

    let report = mesh
        .read(&importer().with_mode(ImportMode::Strict))
        .unwrap();
    let binding = &report.scene.materials[0].bindings[0];
    assert_eq!(binding.uv_set, 3);
    let primitives = &report.scene.meshes[0].primitives;
    for (primitive, uv) in primitives.iter().zip([[0.25, 0.75], [-2.0, 3.0]]) {
        assert!(primitive.texcoords[2].name.is_none());
        let channel = &primitive.texcoords[binding.uv_set as usize];
        assert_eq!(channel.name.as_deref(), Some("TEXCOORD_3"));
        assert_eq!(channel.values, TexcoordValues::Vec2(vec![uv]));
        let colors: Vec<_> = primitive
            .colors
            .iter()
            .map(|channel| channel.name.as_deref())
            .collect();
        assert_eq!(colors, [Some("COLOR_2"), Some("COLOR_5")]);
    }
    assert_eq!(
        primitives[0].texcoords[0].name.as_deref(),
        Some("TEXCOORD_0")
    );
    assert_eq!(
        primitives[1].texcoords[1].name.as_deref(),
        Some("TEXCOORD_1")
    );
}

#[test]
fn missing_texcoord_slots_are_charged_to_the_decode_budget() {
    let mut doc = point_document();
    let primitive = &mut doc["meshes"][0]["primitives"][0];
    primitive["attributes"]["TEXCOORD_100"] = json!(1);
    doc["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"VEC2","componentType":5126,"count":1}));
    let limited = importer().with_limits(ImportLimits {
        max_total_bytes: 4096,
        ..Default::default()
    });
    let error = read(&limited, &doc).unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "glTF decoded bytes",
                ..
            }
        ),
        "{error}"
    );
    doc["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1000000"] = json!(1);
    let error = read(&importer(), &doc).unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "glTF missing texture coordinate sets",
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn lenient_clamps_only_slightly_out_of_range_float_colors() {
    let mut mesh = Geometry::new();
    let bytes: Vec<_> = [-f32::EPSILON, 1.0 + f32::EPSILON, 0.125, 1.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    mesh.attribute(
        "COLOR_0",
        json!({"type":"VEC4","count":1,"componentType":5126}),
        &bytes,
    );
    let error = mesh
        .read(&importer().with_mode(ImportMode::Strict))
        .unwrap_err();
    assert!(error.to_string().contains("color is outside"), "{error}");
    let report = mesh.read(&importer()).unwrap();
    assert_eq!(
        report.scene.meshes[0].primitives[0].colors[0].values,
        [[0.0, 1.0, 0.125, 1.0]]
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-color-range")
    );
    let start = mesh.bin.len() - bytes.len();
    mesh.bin[start..start + 4].copy_from_slice(&(-0.01f32).to_le_bytes());
    assert!(mesh.read(&importer()).is_err());
}
