use std::fmt::Write as _;

use baozi::scene::{AlphaMode, BlendMode, ImageData, Material, ShadingModel, TextureRole as Role};
use baozi::{ImportMode, Scene};
use serde_json::{Value, json};

use super::{
    POSITION_PRECISION, UNIT_SCALE, assert_diagnostics, read_fbx, roundtrip_glb, strict_fbx,
};

// These are the same authored FBX inputs as the pinned ufbx material tests in materials.rs.
const MAX: &str = include_str!("../../../../../fuzz/corpus/fbx_import/shader-max.fbx");
const ARNOLD: &str = include_str!("../../../../../fuzz/corpus/fbx_import/shader-arnold.fbx");
const ARNOLD_LOSS: &str =
    include_str!("../../../../../fuzz/corpus/fbx_import/shader-arnold-loss.fbx");
const STINGRAY: &str = include_str!("../../../../../fuzz/corpus/fbx_import/shader-stingray.fbx");

const SEED_PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jVBsAAAAASUVORK5CYII=";
// Same PNG bytes as SEED_PNG with the IDAT CRC corrected from 0xefa3541b to 0xefa2a75b.
const VALID_PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";

// Adapted from blender_phong_properties_retain_principled_texture_roles in the FBX importer
// tests. That test's signature-only image is replaced here before building the FBX document.
const BLENDER: &str = r#"; FBX 7.4.0 project file
FBXHeaderExtension: { FBXVersion: 7400 Creator: "Blender (stable FBX IO) - 2.93.1 - 4.22.0" }
Objects: {
    Material: 1, "Material::Principled", "" {
        ShadingModel: "Phong"
        Properties70: {
            P: "ReflectionFactor", "Number", "", "A", 0.625
            P: "ShininessExponent", "Number", "", "A", 25
            P: "TransparencyFactor", "Number", "", "A", 0.125
        }
    }
    Texture: 2, "Texture::Shared", "" { Content: , "iVBORw0KGgo=" }
}
Connections: {
    C: "OP",2,1,"ReflectionFactor"
    C: "OP",2,1,"ShininessExponent"
    C: "OP",2,1,"TransparencyFactor"
}
"#;

const STRAIGHT_ALPHA: AlphaMode = AlphaMode::Blend(BlendMode::Alpha);
const SPEC_GLOSS: &str = "KHR_materials_pbrSpecularGlossiness";

#[test]
fn blender_principled_factors_survive_glb_with_diagnosed_map_losses() {
    let input = with_shader_meshes(&BLENDER.replace("iVBORw0KGgo=", VALID_PNG), &[1]);
    let source = strict_fbx("blender_principled.fbx", input.as_bytes());
    assert_png_bindings(
        &source,
        drawn_material(&source, "Principled"),
        &[Role::Metallic, Role::Roughness, Role::Opacity],
        single_png(&source),
    );
    let (copy, _) = roundtrip_glb(
        "blender_principled.glb",
        &source,
        &[
            UNIT_SCALE,
            POSITION_PRECISION,
            (
                "gltf.texture_role",
                "material 0 (Principled) Metallic binding",
            ),
            (
                "gltf.texture_role",
                "material 0 (Principled) Roughness binding",
            ),
            (
                "gltf.texture_role",
                "material 0 (Principled) Opacity binding",
            ),
        ],
    );
    let material = drawn_material(&copy, "Principled");
    assert_pbr(material, [1.0, 1.0, 1.0, 0.875], 0.625, 0.5);
    assert_eq!(material.alpha_mode, STRAIGHT_ALPHA);
    assert!(material.bindings.is_empty());
}

