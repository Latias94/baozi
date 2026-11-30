use baozi_core::{MaterialId, MaterialVariantId};
use baozi_format_gltf::GltfImporter;
use baozi_import::{FormatRegistry, ImportError, ImportMode, ImportReport, Importer};
use serde_json::{Value, json};

const VARIANTS: &str = "KHR_materials_variants";

fn read(document: &Value) -> Result<ImportReport, ImportError> {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats)
        .with_mode(ImportMode::Strict)
        .read_bytes("variants.gltf", &serde_json::to_vec(document).unwrap())
}

fn document() -> Value {
    json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": [VARIANTS],
        "extensions": {(VARIANTS): {"variants": [{"name": "Red"}, {"name": "Blue"}]}},
        "nodes": [{"mesh": 0}], "scene": 0, "scenes": [{"nodes": [0]}],
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": 0}, "mode": 0, "material": 1,
                "extensions": {(VARIANTS): {"mappings": [{"material": 3, "variants": [0]}, {"material": 5, "variants": [1]}]}}}
        ]}],
        "accessors": [{"count": 1, "type": "VEC3", "componentType": 5126, "min": [0, 0, 0], "max": [0, 0, 0]}],
        "materials": [
            {"name": "Unused"}, {"name": "Base"}, {"name": "Also unused"},
            {"name": "Alternate red", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
            {"name": "Still unused"},
            {"name": "Alternate blue", "pbrMetallicRoughness": {"baseColorTexture": {"index": 1}}}
        ],
        "textures": [{"source": 0}, {"source": 1}],
        "images": [{"uri": "data:image/png;base64,AAEC"}, {"uri": "data:image/png;base64,AAED"}]
    })
}

#[test]
fn retains_materials_and_textures_used_only_by_a_variant_and_remaps_ids() {
    let scene = read(&document()).unwrap().scene;
    assert_eq!(scene.material_variants[0].name.as_deref(), Some("Red"));
    assert_eq!(scene.material_variants[1].name.as_deref(), Some("Blue"));
    assert_eq!(scene.materials.len(), 3);
    assert_eq!(scene.materials[1].name.as_deref(), Some("Alternate red"));
    assert_eq!(scene.materials[2].name.as_deref(), Some("Alternate blue"));
    assert_eq!(
        scene.materials[1].bindings[0].texture,
        baozi_core::TextureId(0)
    );
    assert_eq!(
        scene.materials[2].bindings[0].texture,
        baozi_core::TextureId(1)
    );
    assert_eq!(scene.images.len(), 2);
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.material, Some(MaterialId(0)));
    assert_eq!(
        primitive.material_variants,
        [
            (MaterialVariantId(0), MaterialId(1)),
            (MaterialVariantId(1), MaterialId(2))
        ]
    );
}

#[test]
fn rejects_duplicate_and_out_of_range_variant_ids() {
    for ids in [[0, 1], [0, 2]] {
        let mut document = document();
        document["meshes"][0]["primitives"][0]["extensions"][VARIANTS]["mappings"][0]["variants"] =
            json!(ids);
        let error = read(&document).unwrap_err();
        assert!(error.to_string().contains("variant"), "{error}");
    }
}
