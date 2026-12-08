use std::f32::consts::FRAC_1_SQRT_2;
use std::mem::size_of;

use baozi_core::{
    Aabb, AuthoredTransform, GeometryRoleFlags, MeshInstanceId, MetadataMap, MetadataValue, NodeId,
    SkinId, TopologyKind,
};
use baozi_format_gltf::{GltfImporter, GltfOptions, GltfStrictTolerances};
use baozi_import::{
    DiagnosticSubject, FormatRegistry, ImportError, ImportErrorKind, ImportLimits, ImportMode,
    ImportReport, Importer,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const EXTENSION: &str = "EXT_mesh_gpu_instancing";

fn importer() -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats).with_mode(ImportMode::Strict)
}

fn read(importer: &Importer, doc: &Value) -> Result<ImportReport, ImportError> {
    importer.read_bytes("instances.gltf", &serde_json::to_vec(doc).unwrap())
}

fn document(attributes: Value) -> Value {
    json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": [EXTENSION],
        "extensionsRequired": [EXTENSION],
        "nodes": [{"mesh": 0, "extensions": {(EXTENSION): {"attributes": attributes}}}],
        "meshes": [{"primitives": [{"mode": 0, "attributes": {"POSITION": 0}}]}],
        "accessors": [{"count": 1, "type": "VEC3", "componentType": 5126, "min": [0, 0, 0], "max": [0, 0, 0]}]
    })
}

fn append(doc: &mut Value, key: &str, entry: Value) -> usize {
    let entries = doc
        .as_object_mut()
        .unwrap()
        .entry(key)
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .unwrap();
    let index = entries.len();
    entries.push(entry);
    index
}

fn buffer_view(doc: &mut Value, uri: &str, length: usize) -> usize {
    let buffer = append(doc, "buffers", json!({"uri": uri, "byteLength": length}));
    append(
        doc,
        "bufferViews",
        json!({"buffer": buffer, "byteLength": length}),
    )
}

fn inline_view(doc: &mut Value, bytes: &[u8]) -> usize {
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(bytes)
    );
    buffer_view(doc, &uri, bytes.len())
}

#[test]
fn two_instance_bounds_follow_the_node() {
    let mut doc = document(json!({"TRANSLATION": 1, "SCALE": 2}));
    doc.as_object_mut().unwrap().remove("extensionsRequired");
    append(
        &mut doc,
        "nodes",
        json!({"translation": [10, 2, 0], "children": [0]}),
    );
    doc["nodes"][0]["scale"] = json!([2, 3, 1]);
    let rows = [
        [3.0, 1.0, 0.0, 2.0, 1.0, 1.0],
        [5.0, 2.0, 0.0, 1.0, 1.0, 1.0],
    ];
    let bytes: Vec<_> = rows
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    let view = inline_view(&mut doc, &bytes);
    doc["bufferViews"][view]["byteStride"] = json!(24);
    for offset in [0, 12] {
        append(
            &mut doc,
            "accessors",
            json!({
                "bufferView": view, "byteOffset": offset, "count": 2, "type": "VEC3", "componentType": 5126
            }),
        );
    }
    let position = inline_view(&mut doc, &[1.0f32, 0.0, 0.0].map(f32::to_le_bytes).concat());
    doc["accessors"][0]["bufferView"] = json!(position);
    doc["accessors"][0]["min"] = json!([1, 0, 0]);
    doc["accessors"][0]["max"] = json!([1, 0, 0]);

    let report = read(&importer().with_mode(ImportMode::Lenient), &doc).unwrap();
    let scene = report.scene;
    assert_eq!(scene.nodes[0].mesh_instances, [MeshInstanceId(0)]);
    assert_eq!(scene.mesh_instances.len(), 1);
    assert_eq!(
        scene.mesh_instances[0]
            .instance_transforms
            .as_ref()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(
        scene.compute_bounds(),
        Some(Aabb::new([20.0, 5.0, 0.0].into(), [22.0, 8.0, 0.0].into()))
    );

    doc["bufferViews"][view]["byteStride"] = json!(10);
    let error = read(&importer(), &doc).unwrap_err();
    assert!(
        error.to_string().contains("alignment or byte stride"),
        "{error}"
    );
}

#[test]
fn decodes_float_and_normalized_signed_rotations_as_xyzw() {
    let float = [0.0f32, 0.0, -FRAC_1_SQRT_2, FRAC_1_SQRT_2]
        .map(f32::to_le_bytes)
        .concat();
    let short = [0i16, 0, -23_170, 23_170].map(i16::to_le_bytes).concat();
    for (component, normalized, bytes) in [
        (5126, false, float.as_slice()),
        (5120, true, &[0, 0, (-90i8) as u8, 90]),
        (5122, true, short.as_slice()),
    ] {
        let mut doc = document(json!({"ROTATION": 1}));
        let view = inline_view(&mut doc, bytes);
        append(
            &mut doc,
            "accessors",
            json!({
                "bufferView": view, "count": 1, "type": "VEC4", "componentType": component,
                "normalized": normalized
            }),
        );

        let report = read(&importer(), &doc).unwrap();
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
        let transform = report.scene.mesh_instances[0]
            .instance_transforms
            .as_ref()
            .unwrap()[0];
        let AuthoredTransform::Trs {
            translation,
            rotation,
            scale,
        } = transform
        else {
            panic!("expected a TRS placement");
        };
        assert_eq!(translation.to_array(), [0.0; 3]);
        assert_eq!(scale.to_array(), [1.0; 3]);
        assert!((rotation.length() - 1.0).abs() < 1e-6, "{rotation:?}");
        let point = transform
            .to_matrix()
            .transform_point3([1.0, 0.0, 0.0].into());
        assert!(
            point.x.abs() < 1e-6 && (point.y + 1.0).abs() < 1e-6 && point.z.abs() < 1e-6,
            "{point:?}"
        );
    }
}

#[test]
fn repairs_zero_rotations_with_one_diagnostic_only_in_lenient_mode() {
    let mut doc = document(json!({"ROTATION": 1}));
    append(
        &mut doc,
        "accessors",
        json!({"count": 2, "type": "VEC4", "componentType": 5126}),
    );

    let error = read(&importer(), &doc).unwrap_err();
    assert!(
        error.to_string().contains("must be a unit quaternion"),
        "{error}"
    );
    let report = read(&importer().with_mode(ImportMode::Lenient), &doc).unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|diag| diag.code == "gltf-instancing-rotation")
            .count(),
        1
    );
    assert_eq!(
        report.scene.mesh_instances[0]
            .instance_transforms
            .as_deref(),
        Some([AuthoredTransform::IDENTITY; 2].as_slice())
    );
}

