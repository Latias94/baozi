use std::f32::consts::PI;

use baozi_core::{ColorInterpretation, Vec3};

use super::super::camera::{Basis, Camera};
use super::super::{PreviewConfig, ShadingStyle};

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
    view_right: Vec3,
    view_up: Vec3,
    style: ShadingStyle,
    lights: [(Vec3, [f32; 3]); 3],
    up: Vec3,
    backface_tint: Option<[f32; 3]>,
    environment: Option<Environment>,
}

impl Studio {
    pub(in crate::preview) fn new(basis: &Basis, camera: &Camera, config: &PreviewConfig) -> Self {
        let right = basis.right();
        let up = basis.up();
        let front = basis.front();
        Self {
            view: camera.toward(),
            view_right: camera.right(),
            view_up: camera.up(),
            style: config.shading_style,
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
            backface_tint: config.highlight_backfaces.then(|| {
                ColorInterpretation::srgb_to_linear_rgb([210.0 / 255.0, 65.0 / 255.0, 95.0 / 255.0])
            }),
            environment: (config.studio_ibl && config.shading_style == ShadingStyle::Pbr)
                .then(|| Environment::new(basis, camera.toward())),
        }
    }

    pub(super) fn shade(&self, normal: Vec3, brdf: &Brdf, occlusion: f32) -> [f32; 3] {
        match self.style {
            ShadingStyle::Pbr => self.pbr(normal, brdf, occlusion),
            ShadingStyle::Toon => self.toon(normal, brdf.base, occlusion),
            ShadingStyle::Matcap => self.matcap(normal, occlusion),
        }
    }

