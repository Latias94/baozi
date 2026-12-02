use baozi_core::{AlphaMode, PbrSpecularGlossiness, ShadingModel, TextureTransform};

use super::*;

const SPEC_GLOSS: &str = "KHR_materials_pbrSpecularGlossiness";
const TRANSFORM: &str = "KHR_texture_transform";

// Distinct 1×1 RGBA pixels with non-opaque alpha for coverage and linear glossiness.
const DIFFUSE_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGM4kGDwAAAFZQIxHe1fZgAAAABJRU5ErkJggg==";
const GLOSS_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGOQmHAjAQAEJQHhVK4nvwAAAABJRU5ErkJggg==";

fn add_png(scene: &mut Scene, encoded: &str) -> TextureId {
    let image = scene.add_image(Image::new(ImageData::Encoded {
        bytes: STANDARD.decode(encoded).unwrap().into(),
        media_type: Some("image/png".into()),
        uri: None,
    }));
    scene.add_texture(Texture::new(image))
}

fn spec_gloss_scene() -> Scene {
    let mut triangle = primitive();
    triangle.texcoords = [
        vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        vec![[0.125, 0.25], [0.75, 0.25], [0.125, 0.875]],
    ]
    .into_iter()
    .enumerate()
    .map(|(set, values)| TexcoordChannel {
        name: Some(format!("TEXCOORD_{set}")),
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(values),
    })
    .collect();
    let mut scene = triangle_scene(triangle);

    let mut material = Material::default();
    material.shading_model = ShadingModel::PbrSpecularGlossiness;
    material.alpha_mode = AlphaMode::Mask { cutoff: 0.375 };
    material.pbr_specular_glossiness = Some(PbrSpecularGlossiness {
        diffuse: [0.125, 0.5, 0.75, 0.875],
        specular: [0.25, 0.5, 0.625],
        glossiness: 0.375,
    });
    let mut diffuse = TextureBinding::new(TextureRole::Diffuse, add_png(&mut scene, DIFFUSE_PNG));
    diffuse.uv_set = 1;
    diffuse.transform = TextureTransform {
        offset: [0.25, 0.5].into(),
        rotation: 0.5,
        scale: [0.5, 0.25].into(),
        ..TextureTransform::IDENTITY
    };
    let mut gloss = TextureBinding::new(
        TextureRole::SpecularGlossiness,
        add_png(&mut scene, GLOSS_PNG),
    );
    gloss.transform = TextureTransform {
        offset: [0.125, 0.875].into(),
        rotation: -0.25,
        scale: [0.75, -0.5].into(),
        ..TextureTransform::IDENTITY
    };
    material.bindings = vec![diffuse, gloss];
    let material = scene.add_material(material);
    scene.meshes[0].primitives[0].material = Some(material);
    scene
}

fn roundtrip(name: &str, scene: &Scene) -> Value {
    let (bytes, report) = exporter().export_to_bytes(name, scene).unwrap();
    assert!(report.diagnostics.is_empty());
    let doc = assert_glb(&bytes);
    assert_eq!(doc["extensionsUsed"], json!([SPEC_GLOSS, TRANSFORM]));
    assert_eq!(
        doc["materials"][0]["extensions"],
        json!({
            (SPEC_GLOSS): {
                "diffuseFactor": [0.125, 0.5, 0.75, 0.875],
                "specularFactor": [0.25, 0.5, 0.625],
                "glossinessFactor": 0.375,
                "diffuseTexture": {
                    "index": 0, "texCoord": 1,
                    "extensions": {(TRANSFORM): {
                        "offset": [0.25, 0.5], "rotation": 0.5, "scale": [0.5, 0.25]
                    }}
                },
                "specularGlossinessTexture": {
                    "index": 1,
                    "extensions": {(TRANSFORM): {
                        "offset": [0.125, 0.875], "rotation": -0.25, "scale": [0.75, -0.5]
                    }}
                }
            }
        })
    );

    let copy = without_source_indices(validate_gltf_output(name, &bytes));
    assert_eq!(copy.materials, scene.materials);
    assert_eq!(copy.textures, scene.textures);
    assert_eq!(copy.images, scene.images);
    assert_eq!(
        copy.meshes[0].primitives[0].texcoords,
        scene.meshes[0].primitives[0].texcoords
    );
    doc
}