#[test]
fn strict_instance_rotation_repair_requires_its_own_tolerance() {
    let build = |w| {
        let mut doc = document(json!({"ROTATION": 1}));
        let view = inline_view(&mut doc, &[0.0, 0.0, 0.0, w].map(f32::to_le_bytes).concat());
        append(
            &mut doc,
            "accessors",
            json!({"bufferView": view, "count": 1, "type": "VEC4", "componentType": 5126}),
        );
        doc
    };
    let doc = build(0.994);
    assert!(read(&importer(), &doc).is_err());
    assert!(read(&importer().with_option(GltfOptions::exact_strict()), &doc).is_err());
    let configured = importer().with_option(GltfOptions::default().with_strict_tolerances(
        GltfStrictTolerances::exact().with_instance_rotation_length_tolerance(0.007),
    ));
    let report = read(&configured, &doc).unwrap();
    assert_eq!(
        report.scene.mesh_instances[0]
            .instance_transforms
            .as_deref(),
        Some([AuthoredTransform::IDENTITY].as_slice()),
    );
    assert_eq!(report.diagnostics[0].code, "gltf-instance-rotation");
    assert_eq!(
        report.diagnostics[0].subject,
        Some(DiagnosticSubject::Node { node: 0 })
    );
    for w in [0.992, 0.0, f32::INFINITY] {
        let error = read(&configured, &build(w)).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    }
}

