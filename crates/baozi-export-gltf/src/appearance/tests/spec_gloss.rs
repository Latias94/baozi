use super::super::material::{PBR, SPEC_GLOSS, SPECULAR};
use super::*;

#[test]
fn specular_glossiness_fallback_requires_core_shading_inputs() {
    let mut scene = texture_scene();
    let mut material = Material::default();
    material.shading_model = ShadingModel::PbrSpecularGlossiness;
    material.metadata.insert(
        PBR.into(),
        MetadataValue::Map(MetadataMap::from([(
            "extras".into(),
            MetadataValue::String("core annotation".into()),
        )])),
    );
    scene.materials.push(material);

    let (doc, report) = export(&scene, ExportMode::Strict);
    assert!(report.diagnostics.is_empty());
    assert_eq!(doc["extensionsUsed"], json!([SPEC_GLOSS]));
    assert_eq!(doc["extensionsRequired"], json!([SPEC_GLOSS]));
    assert_eq!(
        doc["materials"][0][PBR],
        json!({"extras": "core annotation"})
    );

    scene.materials[0].pbr_metallic_roughness = Some(PbrMetallicRoughness::default());
    let (doc, report) = export(&scene, ExportMode::Strict);
    assert!(report.diagnostics.is_empty());
    assert!(doc.get("extensionsRequired").is_none());
    assert_eq!(doc["materials"][0][PBR]["metallicFactor"], 1.0);
    scene.materials[0].pbr_metallic_roughness = None;

    for (role, field) in [
        (TextureRole::BaseColor, "baseColorTexture"),
        (TextureRole::MetallicRoughness, "metallicRoughnessTexture"),
    ] {
        scene.materials[0].bindings = vec![TextureBinding::new(role, TextureId(0))];
        let (doc, report) = export(&scene, ExportMode::Strict);
        assert!(report.diagnostics.is_empty());
        assert!(doc.get("extensionsRequired").is_none());
        assert_eq!(
            doc["materials"][0][PBR],
            json!({"extras": "core annotation", (field): {"index": 0}})
        );

        scene.materials[0].bindings[0].strength = 0.5;
        let (doc, report) = export(&scene, ExportMode::Lenient);
        assert_eq!(report.diagnostics[0].code, "gltf.texture_binding");
        assert_eq!(doc["extensionsRequired"], json!([SPEC_GLOSS]));
        assert_eq!(
            doc["materials"][0][PBR],
            json!({"extras": "core annotation"})
        );
    }
}

#[test]
fn specular_glossiness_respects_the_primary_shading_model() {
    const UNLIT: &str = "KHR_materials_unlit";

    let mut scene = texture_scene();
    let mut material = Material::default();
    material.pbr_specular_glossiness = Some(baozi_core::PbrSpecularGlossiness::default());
    material.specular = Some(baozi_core::SpecularFactors::default());
    material.bindings = vec![
        TextureBinding::new(TextureRole::SpecularGlossiness, TextureId(0)),
        TextureBinding::new(TextureRole::SpecularColor, TextureId(0)),
    ];
    material
        .metadata
        .insert(UNLIT.into(), MetadataValue::Map(MetadataMap::new()));
    scene.materials.push(material);

    for (model, written, omitted, omitted_slot) in [
        (
            ShadingModel::PbrSpecularGlossiness,
            SPEC_GLOSS,
            [UNLIT, SPECULAR],
            SPECULAR,
        ),
        (
            ShadingModel::Unlit,
            UNLIT,
            [SPEC_GLOSS, SPECULAR],
            SPEC_GLOSS,
        ),
        (
            ShadingModel::PbrMetallicRoughness,
            SPECULAR,
            [SPEC_GLOSS, UNLIT],
            SPEC_GLOSS,
        ),
    ] {
        scene.materials[0].shading_model = model;
        let error = exporter()
            .with_mode(ExportMode::Strict)
            .export_to_bytes("appearance.gltf", &scene)
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "gltf.material_extension",
                ..
            }
        ));

        let (doc, report) = export(&scene, ExportMode::Lenient);
        assert_eq!(doc["extensionsUsed"], json!([written]));
        let extensions = doc["materials"][0]["extensions"].as_object().unwrap();
        assert_eq!(extensions.len(), 1);
        assert!(extensions.contains_key(written));
        let expected_losses = omitted
            .into_iter()
            .map(|name| ("gltf.material_extension", name))
            .chain([("gltf.texture_role", omitted_slot)]);
        for (code, name) in expected_losses {
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|warning| { warning.code == code && warning.message.contains(name) })
            );
        }
    }
}
