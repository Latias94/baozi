use std::sync::Arc;

use baozi_core::{MetadataValue, NodeId};
use baozi_format_gltf::{
    GltfExtensionContext, GltfExtensionHost, GltfExtensionSite, GltfImportExtension, GltfImporter,
    GltfOptions, GltfSceneSelection,
};
use baozi_import::{
    FormatRegistry, ImportError, ImportErrorKind, ImportLimits, ImportMode, Importer,
};
use serde_json::{Value, json, value::RawValue};

const NAME: &str = "VENDOR_value";

struct ReadValues;

impl GltfImportExtension for ReadValues {
    fn name(&self) -> &'static str {
        NAME
    }

    fn hosts(&self) -> &'static [GltfExtensionHost] {
        &[GltfExtensionHost::Document, GltfExtensionHost::Node]
    }

    fn read(
        &self,
        site: GltfExtensionSite,
        payload: &RawValue,
        ctx: &mut GltfExtensionContext<'_, '_>,
    ) -> Result<Option<MetadataValue>, ImportError> {
        let raw: Value = serde_json::from_str(payload.get())
            .map_err(|error| ImportError::invalid_data(error.to_string()))?;
        match site {
            GltfExtensionSite::Document => {
                let index = raw["accessor"].as_u64().unwrap() as usize;
                let values = ctx.read_accessor::<1>(index, 4096)?;
                Ok(Some(MetadataValue::Uint(values[0][0] as u64)))
            }
            GltfExtensionSite::Node(_) => {
                let target = raw["node"].as_u64().unwrap() as usize;
                Ok(Some(MetadataValue::Uint(u64::from(
                    ctx.node_id(target)
                        .ok_or_else(|| ImportError::invalid_data("unselected extension node"))?
                        .0,
                ))))
            }
            _ => unreachable!("host declarations reject other sites"),
        }
    }
}

fn importer(options: GltfOptions) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(GltfImporter).unwrap();
    Importer::new(registry)
        .with_mode(ImportMode::Strict)
        .with_option(options)
}

#[test]
fn required_extension_can_use_exact_numeric_accessors_and_projected_node_ids() {
    let payload = json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": [NAME],
        "extensionsRequired": [NAME],
        "extensions": {NAME: {"accessor": 0}},
        "buffers": [{"uri": "data:application/octet-stream;base64,AQIDBA==", "byteLength": 4}],
        "bufferViews": [{"buffer": 0, "byteLength": 4}],
        "accessors": [{"bufferView": 0, "componentType": 5125, "type": "SCALAR", "count": 1}],
        "nodes": [
            {"extensions": {NAME: {"node": 99}}},
            {"children": [2], "extensions": {NAME: {"node": 2}}},
            {"name": "target"}
        ],
        "scenes": [{"nodes": [0]}, {"nodes": [1]}],
        "scene": 0
    });
    let bytes = serde_json::to_vec(&payload).unwrap();
    let error = importer(GltfOptions::default())
        .read_bytes("values.gltf", &bytes)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unsupported required glTF extension")
    );

    let result = importer(GltfOptions {
        scene_selection: GltfSceneSelection::Index(1),
        ..GltfOptions::default().with_extension(Arc::new(ReadValues))
    })
    .read_bytes("values.gltf", &bytes)
    .unwrap();
    assert!(result.diagnostics.is_empty());
    assert_eq!(
        result.scene.metadata[NAME],
        MetadataValue::Uint(0x0403_0201)
    );
    assert_eq!(
        result.scene[NodeId(0)].metadata[NAME],
        MetadataValue::Uint(1)
    );
    assert_eq!(result.scene[NodeId(1)].name.as_deref(), Some("target"));
}

#[test]
fn strict_checks_custom_declaration_host_and_payload_shape() {
    let importer = importer(GltfOptions::default().with_extension(Arc::new(ReadValues)));
    let fixture = |used, payload| {
        let root =
            json!({"asset": {"version": "2.0"}, "extensionsUsed": used, "extensions": payload});
        serde_json::to_vec(&root).unwrap()
    };
    for (bytes, problem) in [
        (
            fixture(json!(["VENDOR_other"]), json!({NAME: {}})),
            "missing from extensionsUsed",
        ),
        (
            fixture(json!([NAME]), json!({NAME: [0]})),
            "expected a JSON object",
        ),
        (
            serde_json::to_vec(&json!({
                "asset": {"version": "2.0"}, "extensionsUsed": [NAME],
                "materials": [{"extensions": {NAME: {}}}]
            }))
            .unwrap(),
            "invalid host at /materials/0/extensions/VENDOR_value",
        ),
    ] {
        let error = importer.read_bytes("values.gltf", &bytes).unwrap_err();
        assert!(error.to_string().contains(problem), "{error}");
    }
}

