use baozi_core::AlphaMode;

use super::{Decal, ModelError, SurfaceBaker, invalid};
use crate::ModelLedger;
use crate::csg::CsgControl;
use crate::ops::surface_atlas::{SurfaceColor, SurfaceTriangle, Texel, interpolate_uv};
use crate::recipe::{CavityAoSpec, DecalPattern, EdgeWearSpec, RoughnessNoiseSpec};

pub(super) enum Style<'a> {
    Bake {
        baker: SurfaceBaker,
        wear: Option<EdgeWearSpec>,
        ao: Option<CavityAoSpec>,
        noise: Option<RoughnessNoiseSpec>,
    },
    Decal {
        decal: Decal<'a>,
        pattern: &'a DecalPattern,
    },
}

impl Style<'_> {
    pub(super) fn apply(
        &self,
        (texel, triangle, resolution): (&Texel, &SurfaceTriangle, u32),
        color: &mut SurfaceColor,
        ink_material: (AlphaMode, bool),
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        match self {
            Self::Bake {
                baker,
                wear,
                ao,
                noise,
            } => {
                let [wear_blend, visibility] = baker.sample(
                    texel.triangle,
                    texel.position,
                    triangle.normal,
                    texel.pixel,
                    ledger,
                    control,
                )?;
                if let Some(wear) = wear {
                    for (channel, exposed) in color.base[..3].iter_mut().zip(wear.wear_color) {
                        *channel += (exposed - *channel) * wear_blend;
                    }
                    color.orm[1] += (wear.wear_roughness - color.orm[1]) * wear_blend;
                    color.orm[2] += (wear.wear_metallic - color.orm[2]) * wear_blend;
                }
                if let Some(ao) = ao {
                    color.orm[0] *= visibility;
                    let dirt = 1.0 - visibility;
                    for channel in &mut color.base[..3] {
                        *channel *= 1.0 - dirt * ao.ao_darkening;
                    }
                    color.orm[1] += dirt * ao.ao_roughness_boost;
                }
                if let Some(noise) = noise {
                    ledger.charge_bake_work(noise.octaves as usize)?;
                    let [u, v] = interpolate_uv(triangle.uv0, texel.weights);
                    let t = crate::texture::perlin_fbm(
                        u,
                        v,
                        noise.scale,
                        noise.octaves,
                        noise.persistence_bp,
                        noise.seed,
                    );
                    color.orm[1] += (2.0 * t as f32 - 1.0) * noise.amplitude;
                }
            }
            Self::Decal { decal, .. } => {
                let Some(over) = decal.sample(
                    texel.position,
                    triangle.normal,
                    Some((triangle, resolution)),
                    ledger,
                    control,
                )?
                else {
                    return Ok(false);
                };
                if over[3] == 0.0 {
                    return Ok(false);
                }
                color.base = source_over(color.base, over, ink_material.0);
                if ink_material.1 || color.orm[2] > 0.05 {
                    color.orm[1] += (0.45 - color.orm[1]) * over[3];
                    color.orm[2] *= 1.0 - over[3];
                }
            }
        }
        Ok(true)
    }
}

pub(super) fn validate_roughness(spec: &RoughnessNoiseSpec) -> Result<(), ModelError> {
    if !(1..=256).contains(&spec.scale)
        || !(1..=6).contains(&spec.octaves)
        || !(100..=900).contains(&spec.persistence_bp)
        || !(0.0..=1.0).contains(&spec.amplitude)
    {
        return Err(invalid(
            "micro roughness requires valid fBm parameters and amplitude in [0, 1]",
        ));
    }
    Ok(())
}

fn source_over(base: [f32; 4], over: [f32; 4], mode: AlphaMode) -> [f32; 4] {
    let opaque = mode == AlphaMode::Opaque;
    let base_alpha = if opaque { 1.0 } else { base[3] };
    let remaining = base_alpha * (1.0 - over[3]);
    let alpha = if opaque { 1.0 } else { over[3] + remaining };
    let mut combined = over;
    for i in 0..3 {
        combined[i] = (over[i] * over[3] + base[i] * remaining) / alpha;
    }
    combined[3] = alpha;
    combined
}
