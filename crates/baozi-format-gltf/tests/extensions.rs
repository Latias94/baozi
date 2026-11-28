use std::sync::Arc;

use baozi_core::{MetadataMap, MetadataValue, NodeId};
use baozi_format_gltf::{
    GltfExtensionContext, GltfExtensionHost, GltfExtensionSite, GltfImportExtension, GltfImporter,
    GltfOptions, GltfSceneSelection,
};
use baozi_import::{
    FormatRegistry, ImportError, ImportErrorKind, ImportLimits, ImportMode, Importer,
};
use serde_json::{Value, json, value::RawValue};

const NAME: &str = "VENDOR_value";
const OTHER: &str = "VENDOR_other";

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

fn material_document(material: Value) -> Value {
    json!({
        "asset": {"version":"2.0"}, "extensionsUsed": [NAME],
        "accessors": [{"componentType":5126,"type":"VEC3","count":1,"min":[0,0,0],"max":[0,0,0]},
                      {"componentType":5126,"type":"VEC2","count":1}],
        "scenes": [{"nodes":[0]}],
        "nodes": [{"mesh":0}],
        "meshes": [{"primitives":[{"mode":0,"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0}]}],
        "materials": [material],
        "textures": [{"source":0,"sampler":0}],
        "samplers": [{}],
        "images": [{"uri":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC"}]
    })
}

fn map(value: &MetadataValue) -> &MetadataMap {
    let MetadataValue::Map(fields) = value else {
        panic!("expected a metadata map, got {value:?}");
    };
    fields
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
fn strict_registered_payload_inspection_treats_extras_as_opaque() {
    let options = GltfOptions::default().with_extension(Arc::new(ReadValues));
    let strict = importer(options.clone());
    let lenient = importer(options).with_mode(ImportMode::Lenient);
    for (field, problem) in [
        (json!([{"value": null}]), "must be omitted instead of null"),
        (
            json!({"extensions": []}),
            "a JSON object for glTF extensions",
        ),
        (
            json!({"extensions": {"KHR_texture_transform": {}}}),
            "invalid host at /extensions/VENDOR_value/field/extensions/KHR_texture_transform",
        ),
        (
            json!({"extensions": {NAME: {}}}),
            "invalid host at /extensions/VENDOR_value/field/extensions/VENDOR_value",
        ),
        (
            json!({"extensions": {OTHER: {}}}),
            "unrecognized glTF extension VENDOR_other",
        ),
    ] {
        let source = json!({
            "asset": {"version": "2.0"}, "extensionsUsed": [NAME],
            "extensions": {NAME: {"accessor": 0, "field": field}},
            "accessors": [{"componentType": 5125, "type": "SCALAR", "count": 1}]
        });
        let bytes = serde_json::to_vec(&source).unwrap();
        let error = strict.read_bytes("values.gltf", &bytes).unwrap_err();
        assert!(error.to_string().contains(problem), "{error}");

        let result = lenient.read_bytes("values.gltf", &bytes).unwrap();
        assert_eq!(result.scene.metadata[NAME], MetadataValue::Uint(0));

        let mut source = source;
        let payload = &mut source["extensions"][NAME];
        let field = payload.as_object_mut().unwrap().remove("field").unwrap();
        payload["extras"] = field;
        payload["field"] = json!({"extensions": {}});
        let result = strict
            .read_bytes("values.gltf", &serde_json::to_vec(&source).unwrap())
            .unwrap();
        assert!(result.diagnostics.is_empty());
        assert_eq!(result.scene.metadata[NAME], MetadataValue::Uint(0));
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

#[test]
fn lenient_texture_alternates_filter_registered_extensions_but_keep_opaque_values() {
    let importer = importer(GltfOptions::default().with_extension(Arc::new(ReadValues)))
        .with_mode(ImportMode::Lenient);
    let mut source = material_document(json!({"occlusionTexture": {"index": 0}}));
    source["extensionsUsed"] = json!([NAME, OTHER, "EXT_texture_webp", "KHR_texture_basisu"]);
    source["images"]
        .as_array_mut()
        .unwrap()
        .extend([json!({"uri": "unused.webp"}), json!({"uri": "unused.ktx2"})]);
    for (extension, index) in [("EXT_texture_webp", 1), ("KHR_texture_basisu", 2)] {
        let alternate = json!({
            "source": index,
            "extensions": {NAME: {}, OTHER: {"extensions": {NAME: "unknown payload"}}},
            "extras": {"extensions": {NAME: "extras"}},
            "nested": [{"extensions": {NAME: {}}}]
        });
        source["textures"][0]["extensions"] = json!({extension: alternate});
        let registered = r#""VENDOR_\u0076alue":{}"#;
        let unknown = format!(r#""{OTHER}":{}"#, alternate["extensions"][OTHER]);
        let extensions = if index == 1 {
            format!("{{ {registered}, {unknown} }}")
        } else {
            format!("{{ {unknown}, {registered} }}")
        };
        let extras = r#"{ "extensions" : { "VENDOR_value" : "extras" } }"#;
        let input = source
            .to_string()
            .replace(&alternate["extensions"].to_string(), &extensions)
            .replace(&alternate["extras"].to_string(), extras);
        let result = importer
            .read_bytes("alternate.gltf", input.as_bytes())
            .unwrap();
        assert_eq!(
            result
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.code == "gltf-extension-host")
                .count(),
            2,
        );
        let MetadataValue::String(raw) = &result.scene.textures[0].metadata[extension] else {
            panic!("expected raw alternate metadata");
        };
        let filtered: Value = serde_json::from_str(raw).unwrap();
        assert_eq!(filtered["source"], index);
        assert_eq!(
            filtered["extensions"],
            json!({OTHER: alternate["extensions"][OTHER]})
        );
        assert_eq!(filtered["extras"], alternate["extras"]);
        assert!(raw.contains(extras));
        assert_eq!(filtered["nested"], json!([{"extensions": {}}]));

        let opaque_only =
            r#"{ "source" : INDEX, "extras" : { "extensions" : { "VENDOR_value" : {} } } }"#
                .replace("INDEX", &index.to_string());
        let input = source
            .to_string()
            .replace(&alternate.to_string(), &opaque_only);
        let result = importer
            .read_bytes("alternate.gltf", input.as_bytes())
            .unwrap();
        assert_eq!(
            result.scene.textures[0].metadata[extension],
            MetadataValue::String(opaque_only)
        );
    }
}

#[test]
fn strict_registered_payload_errors_use_document_line_and_column() {
    let importer = importer(GltfOptions::default().with_extension(Arc::new(ReadValues)));
    let path = "fixtures/nested-extension.gltf";
    let document_prefix = concat!(
        "{\r\n",
        "  \"asset\": {\"version\": \"2.0\"},\r\n",
        "  \"extras\": \"前缀\", \"extensions\": {\"VENDOR_value\": "
    );
    for (payload, message) in [
        (
            r#"{"child":[{"value":null}]}"#,
            "fields must be omitted instead of null",
        ),
        (
            "{\r\n    \"child\": [\r\n      {\"extensions\": null}\r\n    ]\r\n  }",
            "a JSON object for glTF extensions at /extensions/VENDOR_value/child/0/extensions",
        ),
    ] {
        let source = format!("{document_prefix}{payload}}}}}");
        let before_null = source.split_once("null").unwrap().0;
        let (completed_lines, final_line) = before_null.rsplit_once('\n').unwrap();
        let error = importer.read_bytes(path, source.as_bytes()).unwrap_err();
        let location = error.location().unwrap();
        assert_eq!(location.path.as_ref().unwrap().to_string(), path);
        assert_eq!(location.line, Some(completed_lines.lines().count() + 1));
        assert_eq!(location.column, Some(final_line.len() + "null".len()));
        assert!(error.to_string().contains(message));
    }
}

#[test]
fn registered_payloads_on_hosts_without_a_site_are_removed_from_metadata() {
    let host_paths = [
        "/asset",
        "/scenes/0",
        "/images/0",
        "/samplers/0",
        "/materials/0/pbrMetallicRoughness",
        "/materials/0/extensions/KHR_materials_clearcoat",
        "/materials/0/occlusionTexture/extensions/KHR_texture_transform",
    ];
    let mut source = material_document(json!({
        "occlusionTexture": {"index":0,"extensions":{"KHR_texture_transform":{}}},
        "pbrMetallicRoughness": {"baseColorTexture":{"index":0}},
        "extensions": {"KHR_materials_clearcoat":{"clearcoatFactor":0.5}}
    }));
    source["extensionsUsed"] = json!([NAME, "KHR_materials_clearcoat", "KHR_texture_transform"]);
    let importer = importer(GltfOptions::default().with_extension(Arc::new(ReadValues)));
    for path in host_paths {
        let mut strict_source = source.clone();
        strict_source.pointer_mut(path).unwrap()["extensions"] = json!({NAME: {"discard": 1}});
        let error = importer
            .read_bytes("hosts.gltf", &serde_json::to_vec(&strict_source).unwrap())
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("{path}/extensions/{NAME}")),
            "{error}"
        );
    }
    for path in host_paths {
        let host = source.pointer_mut(path).unwrap();
        host["extensions"] = json!({NAME: {"discard": 1}, OTHER: {"keep": 2}});
        host["extras"] = json!({NAME: null});
    }
    let result = importer
        .with_mode(ImportMode::Lenient)
        .read_bytes("hosts.gltf", &serde_json::to_vec(&source).unwrap())
        .unwrap();
    for path in host_paths {
        assert!(
            result.diagnostics.iter().any(|diagnostic| {
                diagnostic.code == "gltf-extension-host"
                    && diagnostic
                        .message
                        .contains(&format!("{path}/extensions/{NAME}"))
            }),
            "missing diagnostic for {path}"
        );
    }
    let scene = &result.scene;
    assert!(!scene.metadata.contains_key(NAME));
    assert!(!scene.metadata.contains_key(&format!("asset.{NAME}")));
    assert!(scene.metadata.contains_key(&format!("asset.{OTHER}")));
    assert_eq!(
        map(&scene.metadata["asset.extras"])[NAME],
        MetadataValue::Null
    );
    let material = &scene.materials[0].metadata;
    let occlusion = map(&material["occlusionTexture"]);
    for fields in [
        map(&scene.metadata["gltf.scene"]),
        &scene.images[0].metadata,
        &scene.samplers[0].metadata,
        map(&material["pbrMetallicRoughness"]),
        map(&material["KHR_materials_clearcoat"]),
        map(&occlusion["KHR_texture_transform"]),
    ] {
        assert!(!fields.contains_key(NAME), "{fields:?}");
        assert!(matches!(&fields[OTHER], MetadataValue::String(raw) if raw == r#"{"keep":2}"#));
        assert_eq!(map(&fields["extras"])[NAME], MetadataValue::Null);
    }
}

#[test]
fn consumed_or_stripped_texture_info_leaves_no_empty_metadata() {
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
            _: GltfExtensionSite,
            _: &RawValue,
            _: &mut GltfExtensionContext<'_, '_>,
        ) -> Result<Option<MetadataValue>, ImportError> {
            Ok(None)
        }
    }
    let info = json!({"index":0,"extensions":{NAME:{}}});
    let mut source = material_document(json!({
        "occlusionTexture": info,
        "pbrMetallicRoughness": {"baseColorTexture":info},
        "extensions": {"KHR_materials_clearcoat":{"clearcoatTexture":info}}
    }));
    source["extensionsUsed"] = json!([NAME, "KHR_materials_clearcoat"]);
    let bytes = serde_json::to_vec(&source).unwrap();
    let strict = importer(GltfOptions::default().with_extension(Arc::new(Consume)));
    let lenient = importer(GltfOptions::default().with_extension(Arc::new(ReadValues)))
        .with_mode(ImportMode::Lenient);
    for (importer, warnings) in [(strict, 0), (lenient, 3)] {
        let result = importer.read_bytes("textures.gltf", &bytes).unwrap();
        let material = &result.scene.materials[0];
        assert_eq!(material.bindings.len(), 3);
        assert!(material.metadata.is_empty(), "{:?}", material.metadata);
        assert_eq!(result.diagnostics.len(), warnings);
    }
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
    let mut source = material_document(json!({"extensions":{"VRMC_materials_mtoon":{
        "specVersion":"1.0",
        "shadeMultiplyTexture":{
            "index":0,"extensions":{NAME:{"number":7}},"extras":{"extensions":{NAME:null}}
        }
    }}}));
    source["extensionsUsed"] = json!(["VRMC_materials_mtoon", NAME]);
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        if mode == ImportMode::Lenient {
            source["materials"][0]["extensions"]["VRMC_materials_mtoon"]["extensions"] =
                json!({NAME: {"number":8}, OTHER: {"number":9,"extensions":{NAME:"opaque"}}});
        }
        let result = importer(GltfOptions::default().with_extension(Arc::new(Consume)))
            .with_mode(mode)
            .read_bytes("toon.gltf", &serde_json::to_vec(&source).unwrap())
            .unwrap();
        let toon = map(&result.scene.materials[0].metadata["VRMC_materials_mtoon"]);
        let info = map(&toon["shadeMultiplyTexture"]);
        assert_eq!(info["index"], MetadataValue::Uint(0));
        assert!(!info.contains_key(NAME));
        assert!(!info.contains_key("extensions"));
        assert_eq!(
            map(&map(&info["extras"])["extensions"])[NAME],
            MetadataValue::Null
        );
        if mode == ImportMode::Lenient {
            let extensions = map(&toon["extensions"]);
            assert!(!extensions.contains_key(NAME));
            assert_eq!(
                map(&map(&extensions[OTHER])["extensions"])[NAME],
                MetadataValue::String("opaque".into())
            );
        }
    }
}
