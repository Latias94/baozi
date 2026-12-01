use std::collections::BTreeMap;
use std::f64::consts::TAU;

use baozi::scene::{Material, ShadingModel, TextureRole};
use baozi::{ImportMode, Importer, Scene};
use serde::Deserialize;

const MAX: &[u8] = include_bytes!("../../../../fuzz/corpus/fbx_import/shader-max.fbx");
const ARNOLD: &[u8] = include_bytes!("../../../../fuzz/corpus/fbx_import/shader-arnold.fbx");
const STINGRAY: &[u8] = include_bytes!("../../../../fuzz/corpus/fbx_import/shader-stingray.fbx");
const ARNOLD_LOSS: &[u8] =
    include_bytes!("../../../../fuzz/corpus/fbx_import/shader-arnold-loss.fbx");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialReference {
    name: String,
    shader: String,
    maps: BTreeMap<String, MapReference>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MapReference {
    value: [f64; 4],
    texture: Option<String>,
    enabled: bool,
}

impl MaterialReference {
    fn scalar(&self, field: &str) -> Option<f64> {
        self.maps.get(field).map(|map| map.value[0])
    }

    fn rgb(&self, field: &str) -> [f64; 3] {
        let [r, g, b, _] = self.maps[field].value;
        [r, g, b]
    }

    fn active_texture(&self, field: &str) -> Option<&str> {
        let map = self.maps.get(field)?;
        if map.enabled {
            map.texture.as_deref()
        } else {
            None
        }
    }

    fn replaces_factor(&self, field: &str) -> bool {
        // ShaderFX stores the scalar/color alternatives alongside its enabled maps.
        self.shader == "stingray" && self.active_texture(field).is_some()
    }

    fn matches(&self, scene: &Scene, material: &Material) {
        use TextureRole as Role;

        let spec_gloss = self.shader == "max_spec_gloss";
        let [r, g, b, a] = self.maps["base_color"].value;
        let weight = self.scalar("base_factor").unwrap();
        let [r, g, b] = if self.replaces_factor("base_color") {
            [1.0; 3]
        } else {
            [r * weight, g * weight, b * weight]
        };
        let base = [r, g, b, self.scalar("opacity").unwrap_or(a)];
        if spec_gloss {
            assert_eq!(material.shading_model, ShadingModel::PbrSpecularGlossiness);
            let actual = material.pbr_specular_glossiness.unwrap();
            close(actual.diffuse, base, "diffuse");
            close(actual.specular, self.rgb("specular_color"), "specular");
            close(
                [actual.glossiness],
                [self.scalar("glossiness").unwrap()],
                "glossiness",
            );
        } else {
            assert_eq!(material.shading_model, ShadingModel::PbrMetallicRoughness);
            let actual = material.pbr_metallic_roughness.unwrap();
            close(actual.base_color, base, "base color");
            for (field, value) in [
                ("metalness", actual.metallic),
                ("roughness", actual.roughness),
            ] {
                let expected = if self.replaces_factor(field) {
                    1.0
                } else {
                    self.scalar(field).unwrap_or(0.0)
                };
                close([value], [expected], field);
            }
            if let Some(expected) = self.scalar("specular_factor") {
                let actual = material.specular.unwrap();
                close([actual.factor], [expected], "specular factor");
                if self.maps.contains_key("specular_color") {
                    close(actual.color, self.rgb("specular_color"), "specular color");
                }
            }
        }

        if let Some(weight) = self.scalar("emission_factor") {
            let expected = if self.replaces_factor("emission_color") {
                [1.0; 3]
            } else {
                self.rgb("emission_color")
            };
            close(material.emissive, expected, "emission color");
            close([material.emissive_strength], [weight], "emission factor");
        }
        if let Some(weight) = self.scalar("sheen_factor") {
            let sheen = material.sheen.unwrap();
            close(
                sheen.color,
                self.rgb("sheen_color").map(|c| c * weight),
                "sheen color",
            );
            close(
                [sheen.roughness],
                [self.scalar("sheen_roughness").unwrap()],
                "sheen roughness",
            );
        }
        if let Some(weight) = self.scalar("coat_factor") {
            let actual = material.clearcoat.unwrap();
            close(
                [actual.factor, actual.roughness],
                [weight, self.scalar("coat_roughness").unwrap()],
                "clearcoat",
            );
        }
        if let Some(ior) = self.scalar("ior") {
            close([material.ior.unwrap()], [ior], "IOR");
        }
        if let Some(weight) = self.scalar("transmission") {
            close(
                [material.transmission.unwrap().factor],
                [weight],
                "transmission",
            );
        }
        if let Some(depth) = self.scalar("transmission_depth") {
            let actual = material.volume.unwrap();
            close(
                actual.attenuation_color,
                self.rgb("transmission_color"),
                "attenuation color",
            );
            close(
                [actual.attenuation_distance.unwrap()],
                [depth],
                "attenuation distance",
            );
        }
        if let Some(strength) = self.scalar("anisotropy") {
            let actual = material.anisotropy.unwrap();
            close(
                [actual.strength, actual.rotation],
                [strength, self.scalar("rotation").unwrap_or(0.0) * TAU],
                "anisotropy",
            );
        }
        if let Some(thickness) = self.scalar("film_thickness") {
            let actual = material.iridescence.unwrap();
            close(
                [
                    actual.factor,
                    actual.ior,
                    actual.thickness_min,
                    actual.thickness_max,
                ],
                [
                    self.scalar("film_factor").unwrap(),
                    self.scalar("film_ior").unwrap(),
                    thickness,
                    thickness,
                ],
                "thin film",
            );
        }

        let base_role = if spec_gloss {
            Role::Diffuse
        } else {
            Role::BaseColor
        };
        let specular_role = if spec_gloss {
            Role::Specular
        } else {
            Role::SpecularColor
        };
        let mut texture_count = 0;
        for (field, role) in [
            ("base_color", base_role),
            ("metalness", Role::Metallic),
            ("roughness", Role::Roughness),
            ("glossiness", Role::Glossiness),
            ("normal", Role::Normal),
            ("opacity", Role::Opacity),
            ("specular_color", specular_role),
            ("coat_normal", Role::ClearcoatNormal),
            ("emission_color", Role::Emissive),
            ("sheen_color", Role::SheenColor),
        ] {
            let expected = self.active_texture(field);
            let actual = material
                .binding(role)
                .map(|binding| scene[binding.texture].name.as_deref().unwrap());
            assert_eq!(actual, expected, "{} {role:?}", self.name);
            texture_count += usize::from(expected.is_some());
        }
        assert_eq!(
            material.bindings.len(),
            texture_count,
            "{} texture count",
            self.name
        );
    }
}

fn close<const N: usize>(actual: [f32; N], expected: [f64; N], field: &str) {
    for (&actual, expected) in actual.iter().zip(expected) {
        assert!(
            (f64::from(actual) - expected).abs() <= 1e-6 * expected.abs().max(1.0),
            "{field}: {actual} != {expected}"
        );
    }
}

#[test]
fn pinned_ufbx_material_maps_match_baozi() {
    // Generated by `ufbx-oracle --materials` from unmodified ufbx at
    // 5955c5c0b042ac2dc6f32955ab206aaec0620cfc. The JSON is usable without a C compiler.
    let fixtures = [
        (
            "shader-max.fbx",
            MAX,
            include_str!("reference/materials/max.json"),
        ),
        (
            "shader-arnold.fbx",
            ARNOLD,
            include_str!("reference/materials/arnold.json"),
        ),
        (
            "shader-stingray.fbx",
            STINGRAY,
            include_str!("reference/materials/stingray.json"),
        ),
    ];
    let importer = Importer::default().with_mode(ImportMode::Strict);
    for (name, input, reference) in fixtures {
        let report = importer
            .read_bytes(name, input)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        report.scene.validate().unwrap();
        assert!(
            report.diagnostics.is_empty(),
            "{name}: {:?}",
            report.diagnostics
        );
        let expected: Vec<MaterialReference> = serde_json::from_str(reference).unwrap();
        assert_eq!(report.scene.materials.len(), expected.len(), "{name}");
        for expected in expected {
            let material = report
                .scene
                .materials
                .iter()
                .find(|material| material.name.as_deref() == Some(&expected.name))
                .unwrap_or_else(|| panic!("{name}: missing {}", expected.name));
            expected.matches(&report.scene, material);
        }
    }
}

#[test]
fn arnold_loss_seed_diagnoses_strict_and_lenient_import() {
    let error = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("shader-arnold-loss.fbx", ARNOLD_LOSS)
        .unwrap_err();
    assert!(error.to_string().contains("subsurface"));
    let report = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("shader-arnold-loss.fbx", ARNOLD_LOSS)
        .unwrap();
    report.scene.validate().unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|d| d.code)
            .collect::<Vec<_>>(),
        ["fbx.material_lobe", "fbx.material_opacity"]
    );
    let alpha = report.scene.materials[0]
        .pbr_metallic_roughness
        .unwrap()
        .base_color[3];
    close([alpha], [0.4649], "luminance");
}