#[test]
fn specular_glossiness_roundtrips_without_core_fallback() {
    let doc = roundtrip("spec-gloss-required.glb", &spec_gloss_scene());
    assert_eq!(doc["extensionsRequired"], json!([SPEC_GLOSS]));
    assert!(doc["materials"][0].get("pbrMetallicRoughness").is_none());
}

#[test]
fn specular_glossiness_roundtrips_with_authored_core_fallback() {
    let mut scene = spec_gloss_scene();
    let texture = add_png(&mut scene, TEXTURE_PNG);
    let material = &mut scene.materials[0];
    material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
        base_color: [0.75, 0.375, 0.25, 0.625],
        metallic: 0.25,
        roughness: 0.75,
    });
    material
        .bindings
        .insert(0, TextureBinding::new(TextureRole::BaseColor, texture));

    let doc = roundtrip("spec-gloss-fallback.glb", &scene);
    assert!(doc.get("extensionsRequired").is_none());
    assert_eq!(
        doc["materials"][0]["pbrMetallicRoughness"],
        json!({
            "baseColorFactor": [0.75, 0.375, 0.25, 0.625],
            "metallicFactor": 0.25,
            "roughnessFactor": 0.75,
            "baseColorTexture": {"index": 2}
        })
    );
}

#[test]
fn specular_glossiness_is_required_when_a_placement_loses_its_fallback_texture() {
    let mut scene = spec_gloss_scene();
    let texture = add_png(&mut scene, TEXTURE_PNG);
    let mut fallback = TextureBinding::new(TextureRole::BaseColor, texture);
    fallback.uv_set = 2;
    scene.materials[0].bindings.push(fallback);

    let name = "spec-gloss-pruned-fallback.glb";
    let (bytes, report) = Exporter::default().export_to_bytes(name, &scene).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf.material_uv");
    let doc = assert_glb(&bytes);
    assert_eq!(doc["extensionsRequired"], json!([SPEC_GLOSS]));
    let material = doc["meshes"][0]["primitives"][0]["material"]
        .as_u64()
        .unwrap() as usize;
    assert!(
        doc["materials"][material]
            .get("pbrMetallicRoughness")
            .is_none()
    );
    let copy = validate_gltf_output(name, &bytes);
    assert_eq!(copy.materials[0].pbr_metallic_roughness, None);
    assert_eq!(
        copy.materials[0].pbr_specular_glossiness,
        scene.materials[0].pbr_specular_glossiness
    );
}

#[test]
fn authored_required_extensions_survive_strict_round_trip_when_still_emitted() {
    const POINTER: &str = "KHR_animation_pointer";
    let mut scene = spec_gloss_scene();
    scene[NodeId(0)].visible = false;
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer(format!("/nodes/0/extensions/{NODE_VISIBILITY}/visible")),
            AnimationInterpolation::Step,
            vec![0.0, 1.0],
            AnimationValues::Bool(vec![false, true]),
        )],
    ));
    let name = "required.gltf";
    let mut source: Value =
        serde_json::from_slice(&exporter().export_to_bytes(name, &scene).unwrap().0).unwrap();
    source["materials"][0]["pbrMetallicRoughness"] = json!({"metallicFactor": 1.0});
    let required = [POINTER, SPEC_GLOSS, NODE_VISIBILITY];
    source["extensionsRequired"] = json!(required);

    let mut imported = validate_gltf_output(name, &serde_json::to_vec(&source).unwrap());
    assert_eq!(
        imported.metadata.get("gltf.extensionsRequired"),
        Some(&MetadataValue::Array(
            required
                .map(|name| MetadataValue::String(name.into()))
                .into()
        )),
    );
    for expected in [json!(required), json!([SPEC_GLOSS, NODE_VISIBILITY])] {
        let (bytes, report) = exporter().export_to_bytes(name, &imported).unwrap();
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(doc["extensionsRequired"], expected);
        assert!(doc.pointer("/extras/gltf.extensionsRequired").is_none());
        assert_eq!(
            doc["materials"][0]["pbrMetallicRoughness"],
            source["materials"][0]["pbrMetallicRoughness"]
        );
        validate_gltf_output(name, &bytes);
        imported.animations.clear();
    }
}