#[test]
fn max_shader_profiles_preserve_factors_and_diagnose_unpacked_maps_in_glb() {
    let input = with_shader_meshes(MAX, &[1, 2, 3, 4, 5]);
    let source = strict_fbx("shader-max.fbx", input.as_bytes());
    let png = single_png(&source);
    let (copy, glb) = roundtrip_glb(
        "shader-max.glb",
        &source,
        &[
            UNIT_SCALE,
            POSITION_PRECISION,
            (
                "gltf.texture_role",
                "material 0 (Physical) Glossiness binding",
            ),
            ("gltf.texture_role", "material 0 (Physical) Opacity binding"),
            ("gltf.texture_role", "material 1 (Metal) Roughness binding"),
            (
                "gltf.texture_role",
                "material 2 (Specular) Specular binding",
            ),
            (
                "gltf.texture_role",
                "material 2 (Specular) Glossiness binding",
            ),
        ],
    );
    assert_eq!(copy.materials.len(), 5);

    let physical = drawn_material(&copy, "Physical");
    assert_pbr(physical, [0.375, 0.1875, 0.75, 0.625], 0.25, 0.25);
    assert_eq!(physical.alpha_mode, STRAIGHT_ALPHA);
    assert_eq!(physical.ior, Some(1.625));
    assert_eq!(physical.transmission.unwrap().factor, 0.5);
    let coat = physical.clearcoat.unwrap();
    assert_eq!([coat.factor, coat.roughness], [0.375, 0.125]);
    let specular = physical.specular.unwrap();
    assert_eq!(specular.factor, 0.75);
    assert_eq!(specular.color, [0.5, 0.25, 1.0]);
    let anisotropy = physical.anisotropy.unwrap();
    assert_eq!(anisotropy.strength, 0.25);
    assert_near(
        anisotropy.rotation,
        std::f32::consts::FRAC_PI_4,
        "Physical anisotropy rotation",
    );
    assert_volume(physical, [0.25, 0.5, 1.0]);
    assert_png_bindings(&copy, physical, &[Role::ClearcoatNormal], png);

    let metal = drawn_material(&copy, "Metal");
    assert_pbr(metal, [0.25, 0.5, 1.0, 0.75], 0.75, 0.375);
    assert_eq!(metal.alpha_mode, STRAIGHT_ALPHA);
    assert_png_bindings(&copy, metal, &[Role::BaseColor], png);

    let specular = drawn_material(&copy, "Specular");
    assert_eq!(specular.shading_model, ShadingModel::PbrSpecularGlossiness);
    let sg = specular.pbr_specular_glossiness.unwrap();
    assert_eq!(sg.diffuse, [0.75, 0.5, 0.25, 1.0]);
    assert_eq!(sg.specular, [0.25, 0.5, 0.75]);
    assert_eq!(sg.glossiness, 0.625);
    assert!(specular.pbr_metallic_roughness.is_none());
    assert!(specular.bindings.is_empty());
    assert_required_spec_gloss(&glb);

    let gltf = drawn_material(&copy, "glTF");
    assert_pbr(gltf, [1.0, 0.5, 0.25, 0.75], 0.125, 0.625);
    assert_eq!(gltf.alpha_mode, AlphaMode::Mask { cutoff: 0.5 });
    assert!(gltf.double_sided);
    assert_eq!(gltf.ior, Some(1.375));
    assert_eq!(gltf.transmission.unwrap().factor, 0.25);
    assert_eq!(gltf.emissive, [0.25, 0.125, 0.5]);
    assert_eq!(gltf.emissive_strength, 1.0);
    assert_png_bindings(&copy, gltf, &[Role::Emissive], png);

    let openpbr = drawn_material(&copy, "OpenPBR");
    assert_pbr(openpbr, [0.25, 0.375, 0.5, 0.875], 0.25, 0.375);
    assert_eq!(openpbr.alpha_mode, STRAIGHT_ALPHA);
    assert_eq!(openpbr.ior, Some(1.375));
    assert_eq!(openpbr.specular.unwrap().factor, 0.5);
    assert_eq!(openpbr.anisotropy.unwrap().strength, 0.75);
    let sheen = openpbr.sheen.unwrap();
    assert_eq!(sheen.color, [0.0625, 0.125, 0.25]);
    assert_eq!(sheen.roughness, 0.75);
    assert_eq!(openpbr.emissive, [0.75, 0.25, 0.5]);
    assert_eq!(openpbr.emissive_strength, 0.5);
    assert_png_bindings(&copy, openpbr, &[Role::SheenColor], png);
}