    fn pbr(&self, normal: Vec3, brdf: &Brdf, occlusion: f32) -> [f32; 3] {
        if let Some(environment) = &self.environment {
            return environment.shade(normal, brdf, occlusion);
        }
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

    fn toon(&self, normal: Vec3, base: [f32; 3], occlusion: f32) -> [f32; 3] {
        let key = normal.dot(self.lights[0].0);
        let band = if key >= 0.62 {
            [1.0, 0.96, 0.89]
        } else if key >= 0.14 {
            [0.62, 0.52, 0.45]
        } else {
            [0.34, 0.23, 0.17]
        };
        // Keep the rim within the silhouette and fade it toward the shadow side.
        let facing = normal.dot(self.view);
        let grazing = smoothstep(((0.28 - facing) / 0.18).clamp(0.0, 1.0));
        let rim = 0.20 * grazing * smoothstep((key + 0.35).clamp(0.0, 1.0));
        let rim_color = [0.82, 0.92, 1.0];
        std::array::from_fn(|i| (base[i] * band[i] + rim * rim_color[i]) * occlusion)
    }

    fn matcap(&self, normal: Vec3, occlusion: f32) -> [f32; 3] {
        // Evaluate the same upper-left key and lower-right fill in each panel's view frame.
        let normal = Vec3::new(
            normal.dot(self.view_right),
            normal.dot(self.view_up),
            normal.dot(self.view),
        );
        let key = normal.dot(Vec3::new(-0.36, 0.48, 0.8)).clamp(0.0, 1.0);
        let fill = normal.dot(Vec3::new(0.72, -0.54, 0.44)).clamp(0.0, 1.0);
        let facing = normal.z.clamp(0.0, 1.0);
        let clay = 0.10 + 0.16 * facing + 0.26 * key + 0.07 * fill;
        let glaze = 0.36 * key.powi(24);
        let bounce = 0.15 * fill.powi(6);
        [
            1.07 * clay + glaze + 0.50 * bounce,
            0.99 * clay + 0.97 * glaze + 0.78 * bounce,
            0.90 * clay + 0.91 * glaze + bounce,
        ]
        .map(|channel| channel * occlusion)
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

struct Environment {
    axes: [Vec3; 3],
    view: Vec3,
    softboxes: [Softbox; 4],
}

impl Environment {
    fn new(basis: &Basis, toward: Vec3) -> Self {
        let axes = [basis.right(), basis.up(), basis.front()];
        Self {
            axes,
            view: Vec3::from_array(axes.map(|axis| toward.dot(axis))),
            softboxes: [
                Softbox::new([0.0, 1.0, 0.08], [0.95, 0.24], [2.2, 2.25, 2.35]),
                Softbox::new([-0.62, 0.56, 0.54], [0.32, 0.54], [4.5, 3.55, 2.55]),
                Softbox::new([0.83, 0.28, 0.49], [0.16, 0.52], [1.5, 2.05, 3.2]),
                Softbox::new([0.25, 0.53, -0.81], [0.37, 0.19], [2.3, 3.0, 4.4]),
            ],
        }
    }

    fn shade(&self, world_normal: Vec3, brdf: &Brdf, occlusion: f32) -> [f32; 3] {
        let normal = Vec3::from_array(self.axes.map(|axis| world_normal.dot(axis)));
        let cosine = normal.dot(self.view);
        let reflected = (2.0 * cosine * normal - self.view).normalize_or_zero();
        let nv = cosine.clamp(0.0, 1.0);
        let fresnel = brdf.fresnel(nv);
        let specular = self.radiance(reflected, brdf.roughness);
        let diffuse = self.irradiance(normal);
        let [coat, coat_roughness] = brdf.coat;
        let coat_fresnel = coat * schlick(0.04, nv);
        let coat_radiance = if coat > 0.0 {
            self.radiance(reflected, coat_roughness)
        } else {
            [0.0; 3]
        };
        std::array::from_fn(|i| {
            let base = brdf.base[i] * (1.0 - brdf.metallic) * (1.0 - fresnel[i]) * diffuse[i];
            occlusion
                * ((1.0 - coat_fresnel) * (base + fresnel[i] * specular[i])
                    + coat_fresnel * coat_radiance[i])
        })
    }

    fn radiance(&self, direction: Vec3, roughness: f32) -> [f32; 3] {
        let mut rgb = room(direction.y, roughness);
        for panel in &self.softboxes {
            panel.add(&mut rgb, panel.lobe(direction, roughness));
        }
        rgb
    }

    fn irradiance(&self, normal: Vec3) -> [f32; 3] {
        let mut rgb = room(normal.y, 1.0);
        for panel in &self.softboxes {
            // Approximate the cosine integral by the panel's solid angle and center direction.
            panel.add(
                &mut rgb,
                normal.dot(panel.direction).max(0.0) * panel.diffuse_weight,
            );
        }
        rgb
    }
}

fn room(height: f32, roughness: f32) -> [f32; 3] {
    let horizon = smoothstep(((height + 0.12) / (0.24 + 0.6 * roughness)).clamp(0.0, 1.0));
    [
        0.042 + 0.19 * horizon,
        0.038 + 0.20 * horizon,
        0.034 + 0.23 * horizon,
    ]
}

struct Softbox {
    direction: Vec3,
    right: Vec3,
    up: Vec3,
    half_extent: [f32; 2],
    rgb: [f32; 3],
    diffuse_weight: f32,
}

impl Softbox {
    fn new(direction: [f32; 3], half_extent: [f32; 2], rgb: [f32; 3]) -> Self {
        let direction = Vec3::from_array(direction).normalize_or_zero();
        let reference = if direction.y > 0.95 {
            Vec3::new(0.0, 0.0, 1.0)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let right = reference.cross(direction).normalize_or_zero();
        let [width, height] = half_extent;
        let solid_angle =
            4.0 * (width * height / (1.0 + width * width + height * height).sqrt()).atan();
        Self {
            direction,
            right,
            up: direction.cross(right),
            half_extent,
            rgb,
            diffuse_weight: solid_angle / PI,
        }
    }

    fn lobe(&self, ray: Vec3, roughness: f32) -> f32 {
        let forward = ray.dot(self.direction);
        if forward <= 0.0 {
            return 0.0;
        }
        let spread = roughness * roughness;
        let footprint = [ray.dot(self.right).abs(), ray.dot(self.up).abs()];
        let (mut intensity, edge) = (1.0, 0.065 + spread);
        for (distance, extent) in footprint.into_iter().zip(self.half_extent) {
            let enlarged = extent + 0.75 * spread;
            let ramp = (0.5 + (enlarged - distance / forward) / edge).clamp(0.0, 1.0);
            intensity *= (extent / enlarged) * smoothstep(ramp);
        }
        intensity
    }

    fn add(&self, rgb: &mut [f32; 3], strength: f32) {
        for (channel, light) in rgb.iter_mut().zip(self.rgb) {
            *channel += light * strength;
        }
    }
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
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
