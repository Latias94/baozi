use baozi_core::{
    AlphaMode, BlendMode, Material, Primitive, ShadingModel, TexcoordValues, TextureBinding,
    TextureBlendOp, TextureRole,
};

use crate::EvalError;

use super::CoverageReport;
use super::albedo::{
    AlbedoTriangle, PrimitiveAlbedo, PrimitiveTexture, TriangleTexture, albedo_texture_binding,
    base_color, unit,
};
use super::clip::Barycentric;
use super::scene::SceneInput;
use super::topology::TriangleSource;

mod frames;
mod lighting;
mod samples;

use frames::FrameStreams;
pub(super) use frames::{CornerAttributes, FrameMorphs, FrameScratch};
use frames::{NormalMapFrame, SurfaceFrames};
use lighting::Brdf;
pub(super) use lighting::Studio;
pub(super) use samples::{MaterialSample, MaterialSamples};

const MAP_ROLES: [TextureRole; 4] = [
    TextureRole::MetallicRoughness,
    TextureRole::Normal,
    TextureRole::Emissive,
    TextureRole::Occlusion,
];

pub(super) fn texture_bindings(material: &Material) -> [Option<&TextureBinding>; 5] {
    let base = albedo_texture_binding(material);
    if material.shading_model == ShadingModel::Unlit {
        let emissive = material
            .binding(TextureRole::Emissive)
            .filter(|_| uses_emission(material));
        return [base, None, None, emissive, None];
    }
    let [mr, normal, emissive, occlusion] = MAP_ROLES.map(|role| material.binding(role));
    [base, mr, normal, emissive, occlusion]
}

fn uses_emission(material: &Material) -> bool {
    // glTF unlit retains emissive inputs for the source material's lit fallback.
    material.shading_model != ShadingModel::Unlit || material.source_index.is_none()
}

pub(super) struct PrimitiveShaded<'a> {
    base: PrimitiveAlbedo<'a>,
    maps: [Option<PrimitiveTexture<'a>>; 4],
    declared: [bool; 5],
    normal_map: Option<NormalMapFrame>,
    material: SurfaceMaterial,
    approximated: bool,
}

impl<'a> PrimitiveShaded<'a> {
    pub(super) fn new(
        input: &SceneInput<'a>,
        primitive: &'a Primitive,
        sample: MaterialSample,
        style: super::ShadingStyle,
    ) -> Self {
        let material = primitive.material.and_then(|id| input.scene.material(id));
        let bindings = material.map_or([None; 5], texture_bindings);
        let [base, mr, normal, emissive, occlusion] =
            bindings.map(|binding| binding.filter(|binding| binding.is_valid()));
        let base = base.copied().map(|binding| sample.base_binding(binding));
        let mut base = PrimitiveAlbedo::with_binding(input, primitive, material, base.as_ref());
        if sample.factor.is_some()
            && let Some(factor) = material.and_then(|material| base_color(material, sample.factor))
        {
            base.factor = factor.map(unit);
        }
        let maps = [mr, normal, emissive, occlusion].map(|binding| {
            binding.and_then(|binding| PrimitiveTexture::new(input, primitive, binding))
        });
        let normal_map = normal
            .filter(|binding| {
                maps[1].is_some()
                    && primitive.texcoord(binding.uv_set).is_some_and(|channel| {
                        !channel.values.is_empty()
                            && matches!(
                                channel.values,
                                TexcoordValues::Vec2(_) | TexcoordValues::Vec3(_)
                            )
                            && matches!(
                                channel.domain,
                                baozi_core::AttributeDomain::Vertex
                                    | baozi_core::AttributeDomain::Corner
                                    | baozi_core::AttributeDomain::Face
                            )
                    })
            })
            .map(NormalMapFrame::new);
        let surface_material = SurfaceMaterial::new(material, emissive, occlusion, sample, style);
        let approximated = material.map_or(primitive.material.is_some(), |material| {
            !matches!(
                material.shading_model,
                ShadingModel::Unlit | ShadingModel::PbrMetallicRoughness
            ) || (!surface_material.unlit && uses_unsupported_factors(material))
                || material.bindings.iter().any(|binding| {
                    if surface_material.unlit
                        && !(matches!(binding.role, TextureRole::BaseColor | TextureRole::Diffuse)
                            || (binding.role == TextureRole::Emissive && uses_emission(material)))
                    {
                        return false;
                    }
                    !matches!(
                        binding.blend_op,
                        TextureBlendOp::Replace | TextureBlendOp::Multiply
                    ) || !bindings
                        .iter()
                        .flatten()
                        .any(|&selected| std::ptr::eq(selected, binding))
                })
        });
        Self {
            base,
            maps,
            declared: bindings.map(|binding| binding.is_some()),
            normal_map,
            material: surface_material,
            approximated,
        }
    }