#[test]
fn extension_accessor_allocations_share_the_import_byte_limit() {
    let payload = json!({
        "asset": {"version": "2.0"}, "extensionsUsed": [NAME],
        "extensions": {NAME: {"accessor": 0}},
        "accessors": [{"componentType": 5126, "type": "SCALAR", "count": 2048}]
    });
    let bytes = serde_json::to_vec(&payload).unwrap();
    let error = importer(GltfOptions::default().with_extension(Arc::new(ReadValues)))
        .with_limits(ImportLimits {
            max_total_bytes: 4096,
            ..ImportLimits::default()
        })
        .read_bytes("values.gltf", &bytes)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }),
        "{error}"
    );
}

#[test]
fn lenient_import_does_not_keep_a_registered_payload_on_a_forbidden_host() {
    struct DocumentOnly;
    impl GltfImportExtension for DocumentOnly {
        fn name(&self) -> &'static str {
            NAME
        }
        fn hosts(&self) -> &'static [GltfExtensionHost] {
            &[GltfExtensionHost::Document]
        }
        fn read(
            &self,
            _: GltfExtensionSite,
            _: &RawValue,
            _: &mut GltfExtensionContext<'_, '_>,
        ) -> Result<Option<MetadataValue>, ImportError> {
            panic!("wrong hosts must never invoke the handler")
        }
    }
    let mut source = json!({
        "asset": {"version": "2.0"}, "extensionsUsed": [NAME],
        "nodes": [{"extensions": { NAME: {} }, "extras": { NAME: "reserved extras" }}]
    });
    let importer = importer(GltfOptions::default().with_extension(Arc::new(DocumentOnly)))
        .with_mode(ImportMode::Lenient);
    let read =
        |source: &Value| importer.read_bytes("values.gltf", &serde_json::to_vec(source).unwrap());
    let result = read(&source).unwrap();
    assert!(
        result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf-extension-host")
    );
    assert!(!result.scene.metadata.contains_key(NAME));
    assert!(!result.scene[NodeId(0)].metadata.contains_key(NAME));
    let MetadataValue::Map(extras) = &result.scene[NodeId(0)].metadata["extras"] else {
        panic!("expected extras")
    };
    assert_eq!(
        extras[NAME],
        MetadataValue::String("reserved extras".into())
    );
    source["extensionsRequired"] = json!([NAME]);
    assert!(
        read(&source)
            .unwrap_err()
            .to_string()
            .contains("required custom glTF extension VENDOR_value has an invalid host")
    );
}

#[cfg(feature = "vrm")]
#[test]
fn consuming_a_mtoon_texture_info_removes_the_original_payload() {
    struct Consume;
    impl GltfImportExtension for Consume {
        fn name(&self) -> &'static str {
            NAME
        }
        fn hosts(&self) -> &'static [GltfExtensionHost] {
            &[GltfExtensionHost::TextureInfo]
        }
        fn read(
            &self,
            site: GltfExtensionSite,
            _: &RawValue,
            _: &mut GltfExtensionContext<'_, '_>,
        ) -> Result<Option<MetadataValue>, ImportError> {
            assert_eq!(
                site,
                GltfExtensionSite::TextureInfo {
                    material: 0,
                    group: Some("VRMC_materials_mtoon"),
                    field: "shadeMultiplyTexture"
                }
            );
            Ok(None)
        }
    }
    let source = json!({
        "asset":{"version":"2.0"}, "extensionsUsed":["VRMC_materials_mtoon", NAME],
        "accessors":[{"componentType":5126,"type":"VEC3","count":1,"min":[0,0,0],"max":[0,0,0]},
                     {"componentType":5126,"type":"VEC2","count":1}],
        "nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"mode":0,"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0}]}],
        "materials":[{"extensions":{"VRMC_materials_mtoon":{"specVersion":"1.0","shadeMultiplyTexture":{
            "index":0,"extensions":{NAME:{"number":7}},"extras":{"label":"keep"}
        }}}}],
        "textures":[{"source":0}],
        "images":[{"uri":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC"}]
    });
    let result = importer(GltfOptions::default().with_extension(Arc::new(Consume)))
        .read_bytes("toon.gltf", &serde_json::to_vec(&source).unwrap())
        .unwrap();
    let material = &result.scene.materials[0].metadata;
    let MetadataValue::Map(toon) = &material["VRMC_materials_mtoon"] else {
        panic!("expected MToon metadata")
    };
    let MetadataValue::Map(info) = &toon["shadeMultiplyTexture"] else {
        panic!("expected texture metadata")
    };
    assert!(!info.contains_key(NAME));
    assert!(!info.contains_key("extensions"));
    assert!(info.contains_key("extras"));
}