#[test]
fn custom_only_instances_default_to_identity_on_all_primitive_modes() {
    let mut doc = document(json!({"_ID": 1, "_COLOR": 2}));
    let view = buffer_view(&mut doc, "unused.bin", 8);
    doc["bufferViews"][view]["byteStride"] = json!(4);
    append(
        &mut doc,
        "accessors",
        json!({
            "bufferView": view, "count": 2, "type": "SCALAR", "componentType": 5121
        }),
    );
    append(
        &mut doc,
        "accessors",
        json!({"count": 2, "type": "VEC4", "componentType": 5126}),
    );
    append(&mut doc, "nodes", json!({"mesh": 0}));
    doc["accessors"][0]["count"] = json!(6);
    doc["meshes"][0]["primitives"] = json!(
        (0..=6)
            .map(|mode| json!({"mode": mode, "attributes": {"POSITION": 0}}))
            .collect::<Vec<_>>()
    );

    let report = read(&importer(), &doc).unwrap();
    assert_eq!(report.loaded_assets().count(), 1);
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|diag| diag.code == "gltf-instancing-custom-attributes")
            .count(),
        1
    );
    let scene = report.scene;
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.mesh_instances[0].mesh, scene.mesh_instances[1].mesh);
    assert_eq!(
        scene.mesh_instances[0].instance_transforms.as_deref(),
        Some([AuthoredTransform::IDENTITY; 2].as_slice())
    );
    assert_eq!(scene.mesh_instances[1].instance_transforms, None);
    let modes: Vec<_> = scene.meshes[0]
        .primitives
        .iter()
        .map(|primitive| primitive.topology)
        .collect();
    assert_eq!(
        modes,
        [
            TopologyKind::Points,
            TopologyKind::Lines,
            TopologyKind::LineLoop,
            TopologyKind::LineStrip,
            TopologyKind::Triangles,
            TopologyKind::TriangleStrip,
            TopologyKind::TriangleFan
        ]
    );

    doc["bufferViews"][view]["byteLength"] = json!(4);
    let error = read(&importer(), &doc).unwrap_err();
    assert!(
        error.to_string().contains("span exceeds its buffer view"),
        "{error}"
    );
    doc["bufferViews"][view]["byteLength"] = json!(9);
    let error = read(&importer(), &doc).unwrap_err();
    assert!(
        error.to_string().contains("declared buffer length"),
        "{error}"
    );
}

#[test]
fn baozi_extras_restore_roles_on_gpu_instances_and_can_be_ignored() {
    let mut doc = document(json!({"TRANSLATION": 1}));
    append(
        &mut doc,
        "accessors",
        json!({"count": 2, "type": "VEC3", "componentType": 5126}),
    );
    let primitive = doc["meshes"][0]["primitives"][0].clone();
    doc["meshes"][0]["primitives"] = json!([primitive.clone(), primitive]);
    doc["nodes"][0]["extras"] = json!({
        "baozi": {"v": 1, "roles": ["visual", "collider", "manufacturable"]},
        "label": "instances"
    });
    append(&mut doc, "nodes", json!({"mesh": 0}));
    append(
        &mut doc,
        "nodes",
        json!({"name": "tcp", "extras": {"baozi": {"v": 1, "site": true}}}),
    );

    let importer = importer();
    let scene = read(&importer, &doc).unwrap().scene;
    assert_eq!(scene.meshes[0].primitives.len(), 2);
    assert_eq!(scene.mesh_instances[0].mesh, scene.mesh_instances[1].mesh);
    assert_eq!(
        scene.mesh_instances[0].instance_transforms.as_deref(),
        Some([AuthoredTransform::IDENTITY; 2].as_slice())
    );
    assert_eq!(
        scene.mesh_instances[0].collision_role,
        GeometryRoleFlags::VISUAL | GeometryRoleFlags::COLLIDER | GeometryRoleFlags::MANUFACTURABLE
    );
    assert_eq!(
        scene.mesh_instances[1].collision_role,
        GeometryRoleFlags::SOLID_DEFAULT
    );
    assert!(scene.nodes[2].is_site);
    assert!(scene.nodes[2].metadata.is_empty());
    assert_eq!(
        scene.nodes[0].metadata["extras"],
        MetadataValue::Map(MetadataMap::from([(
            "label".into(),
            MetadataValue::String("instances".into()),
        )]))
    );

    let importer = importer.with_option(GltfOptions::default().with_ignore_baozi_extras(true));
    let ignored = read(&importer, &doc).unwrap().scene;
    assert_eq!(
        ignored.mesh_instances[0].collision_role,
        GeometryRoleFlags::default()
    );
    assert!(!ignored.nodes[2].is_site);
    assert!(ignored.nodes[2].metadata.is_empty());
    assert_eq!(ignored.nodes[0].metadata, scene.nodes[0].metadata);
    assert_eq!(
        ignored.mesh_instances[0].instance_transforms,
        scene.mesh_instances[0].instance_transforms
    );
}