#[test]
fn spec_gloss_with_empty_or_extras_only_pbr_has_no_authored_fallback() {
    let name = "defaulted-pbr.gltf";
    let (bytes, _) = exporter()
        .export_to_bytes(name, &spec_gloss_scene())
        .unwrap();
    let mut source = serde_json::from_slice::<Value>(&bytes).unwrap();
    source.as_object_mut().unwrap().remove("extensionsRequired");
    for pbr in [json!({}), json!({"extras": {"source": "defaulted"}})] {
        source["materials"][0]["pbrMetallicRoughness"] = pbr.clone();
        let input = validate_gltf_output(name, &serde_json::to_vec(&source).unwrap());
        let (bytes, report) = exporter().export_to_bytes(name, &input).unwrap();
        assert!(report.diagnostics.is_empty());
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(doc["extensionsRequired"], json!([SPEC_GLOSS]));
        assert_eq!(
            doc["materials"][0]["pbrMetallicRoughness"].get("extras"),
            pbr.get("extras")
        );
        for field in ["baseColorFactor", "metallicFactor", "roughnessFactor"] {
            assert!(
                doc["materials"][0]["pbrMetallicRoughness"]
                    .get(field)
                    .is_none()
            );
        }
    }
}

#[test]
fn spec_gloss_texture_transform_preserves_fallback_and_override_uv_sets() {
    let name = "texture-uv-override.gltf";
    let (bytes, _) = exporter()
        .export_to_bytes(name, &spec_gloss_scene())
        .unwrap();
    let mut source = serde_json::from_slice::<Value>(&bytes).unwrap();
    let path = format!("/materials/0/extensions/{SPEC_GLOSS}/diffuseTexture");
    source.pointer_mut(&path).unwrap()["extensions"][TRANSFORM]["texCoord"] = json!(0);
    let input = validate_gltf_output(name, &serde_json::to_vec(&source).unwrap());
    assert_eq!(input.materials[0].bindings[0].uv_set, 0);
    let (bytes, report) = exporter().export_to_bytes(name, &input).unwrap();
    assert!(report.diagnostics.is_empty());
    let output: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(output.pointer(&path), source.pointer(&path));
    validate_gltf_output(name, &bytes);
}

#[test]
fn spec_gloss_rejects_metallic_roughness_only_extensions_in_strict_import() {
    const IOR: &str = "KHR_materials_ior";
    let (bytes, _) = exporter()
        .export_to_bytes("incompatible.gltf", &spec_gloss_scene())
        .unwrap();
    let mut source: Value = serde_json::from_slice(&bytes).unwrap();
    source["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!(IOR));
    source["materials"][0]["extensions"][IOR] = json!({"ior": 1.75});
    let bytes = serde_json::to_vec(&source).unwrap();
    let error = baozi::Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("incompatible.gltf", &bytes)
        .unwrap_err();
    assert!(error.to_string().contains(IOR));
    let recovered = baozi::Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("incompatible.gltf", &bytes)
        .unwrap();
    assert_eq!(recovered.diagnostics.len(), 1);
    assert_eq!(recovered.diagnostics[0].code, "gltf-material-extension");
    assert_eq!(
        recovered.scene.materials[0].shading_model,
        ShadingModel::PbrSpecularGlossiness
    );
    assert_eq!(recovered.scene.materials[0].ior, None);
}
