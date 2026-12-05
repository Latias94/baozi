use std::f32::consts::PI;

use baozi_core::{ColorInterpretation, Vec3};

use super::super::camera::{Basis, Camera};

pub(super) struct Brdf {
    pub(super) base: [f32; 3],
    pub(super) metallic: f32,
    pub(super) roughness: f32,
    pub(super) dielectric: f32,
    pub(super) coat: [f32; 2],
}

impl Brdf {
    fn fresnel(&self, cosine: f32) -> [f32; 3] {
        self.base.map(|base| {
            schlick(
                self.dielectric * (1.0 - self.metallic) + base * self.metallic,
                cosine,
            )
        })
    }
}

pub(in crate::preview) struct Studio {
    pub(in crate::preview) view: Vec3,
    lights: [(Vec3, [f32; 3]); 3],
    up: Vec3,
    backface_tint: Option<[f32; 3]>,
}

impl Studio {
    pub(in crate::preview) fn new(basis: &Basis, camera: &Camera, highlight: bool) -> Self {
        let right = basis.right;
        let up = basis.up;
        let front = basis.front;
        Self {
            view: camera.toward,
            lights: [
                (
                    (-0.5 * right + 0.78 * up + 0.55 * front).normalize_or_zero(),
                    [2.10, 1.88, 1.60],
                ),
                (
                    (0.82 * right + 0.22 * up + 0.48 * front).normalize_or_zero(),
                    [0.68, 0.85, 1.15],
                ),
                (
                    (0.18 * right + 0.66 * up - 0.73 * front).normalize_or_zero(),
                    [0.56, 0.70, 0.93],
                ),
            ],
            up,
            backface_tint: highlight.then(|| {
                ColorInterpretation::srgb_to_linear_rgb([210.0 / 255.0, 65.0 / 255.0, 95.0 / 255.0])
            }),
        }
    }

    pub(super) fn shade(&self, normal: Vec3, brdf: &Brdf, occlusion: f32) -> [f32; 3] {
        let sky = 0.5 + 0.5 * normal.dot(self.up);
        let ambient = (0.16 + 0.12 * sky) * (1.0 - 0.65 * brdf.metallic) * occlusion;
        let mut rgb = brdf.base.map(|component| component * ambient);
        let nv = normal.dot(self.view).max(1e-5);
        for (direction, irradiance) in self.lights {
            let nl = normal.dot(direction);
            if nl <= 0.0 {
                continue;
            }
            let half = (self.view + direction).normalize_or_zero();
            let nh = normal.dot(half).clamp(0.0, 1.0);
            let vh = self.view.dot(half);
            let specular = ggx(brdf.roughness, nv, nl, nh);
            let fresnel = brdf.fresnel(vh);
            let [coat, coat_roughness] = brdf.coat;
            let coat_fresnel = coat * schlick(0.04, vh);
            let coat_lobe = if coat > 0.0 {
                coat_fresnel * ggx(coat_roughness, nv, nl, nh)
            } else {
                0.0
            };
            for (i, channel) in rgb.iter_mut().enumerate() {
                let diffuse = (1.0 - brdf.metallic) * (1.0 - fresnel[i]) * brdf.base[i] / PI;
                let reflect = diffuse + fresnel[i] * specular;
                *channel += ((1.0 - coat_fresnel) * reflect + coat_lobe) * nl * irradiance[i];
            }
        }
        rgb
    }

    pub(super) fn reflectance(&self, normal: Vec3, dielectric: f32) -> f32 {
        schlick(dielectric, normal.dot(self.view))
    }

    pub(super) fn tint(&self, rgb: [f32; 3], backface: bool) -> [f32; 3] {
        if let Some(tint) = self.backface_tint.filter(|_| backface) {
            std::array::from_fn(|i| 0.28 * rgb[i] + 0.72 * tint[i])
        } else {
            rgb
        }
    }
}

fn schlick(reflectance: f32, cosine: f32) -> f32 {
    reflectance + (1.0 - reflectance) * (1.0 - cosine.clamp(0.0, 1.0)).powi(5)
}

fn ggx(roughness: f32, nv: f32, nl: f32, nh: f32) -> f32 {
    let alpha_squared = roughness.max(0.045).powi(4);
    let nh_squared = nh * nh;
    let denominator = (1.0 - nh_squared) + nh_squared * alpha_squared;
    let distribution = alpha_squared / (PI * denominator * denominator);
    let smith = |cosine: f32| (cosine * cosine * (1.0 - alpha_squared) + alpha_squared).sqrt();
    let visibility = 0.5 / (nl * smith(nv) + nv * smith(nl)).max(1e-20);
    distribution * visibility
}