#[test]
fn preserves_the_skin_on_an_instanced_mesh_node() {
    let mut doc = document(json!({"TRANSLATION": 1}));
    append(
        &mut doc,
        "accessors",
        json!({"count": 2, "type": "VEC3", "componentType": 5126}),
    );
    append(
        &mut doc,
        "accessors",
        json!({"count": 1, "type": "VEC4", "componentType": 5121}),
    );
    let weights = inline_view(
        &mut doc,
        &[1.0f32, 0.0, 0.0, 0.0].map(f32::to_le_bytes).concat(),
    );
    append(
        &mut doc,
        "accessors",
        json!({
            "bufferView": weights, "count": 1, "type": "VEC4", "componentType": 5126,
        }),
    );
    doc["meshes"][0]["primitives"][0]["attributes"] = json!({
        "POSITION": 0, "JOINTS_0": 2, "WEIGHTS_0": 3,
    });
    append(&mut doc, "skins", json!({"joints": [1]}));
    append(&mut doc, "nodes", json!({}));
    doc["nodes"][0]["skin"] = json!(0);
    doc["nodes"][0]["children"] = json!([1]);

    let scene = read(&importer(), &doc).unwrap().scene;
    assert_eq!(scene.skins[0].joints, [NodeId(1)]);
    assert_eq!(scene.mesh_instances[0].skin, Some(SkinId(0)));
    assert_eq!(
        scene.mesh_instances[0].instance_transforms.as_deref(),
        Some([AuthoredTransform::IDENTITY; 2].as_slice())
    );

    doc["nodes"][0].as_object_mut().unwrap().remove("mesh");
    let error = read(&importer(), &doc).unwrap_err();
    assert!(error.to_string().contains("requires a mesh"), "{error}");
}

#[test]
fn rejects_missing_mesh_and_malformed_instance_attributes() {
    let mut no_mesh = document(json!({"TRANSLATION": 1}));
    no_mesh["nodes"][0].as_object_mut().unwrap().remove("mesh");
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = read(&importer().with_mode(mode), &no_mesh).unwrap_err();
        assert!(error.to_string().contains("requires a mesh"), "{error}");
    }

    let position = json!({"count": 2, "type": "VEC3", "componentType": 5126});
    let rotation = json!({"count": 2, "type": "VEC4", "componentType": 5126});
    let mismatched = json!({"count": 3, "type": "SCALAR", "componentType": 5121});
    let mut doc = document(json!({}));
    for accessor in [
        position,
        rotation,
        mismatched,
        json!({"count": 2, "type": "VEC4", "componentType": 5120}),
        json!({"count": 2, "type": "VEC4", "componentType": 5123, "normalized": true}),
        json!({"count": 0, "type": "VEC3", "componentType": 5126}),
    ] {
        append(&mut doc, "accessors", accessor);
    }
    for (attributes, reason) in [
        (json!({}), "requires at least one instance attribute"),
        (json!({"POSITION": 1}), "invalid instance attribute"),
        (json!({"TRANSLATION": 99}), "accessor"),
        (json!({"TRANSLATION": 1, "_ID": 3}), "different counts"),
        (json!({"SCALE": 2}), "wrong encoding"),
        (json!({"ROTATION": 4}), "wrong encoding"),
        (json!({"ROTATION": 5}), "wrong encoding"),
        (json!({"TRANSLATION": 6}), "positive accessor count"),
    ] {
        doc["nodes"][0]["extensions"][EXTENSION]["attributes"] = attributes.clone();
        let error = read(&importer(), &doc).unwrap_err();
        assert!(error.to_string().contains(reason), "{attributes}: {error}");
    }
    doc["nodes"][0]["extensions"][EXTENSION] = json!([{"TRANSLATION": 1}]);
    let error = read(&importer(), &doc).unwrap_err();
    assert!(error.to_string().contains("expected an object"), "{error}");
}

#[test]
fn rejects_instance_count_and_byte_limits_before_external_io() {
    let count = 128;
    let mut doc = document(json!({"TRANSLATION": 1}));
    let view = buffer_view(&mut doc, "unavailable.bin", count * size_of::<[f32; 3]>());
    append(
        &mut doc,
        "accessors",
        json!({
            "bufferView": view, "count": count, "type": "VEC3", "componentType": 5126
        }),
    );

    for (limits, expected) in [
        (
            ImportLimits::default().with_max_vertices(3),
            "glTF instances",
        ),
        (
            ImportLimits::default().with_max_total_bytes(1024),
            "glTF decoded bytes",
        ),
    ] {
        let error = read(&importer().with_limits(limits), &doc).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource, .. }
            if *resource == expected),
            "{error}"
        );
    }
}

#[test]
fn charges_all_placements_even_when_nodes_share_a_mesh() {
    let count = 128;
    let mut doc = document(json!({"TRANSLATION": 1}));
    append(
        &mut doc,
        "accessors",
        json!({"count": count, "type": "VEC3", "componentType": 5126}),
    );
    let limit = (count * size_of::<AuthoredTransform>() * 3 / 2) as u64;
    let limited = importer().with_limits(ImportLimits::default().with_max_total_bytes(limit));
    assert!(read(&limited, &doc).is_ok());

    let second = doc["nodes"][0].clone();
    append(&mut doc, "nodes", second);
    let error = read(&limited, &doc).unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::LimitExceeded {
        resource: "glTF decoded bytes", maximum, ..
    } if *maximum == limit),
        "{error}"
    );
}
