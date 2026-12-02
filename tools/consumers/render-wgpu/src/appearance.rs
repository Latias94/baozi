use std::collections::HashMap;

use baozi::Scene;
use baozi::scene::{
    AlphaMode, AnimationPointerValue as Value, Axis, Camera, CameraId, CameraProjection,
    GltfAnimationPointer, GltfPointerHost, Light, LightId, LightKind, Material, MaterialId,
    TextureRole,
};

#[derive(Default)]
pub(crate) struct Appearance {
    cameras: HashMap<CameraId, CameraProjection>,
    lights: HashMap<LightId, Light>,
    materials: HashMap<MaterialId, Material>,
}

impl Appearance {
    pub(crate) fn sampled(scene: &Scene, properties: &[(GltfAnimationPointer, Value)]) -> Self {
        let mut out = Self::default();
        for &(pointer, value) in properties {
            let property = (pointer.parent_path(), pointer.property_name(), value);
            match pointer.host() {
                GltfPointerHost::Camera(id) => {
                    let authored = &scene[id];
                    let projection = out.cameras.entry(id).or_insert(authored.projection);
                    apply_camera(projection, authored, property);
                }
                GltfPointerHost::Light(id) => {
                    let light = out.lights.entry(id).or_insert_with(|| scene[id].clone());
                    apply_light(light, property);
                }
                GltfPointerHost::Material(id) => {
                    let material = out.materials.entry(id).or_insert_with(|| scene[id].clone());
                    apply_material(material, property);
                }
                _ => {}
            }
        }
        out
    }

    pub(crate) fn projection(&self, scene: &Scene, id: CameraId) -> CameraProjection {
        self.cameras
            .get(&id)
            .copied()
            .unwrap_or(scene[id].projection)
    }

    pub(crate) fn light<'a>(&'a self, scene: &'a Scene, id: LightId) -> &'a Light {
        self.lights.get(&id).unwrap_or(&scene[id])
    }

    pub(crate) fn material<'a>(&'a self, scene: &'a Scene, id: MaterialId) -> &'a Material {
        self.materials.get(&id).unwrap_or(&scene[id])
    }
}

type Property = (&'static str, &'static str, Value);

fn apply_camera(projection: &mut CameraProjection, authored: &Camera, property: Property) {
    use CameraProjection::{Orthographic, Perspective};
    let (_, name, Value::Scalar(sample)) = property else {
        return;
    };
    match (projection, name) {
        (Perspective { yfov, .. }, "yfov") => *yfov = sample,
        (Perspective { aspect_ratio, .. }, "aspectRatio") => *aspect_ratio = Some(sample),
        (Perspective { znear, .. } | Orthographic { znear, .. }, "znear") => *znear = sample,
        (Perspective { zfar, .. }, "zfar") => *zfar = Some(sample),
        (Orthographic { zfar, .. }, "zfar") => *zfar = sample,
        (Orthographic { xmag, .. }, "xmag") => {
            *xmag = if authored.local_axes.right == Axis::NegX {
                -sample
            } else {
                sample
            };
        }
        (Orthographic { ymag, .. }, "ymag") => {
            *ymag = if authored.local_axes.up == Axis::NegY {
                -sample
            } else {
                sample
            };
        }
        _ => {}
    }
}

fn apply_light(light: &mut Light, property: Property) {
    use LightKind::{Point, Spot};
    match property {
        ("", "color", Value::Vec3(sample)) => light.color = sample,
        ("", "intensity", Value::Scalar(sample)) => light.intensity = sample,
        ("", "range", Value::Scalar(sample)) => match &mut light.kind {
            Point { range } | Spot { range, .. } => *range = Some(sample),
            _ => {}
        },
        ("/spot", name, Value::Scalar(sample)) => {
            if let Spot {
                inner_cone_angle,
                outer_cone_angle,
                ..
            } = &mut light.kind
            {
                match name {
                    "innerConeAngle" => *inner_cone_angle = sample,
                    "outerConeAngle" => *outer_cone_angle = sample,
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn apply_material(material: &mut Material, (parent, name, value): Property) {
    match (parent, name, value) {
        ("", "alphaCutoff", Value::Scalar(cutoff)) => {
            material.alpha_mode = AlphaMode::Mask { cutoff }
        }
        ("", "emissiveFactor", Value::Vec3(sample)) => material.emissive = sample,
        (
            "/extensions/KHR_materials_emissive_strength",
            "emissiveStrength",
            Value::Scalar(sample),
        ) => {
            material.emissive_strength = sample;
        }
        ("/pbrMetallicRoughness", _, _) => {
            if let Some(pbr) = &mut material.pbr_metallic_roughness {
                match (name, value) {
                    ("baseColorFactor", Value::Vec4(sample)) => pbr.base_color = sample,
                    ("metallicFactor", Value::Scalar(sample)) => pbr.metallic = sample,
                    ("roughnessFactor", Value::Scalar(sample)) => pbr.roughness = sample,
                    _ => {}
                }
            }
        }
        _ => apply_texture(material, parent, name, value),
    }
}

fn apply_texture(material: &mut Material, parent: &str, name: &str, value: Value) {
    let transform = parent.strip_suffix("/extensions/KHR_texture_transform");
    let role = match transform.unwrap_or(parent) {
        "/pbrMetallicRoughness/baseColorTexture" => TextureRole::BaseColor,
        "/pbrMetallicRoughness/metallicRoughnessTexture" => TextureRole::MetallicRoughness,
        "/normalTexture" => TextureRole::Normal,
        "/occlusionTexture" => TextureRole::Occlusion,
        "/emissiveTexture" => TextureRole::Emissive,
        _ => return,
    };
    let Some(binding) = material
        .bindings
        .iter_mut()
        .find(|binding| binding.role == role)
    else {
        return;
    };
    match (transform.is_some(), name, value) {
        (true, "offset", Value::Vec2(sample)) => binding.transform.offset = sample.into(),
        (true, "rotation", Value::Scalar(sample)) => binding.transform.rotation = sample,
        (true, "scale", Value::Vec2(sample)) => binding.transform.scale = sample.into(),
        (false, "scale" | "strength", Value::Scalar(sample)) => binding.strength = sample,
        _ => {}
    }
}