#[test]
fn arnold_standard_surface_lobes_and_normal_maps_survive_glb() {
    let input = with_shader_meshes(ARNOLD, &[1, 5]);
    let source = strict_fbx("shader-arnold.fbx", input.as_bytes());
    let (copy, _) = roundtrip_glb(
        "shader-arnold.glb",
        &source,
        &[UNIT_SCALE, POSITION_PRECISION],
    );
    let arnold = drawn_material(&copy, "Arnold");
    assert_pbr(arnold, [0.1875, 0.375, 0.75, 0.625], 0.25, 0.375);
    assert_eq!(arnold.alpha_mode, STRAIGHT_ALPHA);
    assert_eq!(arnold.ior, Some(1.625));
    assert_eq!(arnold.transmission.unwrap().factor, 0.5);
    assert_volume(arnold, [1.0, 0.5, 0.25]);
    let coat = arnold.clearcoat.unwrap();
    assert_eq!([coat.factor, coat.roughness], [0.5, 0.125]);
    let anisotropy = arnold.anisotropy.unwrap();
    assert_eq!(anisotropy.strength, 0.625);
    assert_near(
        anisotropy.rotation,
        std::f32::consts::FRAC_PI_2,
        "Arnold anisotropy rotation",
    );
    let film = arnold.iridescence.unwrap();
    assert_eq!(
        [
            film.factor,
            film.ior,
            film.thickness_min,
            film.thickness_max
        ],
        [1.0, 1.375, 280.0, 280.0]
    );
    assert_eq!(arnold.emissive, [0.5, 0.25, 1.0]);
    assert_eq!(arnold.emissive_strength, 2.0);
    assert_png_bindings(
        &copy,
        arnold,
        &[Role::Normal, Role::ClearcoatNormal],
        single_png(&source),
    );

    let osl = drawn_material(&copy, "OSL");
    assert_pbr(osl, [0.125, 0.5, 0.25, 1.0], 0.0, 0.25);
    assert_eq!(osl.ior, Some(1.5));
    assert!(osl.clearcoat.is_none() && osl.sheen.is_none() && osl.transmission.is_none());
}

#[test]
fn arnold_lenient_opacity_projection_is_retained_by_strict_glb_readback() {
    let input = with_shader_meshes(ARNOLD_LOSS, &[1]);
    let report = read_fbx(
        "shader-arnold-loss.fbx",
        input.as_bytes(),
        ImportMode::Lenient,
    );
    assert_diagnostics(
        "shader-arnold-loss.fbx",
        &report.diagnostics,
        &[
            ("fbx.material_lobe", "unsupported shader input subsurface"),
            ("fbx.material_opacity", "projecting to scalar luminance"),
        ],
    );
    let (copy, _) = roundtrip_glb(
        "shader-arnold-loss.glb",
        &report.scene,
        &[UNIT_SCALE, POSITION_PRECISION],
    );
    let arnold = drawn_material(&copy, "Arnold");
    assert_pbr(arnold, [1.0, 0.5, 0.25, 0.4649], 0.0, 0.2);
    assert_eq!(arnold.alpha_mode, STRAIGHT_ALPHA);
}

#[test]
fn stingray_map_replacement_factors_and_color_maps_survive_glb() {
    let input = with_shader_meshes(STINGRAY, &[1]);
    let source = strict_fbx("shader-stingray.fbx", input.as_bytes());
    let png = single_png(&source);
    assert_png_bindings(
        &source,
        drawn_material(&source, "Stingray"),
        &[
            Role::BaseColor,
            Role::Metallic,
            Role::Roughness,
            Role::Emissive,
        ],
        png,
    );
    let (copy, _) = roundtrip_glb(
        "shader-stingray.glb",
        &source,
        &[
            UNIT_SCALE,
            POSITION_PRECISION,
            (
                "gltf.texture_role",
                "material 0 (Stingray) Metallic binding",
            ),
            (
                "gltf.texture_role",
                "material 0 (Stingray) Roughness binding",
            ),
        ],
    );
    let stingray = drawn_material(&copy, "Stingray");
    assert_pbr(stingray, [1.0; 4], 1.0, 1.0);
    assert_eq!(stingray.alpha_mode, AlphaMode::Opaque);
    assert_eq!(stingray.emissive, [1.0; 3]);
    assert_eq!(stingray.emissive_strength, 2.0);
    assert_png_bindings(&copy, stingray, &[Role::BaseColor, Role::Emissive], png);
}