    pub(super) fn frame_streams(&self, primitive: &'a Primitive) -> FrameStreams<'a> {
        FrameStreams::new(primitive, !self.material.unlit, self.normal_map)
    }

    pub(super) fn triangle(
        &self,
        source: TriangleSource,
        frames: &CornerAttributes<'_>,
        coverage: &mut CoverageReport,
    ) -> Result<ShadedTriangle<'a>, EvalError> {
        let (base, _) = self
            .base
            .sample_triangle(source.face, source.corners, source.vertices);
        let maps = self.maps.each_ref().map(|map| {
            map.as_ref()
                .and_then(|map| map.triangle(source.face, source.corners, source.vertices))
        });
        let [_, mr, normal, emissive, occlusion] = self.declared;
        coverage.fallback_texture_triangles += usize::from(
            (self.declared[0] && !base.has_texture())
                || [mr, normal, emissive, occlusion]
                    .into_iter()
                    .zip(&maps)
                    .any(|(declared, map)| declared && map.is_none()),
        );
        let normal_map = self
            .normal_map
            .zip(maps[1].as_ref())
            .map(|(map, texture)| (map, texture.uv));
        let surface = if self.material.unlit {
            SurfaceFrames::flat(source.normal)
        } else {
            frames.surface(source, normal_map, coverage)?
        };
        let triangle = ShadedTriangle {
            base,
            maps,
            surface,
            material: self.material,
            normal_map: normal_map.map(|(map, _)| map),
        };
        coverage.approximated_material_triangles +=
            usize::from(self.approximated || triangle.blend_mode().is_some());
        Ok(triangle)
    }
}

pub(super) fn is_translucent(material: &Material, sample: MaterialSample) -> bool {
    blend_mode(sample.alpha_mode(material), sample.transmission(material)).is_some()
}

fn uses_unsupported_factors(material: &Material) -> bool {
    material
        .diffuse_transmission
        .is_some_and(|factors| factors.factor > 0.0)
        || material
            .specular
            .is_some_and(|factors| factors != Default::default())
        || material
            .sheen
            .is_some_and(|factors| factors.color.into_iter().any(|lane| lane > 0.0))
        || material
            .anisotropy
            .is_some_and(|factors| factors.strength > 0.0)
        || material
            .iridescence
            .is_some_and(|factors| factors.factor > 0.0)
}

fn blend_mode(alpha: AlphaMode, transmission: f32) -> Option<BlendMode> {
    match alpha {
        AlphaMode::Blend(mode) => Some(mode),
        _ if transmission > 0.0 => Some(BlendMode::Alpha),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct SurfaceMaterial {
    alpha: AlphaMode,
    unlit: bool,
    metallic: f32,
    roughness: f32,
    coat: [f32; 2],
    transmission: f32,
    dielectric: f32,
    emissive: [f64; 3],
    emissive_map_strength: f64,
    occlusion_strength: f32,
}

impl SurfaceMaterial {
    fn new(
        material: Option<&Material>,
        emissive: Option<&TextureBinding>,
        occlusion: Option<&TextureBinding>,
        sample: MaterialSample,
        style: super::ShadingStyle,
    ) -> Self {
        let mr = material.and_then(|material| material.pbr_metallic_roughness);
        let eta = material
            .and_then(|material| material.ior)
            .filter(|eta| eta.is_finite() && *eta >= 0.0)
            .map_or(1.5, f64::from);
        let reflectance = ((eta - 1.0) / (eta + 1.0)).powi(2) as f32;
        let matcap = style == super::ShadingStyle::Matcap;
        let base_emission = material
            .filter(|material| !matcap && uses_emission(material))
            .map_or([0.0; 3], |material| {
                let strength = nonnegative(material.emissive_strength);
                material
                    .emissive
                    .map(|factor| nonnegative(factor) * strength)
            });
        Self {
            alpha: material.map_or(AlphaMode::Opaque, |material| sample.alpha_mode(material)),
            unlit: !matcap
                && material.is_some_and(|material| material.shading_model == ShadingModel::Unlit),
            metallic: mr.map_or(0.0, |factors| unit(factors.metallic)),
            roughness: mr.map_or_else(
                || {
                    material
                        .and_then(|material| material.pbr_specular_glossiness)
                        .map_or(0.65, |factors| 1.0 - unit(factors.glossiness))
                },
                |factors| unit(factors.roughness),
            ),
            coat: material
                .and_then(|material| material.clearcoat)
                .map_or([0.0; 2], |coat| [unit(coat.factor), unit(coat.roughness)]),
            transmission: material.map_or(0.0, |material| sample.transmission(material)),
            dielectric: reflectance,
            emissive: base_emission,
            emissive_map_strength: emissive.map_or(1.0, |map| nonnegative(map.strength)),
            occlusion_strength: occlusion.map_or(0.0, |map| unit(map.strength)),
        }
    }
}

fn nonnegative(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value.max(0.0))
    } else {
        0.0
    }
}

