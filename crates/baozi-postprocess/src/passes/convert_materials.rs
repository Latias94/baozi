use baozi_core::{
    AlphaMode, BlendMode, Material, PbrMetallicRoughness, Scene, ShadingModel, TextureRole,
};

use super::topology::checkpoint;
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Fits metallic-roughness factors for primary specular-glossiness and legacy Phong materials.
///
/// Specular-glossiness uses the Khronos glTF `KHR_materials_pbrSpecularGlossiness`
/// workflow-conversion example on the linear factors.
/// Phong-style materials (including imported Blinn-Phong) use the same diffuse/specular fit with
/// bounded colors and approximate roughness `sqrt(2 / (shininess + 2))`. The fit preserves
/// opacity, promotes fractional legacy opacity to straight-alpha blending on opaque materials,
/// and omits legacy ambient reflection. Existing mask or blend settings are retained.
///
/// This is a factor conversion, not a texture bake. Non-equivalent texture bindings are retained
/// under their original roles and reported via `material.texture_conversion_unsupported`.
/// Applying these textures in a metallic-roughness shader requires a separate bake or a shader
/// that understands the source roles. The fit replaces any fallback metallic-roughness factors
/// on a converted material. Existing bindings and independent material lobes are not rewritten.
/// Materials using other primary models and animation pointers are left unchanged.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertMaterialsToMetallicRoughness;

impl PostProcessPass for ConvertMaterialsToMetallicRoughness {
    fn name(&self) -> &'static str {
        "convert_materials_to_metallic_roughness"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        for (index, material) in scene.materials.iter_mut().enumerate() {
            context.check_cancelled()?;
            let legacy = match material.shading_model {
                ShadingModel::PbrSpecularGlossiness => false,
                ShadingModel::LegacyPhong => true,
                _ => continue,
            };
            if !material.is_valid() {
                return Err(PostProcessError::invalid(format!(
                    "materials[{index}] has invalid material factors or texture bindings"
                )));
            }
            let (code, approximation) = if legacy {
                convert_legacy(material);
                (
                    "material.legacy_approximation",
                    "fitted Phong-style factors to metallic-roughness. Legacy ambient is not represented and diffuse/specular colors are bounded to [0, 1]",
                )
            } else {
                let source = material.pbr_specular_glossiness.take().unwrap_or_default();
                material.pbr_metallic_roughness = Some(fit_factors(
                    source.diffuse,
                    source.specular,
                    1.0 - source.glossiness,
                ));
                (
                    "material.specular_glossiness_approximation",
                    "fitted specular-glossiness factors to metallic-roughness",
                )
            };
            material.shading_model = ShadingModel::PbrMetallicRoughness;
            context.warn_with_code(
                self.name(),
                code,
                format!("materials[{index}]: {approximation}"),
            );
            for (binding_index, binding) in material.bindings.iter().enumerate() {
                checkpoint(Some(context), binding_index)?;
                if matches!(
                    binding.role,
                    TextureRole::Diffuse
                        | TextureRole::Specular
                        | TextureRole::SpecularGlossiness
                        | TextureRole::Glossiness
                        | TextureRole::Ambient
                        | TextureRole::Opacity
                        | TextureRole::Shininess
                ) {
                    context.warn_with_code(
                        self.name(),
                        "material.texture_conversion_unsupported",
                        format!(
                            "materials[{index}].bindings[{binding_index}]: retained {:?} in its source role because it has no equivalent metallic-roughness binding",
                            binding.role
                        ),
                    );
                }
            }
        }
        Ok(())
    }
}

fn convert_legacy(material: &mut Material) {
    let source = material.legacy.take().unwrap_or_default();
    let [red, green, blue] = source.diffuse.map(|channel| channel.min(1.0));
    material.pbr_metallic_roughness = Some(fit_factors(
        [red, green, blue, source.opacity],
        source.specular.map(|channel| channel.min(1.0)),
        (2.0 / (f64::from(source.shininess) + 2.0)).sqrt() as f32,
    ));
    if source.opacity < 1.0 && material.alpha_mode == AlphaMode::Opaque {
        material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    }
    if material.emissive == [0.0; 3] {
        material.emissive = source.emissive;
    }
    material.ior = material.ior.or(source.optical_density);
}

fn fit_factors(
    [red, green, blue, alpha]: [f32; 4],
    specular: [f32; 3],
    roughness: f32,
) -> PbrMetallicRoughness {
    const DIELECTRIC: f64 = 0.04;
    const EPSILON: f64 = 1e-6;

    let diffuse = [red, green, blue].map(f64::from);
    let specular = specular.map(f64::from);
    let diffuse_scale = (1.0 - specular.into_iter().fold(0.0, f64::max)) / (1.0 - DIELECTRIC);
    let specular_brightness = brightness(specular);
    let metallic = if specular_brightness < DIELECTRIC {
        0.0
    } else {
        let linear = brightness(diffuse) * diffuse_scale + specular_brightness - 2.0 * DIELECTRIC;
        let constant = DIELECTRIC - specular_brightness;
        let discriminant = (linear * linear - 4.0 * DIELECTRIC * constant).max(0.0);
        ((discriminant.sqrt() - linear) / (2.0 * DIELECTRIC)).clamp(0.0, 1.0)
    };
    let dielectric_weight = 1.0 - metallic;
    let specular_weight = metallic * metallic;
    let [red, green, blue] = std::array::from_fn(|channel| {
        let diffuse_color = diffuse[channel] * diffuse_scale / dielectric_weight.max(EPSILON);
        let specular_color =
            (specular[channel] - DIELECTRIC * dielectric_weight) / metallic.max(EPSILON);
        (diffuse_color * (1.0 - specular_weight) + specular_color * specular_weight).clamp(0.0, 1.0)
            as f32
    });
    PbrMetallicRoughness {
        base_color: [red, green, blue, alpha],
        metallic: metallic as f32,
        roughness,
    }
}

fn brightness([red, green, blue]: [f64; 3]) -> f64 {
    (0.299 * red * red + 0.587 * green * green + 0.114 * blue * blue).sqrt()
}