fn with_shader_meshes(input: &str, material_ids: &[u32]) -> String {
    // glTF readback retains materials referenced by the selected meshes. Add a UV-mapped
    // triangle for each authored material to exercise its texture slots on a draw.
    let mut objects = String::from("Objects: {\n");
    let mut connections = String::from("Connections: {\n");
    for &material in material_ids {
        let geometry = 100 + 2 * material;
        let model = geometry + 1;
        writeln!(
            objects,
            r#"
    Model: {model}, "Model::Triangle{material}", "Mesh" {{}}
    Geometry: {geometry}, "Geometry::Triangle{material}", "Mesh" {{
        Vertices: *9 {{ a: 0,0,0,1,0,0,0,1,0 }}
        PolygonVertexIndex: *3 {{ a: 0,1,-3 }}
        LayerElementUV: 0 {{
            Name: "UVMap"
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
            UV: *6 {{ a: 0,0,1,0,0,1 }}
        }}
        LayerElementNormal: 0 {{
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
            Normals: *9 {{ a: 0,0,1,0,0,1,0,0,1 }}
        }}
        LayerElementTangent: 0 {{
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
            Tangents: *9 {{ a: 1,0,0,1,0,0,1,0,0 }}
            TangentsW: *3 {{ a: 1,1,1 }}
        }}
    }}"#
        )
        .unwrap();
        writeln!(
            connections,
            r#"    C: "OO",{model},0
    C: "OO",{geometry},{model}
    C: "OO",{material},{model}"#
        )
        .unwrap();
    }
    input
        .replacen("Objects: {", &objects, 1)
        .replacen("Connections: {", &connections, 1)
        .replace(SEED_PNG, VALID_PNG)
}

fn drawn_material<'a>(scene: &'a Scene, name: &str) -> &'a Material {
    scene
        .mesh_instances_iter()
        .flat_map(|(_, instance)| &scene[instance.mesh].primitives)
        .filter_map(|primitive| primitive.material.map(|id| &scene[id]))
        .find(|material| material.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("missing drawn material {name}"))
}

fn assert_pbr(material: &Material, rgba: [f32; 4], metallic: f32, roughness: f32) {
    assert_eq!(material.shading_model, ShadingModel::PbrMetallicRoughness);
    let pbr = material.pbr_metallic_roughness.unwrap();
    for (actual, expected) in pbr.base_color.into_iter().zip(rgba) {
        assert_near(actual, expected, material.name.as_deref().unwrap());
    }
    assert_eq!(pbr.metallic, metallic, "{:?}", material.name);
    assert_eq!(pbr.roughness, roughness, "{:?}", material.name);
}

fn assert_volume(material: &Material, attenuation_color: [f32; 3]) {
    let volume = material.volume.unwrap();
    assert_eq!(volume.attenuation_color, attenuation_color);
    assert_eq!(volume.thickness, 0.0);
    // The FBX seeds author the attenuation distance in centimeters.
    assert_near(
        volume.attenuation_distance.unwrap(),
        0.08,
        "attenuation distance in meters",
    );
}

fn assert_near(actual: f32, expected: f32, field: &str) {
    assert!(
        (actual - expected).abs() <= 1e-6,
        "{field}: {actual} != {expected}"
    );
}

fn single_png(scene: &Scene) -> &[u8] {
    let [image] = scene.images.as_slice() else {
        panic!("expected one embedded FBX image");
    };
    png_bytes(&image.data)
}

fn png_bytes(data: &ImageData) -> &[u8] {
    let ImageData::Encoded {
        bytes, media_type, ..
    } = data
    else {
        panic!("expected owned PNG data");
    };
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    bytes
}

fn assert_png_bindings(scene: &Scene, material: &Material, roles: &[Role], png: &[u8]) {
    assert_eq!(
        material.bindings.len(),
        roles.len(),
        "{:?}: {:?}",
        material.name,
        material.bindings
    );
    for &role in roles {
        let binding = material
            .binding(role)
            .unwrap_or_else(|| panic!("{:?}: missing {role:?}", material.name));
        assert_eq!(binding.uv_set, 0);
        let image = &scene[scene[binding.texture].image];
        assert_eq!(png_bytes(&image.data), png, "{:?}: {role:?}", material.name);
    }
}

fn assert_required_spec_gloss(glb: &[u8]) {
    let size = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    assert_eq!(&glb[16..20], b"JSON");
    let document: Value = serde_json::from_slice(&glb[20..20 + size]).unwrap();
    assert!(
        document["extensionsUsed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|ext| ext.as_str() == Some(SPEC_GLOSS))
    );
    assert_eq!(document["extensionsRequired"], json!([SPEC_GLOSS]));
    let material = document["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|value| value["name"] == "Specular")
        .unwrap();
    assert!(material["extensions"][SPEC_GLOSS].is_object());
    assert!(material.get("pbrMetallicRoughness").is_none());
}