pub(super) struct ShadedTriangle<'a> {
    base: AlbedoTriangle<'a>,
    maps: [Option<TriangleTexture<'a>>; 4],
    surface: SurfaceFrames,
    material: SurfaceMaterial,
    normal_map: Option<NormalMapFrame>,
}

pub(super) struct MaterialFragment {
    pub(super) rgb: [f32; 3],
    pub(super) opacity: f32,
    pub(super) reflected_fraction: f32,
    pub(super) unlit: bool,
}

impl ShadedTriangle<'_> {
    pub(super) fn clip(&mut self, weights: Barycentric) {
        self.base.clip(weights);
        for map in self.maps.iter_mut().flatten() {
            map.uv = weights.wide(map.uv);
        }
        self.surface.clip(weights);
    }

    pub(super) fn blend_mode(&self) -> Option<BlendMode> {
        blend_mode(self.material.alpha, self.material.transmission)
    }

    pub(super) fn record_sample(&mut self) -> bool {
        self.base.record_sample()
    }

    pub(super) fn used_tangent_fallback(&self) -> bool {
        self.surface.used_tangent_fallback
    }

    pub(super) fn fragment(
        &mut self,
        weights: [f64; 3],
        backface: bool,
        ghost: bool,
        studio: &Studio,
        sampled: &mut bool,
    ) -> Option<MaterialFragment> {
        let [red, green, blue, alpha] = self.base.rgba(weights, sampled);
        let material = self.material;
        let opacity = match material.alpha {
            AlphaMode::Mask { cutoff } if cutoff.is_finite() && alpha < cutoff => return None,
            AlphaMode::Blend(_) if alpha <= 0.0 => return None,
            AlphaMode::Blend(_) => alpha,
            _ => 1.0,
        };
        let base = [red, green, blue];
        let mut sample = |map: &Option<TriangleTexture<'_>>| {
            let color = map.as_ref().and_then(|map| map.sample(weights));
            *sampled |= color.is_some();
            color
        };
        let [mr, normal, emissive, ao] = self.maps.each_ref();
        let (rgb, reflected_fraction) = if material.unlit {
            (base, 1.0)
        } else {
            let [metal, rough, ..] = sample(mr).unwrap_or([1.0; 4]);
            let mapped = match self.normal_map {
                Some(map) => sample(normal).map(|sample| (map, sample)),
                None => None,
            };
            let normal = self.surface.normal(weights, mapped, backface);
            let occlusion = sample(ao).map_or(1.0, |sample| {
                1.0 + material.occlusion_strength * (sample[0] - 1.0)
            });
            let brdf = Brdf {
                base,
                metallic: material.metallic * metal,
                roughness: material.roughness * rough,
                dielectric: material.dielectric,
                coat: material.coat,
            };
            let lit = studio.shade(normal, &brdf, occlusion);
            // Approximate transmission with the composited background and a view Fresnel term.
            let dielectric_transmission = material.transmission * (1.0 - brdf.metallic);
            let reflected_fraction = if dielectric_transmission > 0.0 {
                1.0 - dielectric_transmission
                    * (1.0 - studio.reflectance(normal, material.dielectric))
            } else {
                1.0
            };
            (lit, reflected_fraction)
        };
        let emissive = sample(emissive)
            .map(|color| color.map(|lane| f64::from(lane) * material.emissive_map_strength))
            .unwrap_or([1.0; 4]);
        let rgb = std::array::from_fn(|i| {
            (f64::from(rgb[i]) + material.emissive[i] * emissive[i]).min(f64::from(f32::MAX)) as f32
        });
        let opacity = opacity * reflected_fraction;
        (opacity > 0.0).then(|| MaterialFragment {
            rgb: studio.tint(rgb, backface && !ghost && !self.base.double_sided),
            opacity,
            reflected_fraction,
            unlit: material.unlit,
        })
    }
}
