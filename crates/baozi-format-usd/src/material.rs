//! Lower UsdShade bindings through UsdPreviewSurface and supported MaterialX graphs.
//! Resolve texture coordinates against each primitive before sharing a Baozi
//! material, since the same named primvar can occupy different UV slots.

use std::collections::HashMap;
use std::hash::Hash;
use std::mem::size_of;

use baozi_core::{
    AlphaMode, BlendMode, ClearcoatFactors, Material, MaterialId, PbrMetallicRoughness,
    PbrSpecularGlossiness, Primitive, Scene, ShadingModel, SheenFactors, SpecularFactors,
    TextureBinding, TextureBlendOp, TextureChannel, TextureChannelSwizzle, TextureRole,
    TransmissionFactors,
};
use baozi_import::util::alloc::try_reserve_map;
use baozi_import::{
    AssetPath, DecodeBudget, ImageLoadPolicy, ImportContext, ImportError, ImportErrorKind,
};

use crate::layer::{Value, push};
use crate::stage::{Index, physics, prim_label};
use crate::{Files, copy_text};

mod image;
mod materialx;
mod network;
mod texture;

#[cfg(test)]
mod tests;

use network::{Network, Port, Signal};
use texture::{Output, Resources, Sample, SampleKey};

pub(crate) fn connected_image_filename<'layer>(
    node: usize,
    index: &Index<'layer, '_>,
    files: &Files<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<&'layer str>, ImportError> {
    let mut network = Network {
        index,
        files,
        ctx,
        report_losses: false,
    };
    match network.signal(node, "inputs:file") {
        Ok(Some(Signal::Value(literal))) => match literal.value {
            Value::Text(reference) if literal.property.type_name == "string" => {
                Ok(Some(reference.as_ref()))
            }
            _ => Ok(None),
        },
        Ok(_) => Ok(None),
        Err(error) if matches!(error.kind(), ImportErrorKind::InvalidData { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(Default)]
pub(crate) struct Materials {
    layers: HashMap<AssetPath, HashMap<Variant, MaterialId>>,
    materials_by_name: HashMap<String, MaterialId>,
    resources: Resources,
    default_double_sided: Option<MaterialId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Variant {
    material: Option<usize>,
    physics: Option<usize>,
    samples: [Option<SampleKey>; INPUTS.len()],
    double_sided: bool,
}

impl Materials {
    pub(crate) fn default_double_sided(
        &mut self,
        scene: &mut Scene,
        budget: &DecodeBudget,
    ) -> Result<MaterialId, ImportError> {
        if let Some(id) = self.default_double_sided {
            return Ok(id);
        }
        let id = MaterialId::try_from(scene.materials.len())
            .map_err(|_| crate::invalid("material IDs exceed u32"))?;
        let mut material = Material::default();
        material.double_sided = true;
        push(&mut scene.materials, material, budget)?;
        self.default_double_sided = Some(id);
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve(
        &mut self,
        surface: Option<(&str, &str)>,
        physical: Option<usize>,
        units: physics::Units,
        index: &Index<'_, '_>,
        files: &Files<'_>,
        primitive: &Primitive,
        double_sided: bool,
        scene: &mut Scene,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<MaterialId>, ImportError> {
        if surface.is_none() && physical.is_none() {
            return Ok(None);
        }
        ctx.check_cancelled()?;
        let mut network = Network {
            index,
            files,
            ctx,
            report_losses: true,
        };
        let target = surface_target(surface, &mut network)?;
        let physical = physical.or_else(|| {
            target.filter(|&row| physics::has_schema(index.nth(row), "PhysicsMaterialAPI"))
        });
        let prepared = match target {
            Some(row)
                if physical != Some(row)
                    || index
                        .nth(row)
                        .properties
                        .iter()
                        .any(|p| p.name.starts_with("outputs:")) =>
            {
                Prepared::read(row, primitive, &mut network)?
            }
            _ => None,
        };
        if prepared.is_none() && physical.is_none() {
            return Ok(None);
        }
        // Texture sampling and double-sidedness can vary by primitive even
        // when the binding resolves to the same Material prim.
        let key = Variant {
            material: target,
            physics: physical,
            samples: prepared.as_ref().map_or([None; INPUTS.len()], |prepared| {
                prepared.samples.map(|sample| sample.map(Sample::key))
            }),
            double_sided,
        };
        if let Some(&id) = self
            .layers
            .get(files.origin)
            .and_then(|layer| layer.get(&key))
        {
            return Ok(Some(id));
        }
        let row = target.or(physical).expect("a resolved material");
        let mut material = Material::default();
        material.name = Some(copy_text(prim_label(network.prim(row)), network.ctx)?);
        material.double_sided = double_sided;
        if let Some(physical) = physical {
            match physics::material(index.nth(physical), units) {
                Ok(value) => material.physics = value,
                Err(reason) => physics::omit(scene, network.ctx, index.path(physical), reason)?,
            }
        }
        let Some(Prepared {
            shader,
            model,
            specular,
            inputs,
            uniform: mut values,
            samples,
            controls,
        }) = prepared
        else {
            return self
                .store(row, material, key, &mut network, scene, budget)
                .map(Some);
        };
        let (cutoff, ior) = if let Some(controls) = controls {
            (controls.cutoff, controls.ior)
        } else {
            (
                network.scalar(shader, "inputs:opacityThreshold", 0.0)?,
                network.scalar(shader, "inputs:ior", 1.5)?,
            )
        };
        if ior < 0.0 {
            network.loss(
                shader,
                "usd.material_value",
                if model == Model::Standard {
                    "inputs:specular_IOR"
                } else {
                    "inputs:ior"
                },
                "negative IOR cannot be represented",
            )?;
        }
        material.ior = Some(ior.max(0.0));
        let mut bindings = [None; INPUTS.len()];
        for (slot, sample) in samples.into_iter().enumerate() {
            if (matches!(slot, COAT_ROUGHNESS | COAT_NORMAL)
                && values[COAT][0] == 0.0
                && bindings[COAT].is_none())
                || (slot == SHEEN_ROUGHNESS
                    && values[SHEEN_COLOR] == [0.0; 3]
                    && bindings[SHEEN_COLOR].is_none())
            {
                continue;
            }
            // Keep the uniform fallback until a sample produces a binding
            // under the active image policy.
            if let Some(sample) = sample
                && let Some(binding) =
                    self.resources
                        .binding(sample, &mut network, scene, budget)?
            {
                bindings[slot] = Some(binding);
                values[slot] = sample.factor;
            } else {
                values[slot] = inputs[slot].validate(shader, model, values[slot], &mut network)?;
            }
        }

        let [r, g, b] = values[DIFFUSE];
        let opacity = values[OPACITY][0];
        if cutoff > 0.0 {
            material.alpha_mode = AlphaMode::Mask { cutoff };
        } else if opacity < 1.0 || bindings[OPACITY].is_some() {
            if model != Model::Standard {
                let mode = if let Some(controls) = controls {
                    controls.opacity_mode
                } else {
                    network.text(shader, "inputs:opacityMode", "transparent")?
                };
                if mode != "presence" {
                    let reason = if mode == "transparent" {
                        "transparent opacity's specular response cannot be retained by alpha blending"
                    } else {
                        "unsupported opacity mode"
                    };
                    network.loss(shader, "usd.material_opacity", "inputs:opacityMode", reason)?;
                }
            }
            material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
        }
        if specular {
            material.shading_model = ShadingModel::PbrSpecularGlossiness;
            material.pbr_specular_glossiness = Some(PbrSpecularGlossiness {
                diffuse: [r, g, b, opacity],
                specular: values[SPECULAR],
                glossiness: 1.0 - values[ROUGHNESS][0],
            });
        } else {
            material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
                base_color: [r, g, b, opacity],
                metallic: values[METALLIC][0],
                roughness: values[ROUGHNESS][0],
            });
        }
        material.emissive = values[EMISSIVE];
        if values[COAT][0] > 0.0 || bindings[COAT].is_some() {
            material.clearcoat = Some(ClearcoatFactors {
                factor: values[COAT][0],
                roughness: values[COAT_ROUGHNESS][0],
            });
        }
        if model == Model::Standard {
            material.specular = Some(SpecularFactors {
                factor: values[SPECULAR_FACTOR][0],
                color: values[SPECULAR],
            });
            if values[SHEEN_COLOR] != [0.0; 3] || bindings[SHEEN_COLOR].is_some() {
                material.sheen = Some(SheenFactors {
                    color: values[SHEEN_COLOR],
                    roughness: values[SHEEN_ROUGHNESS][0],
                });
            }
            if values[TRANSMISSION][0] > 0.0 || bindings[TRANSMISSION].is_some() {
                material.transmission = Some(TransmissionFactors {
                    factor: values[TRANSMISSION][0],
                });
            }
        } else if material.clearcoat.is_some()
            && let Some(mut normal) = bindings[NORMAL]
        {
            normal.role = TextureRole::ClearcoatNormal;
            bindings[COAT_NORMAL] = Some(normal);
        }
        combine_texture_bindings(&mut bindings);
        material.bindings = budget.array(
            bindings.iter().flatten().count(),
            "OpenUSD material texture slots",
        )?;
        material.bindings.extend(bindings.into_iter().flatten());
        self.store(row, material, key, &mut network, scene, budget)
            .map(Some)
    }

    fn store(
        &mut self,
        row: usize,
        mut material: Material,
        key: Variant,
        network: &mut Network<'_, '_, '_, '_>,
        scene: &mut Scene,
        budget: &DecodeBudget,
    ) -> Result<MaterialId, ImportError> {
        crate::custom_properties::capture(
            network.prim(row),
            &mut material.metadata,
            budget,
            network.ctx,
        )?;
        let name = material.name.as_deref().unwrap_or_default();
        let equivalent = self
            .materials_by_name
            .get(name)
            .copied()
            .filter(|&id| scene[id] == material);
        let id = if let Some(id) = equivalent {
            id
        } else {
            let id = MaterialId::try_from(scene.materials.len()).map_err(|_| {
                network.invalid(row, "outputs:surface", "material index exceeds u32")
            })?;
            if !self.materials_by_name.contains_key(name) {
                reserve_entry(
                    &mut self.materials_by_name,
                    budget,
                    "OpenUSD material names",
                )?;
            }
            self.materials_by_name
                .insert(copy_text(name, network.ctx)?, id);
            push(&mut scene.materials, material, budget)?;
            id
        };
        let origin = network.files.origin;
        if !self.layers.contains_key(origin) {
            budget.charge_arrays(&[(origin.as_str().len(), 1)])?;
            reserve_entry(&mut self.layers, budget, "OpenUSD material layers")?;
            self.layers.insert(origin.clone(), HashMap::new());
        }
        let variants = self
            .layers
            .get_mut(origin)
            .expect("material layer registered");
        reserve_entry(variants, budget, "OpenUSD material variants")?;
        variants.insert(key, id);
        Ok(id)
    }
}

fn surface_target(
    surface: Option<(&str, &str)>,
    network: &mut Network<'_, '_, '_, '_>,
) -> Result<Option<usize>, ImportError> {
    let Some((owner, binding)) = surface else {
        return Ok(None);
    };
    let Some(target) = network.lookup(owner, binding)? else {
        let location = network.location();
        network.ctx.recover(
            "usd.material_binding",
            format!("OpenUSD {owner}.material:binding: cannot resolve {binding}"),
            Some(location),
        )?;
        return Ok(None);
    };
    if network.prim(target).type_name != "Material" {
        network.loss(
            target,
            "usd.material_binding",
            "material:binding",
            "binding target must be a Material prim",
        )?;
        return Ok(None);
    }
    Ok(Some(target))
}

const DIFFUSE: usize = 0;
const OPACITY: usize = 1;
const METALLIC: usize = 2;
const SPECULAR: usize = 3;
const ROUGHNESS: usize = 4;
const EMISSIVE: usize = 5;
const NORMAL: usize = 6;
const COAT: usize = 7;
const COAT_ROUGHNESS: usize = 8;
const DISPLACEMENT: usize = 10;
const PREVIEW_INPUT_COUNT: usize = 11;
const SPECULAR_FACTOR: usize = 11;
const SHEEN_COLOR: usize = 12;
const SHEEN_ROUGHNESS: usize = 13;
const TRANSMISSION: usize = 14;
const COAT_NORMAL: usize = 15;

fn combine_texture_bindings(bindings: &mut [Option<TextureBinding>; INPUTS.len()]) {
    // Packing inputs into a swizzle is valid only when they share the same
    // texture and UV mapping. Each packed binding evaluates one sample.
    if let (Some(mut color), Some(opacity)) = (bindings[DIFFUSE], bindings[OPACITY])
        && opacity.swizzle == TextureChannelSwizzle::ALPHA
        && opacity.strength == 1.0
        && same_sampling(&color, &opacity)
        && let &[red, green, blue] = color.swizzle.as_slice()
    {
        color.swizzle = TextureChannelSwizzle::Four([red, green, blue, TextureChannel::Alpha]);
        if opacity.blend_op == TextureBlendOp::Multiply {
            color.blend_op = TextureBlendOp::Multiply;
        }
        bindings[DIFFUSE] = Some(color);
        bindings[OPACITY] = None;
    }

    if let (Some(mut metallic), Some(roughness)) = (bindings[METALLIC], bindings[ROUGHNESS])
        && metallic.color_interpretation == roughness.color_interpretation
        && metallic.strength == roughness.strength
        && same_sampling(&metallic, &roughness)
        && let (&[metallic_channel], &[roughness_channel]) =
            (metallic.swizzle.as_slice(), roughness.swizzle.as_slice())
    {
        metallic.role = TextureRole::MetallicRoughness;
        metallic.swizzle = TextureChannelSwizzle::Two([metallic_channel, roughness_channel]);
        if roughness.blend_op == TextureBlendOp::Multiply {
            metallic.blend_op = TextureBlendOp::Multiply;
        }
        bindings[METALLIC] = Some(metallic);
        bindings[ROUGHNESS] = None;
    }
}

fn same_sampling(left: &TextureBinding, right: &TextureBinding) -> bool {
    left.texture == right.texture
        && left.uv_set == right.uv_set
        && left.transform == right.transform
}

const INPUTS: [Input; 16] = [
    Input::color("inputs:diffuseColor", TextureRole::BaseColor, [0.18; 3]),
    Input::scalar("inputs:opacity", TextureRole::Opacity, 1.0),
    Input::scalar("inputs:metallic", TextureRole::Metallic, 0.0),
    Input::color("inputs:specularColor", TextureRole::SpecularColor, [0.0; 3]),
    Input::scalar("inputs:roughness", TextureRole::Roughness, 0.5),
    Input::color("inputs:emissiveColor", TextureRole::Emissive, [0.0; 3]),
    Input::color("inputs:normal", TextureRole::Normal, [0.0, 0.0, 1.0]),
    Input::scalar("inputs:clearcoat", TextureRole::Clearcoat, 0.0),
    Input::scalar(
        "inputs:clearcoatRoughness",
        TextureRole::ClearcoatRoughness,
        0.01,
    ),
    Input::scalar("inputs:occlusion", TextureRole::Occlusion, 1.0),
    Input::scalar("inputs:displacement", TextureRole::Displacement, 0.0),
    Input::scalar("inputs:specular", TextureRole::SpecularFactor, 1.0),
    Input::color("inputs:sheen_color", TextureRole::SheenColor, [0.0; 3]),
    Input::scalar("inputs:sheen_roughness", TextureRole::SheenRoughness, 0.3),
    Input::scalar("inputs:transmission", TextureRole::Transmission, 0.0),
    Input::color(
        "inputs:coat_normal",
        TextureRole::ClearcoatNormal,
        [0.0, 0.0, 1.0],
    ),
];

#[derive(Clone, Copy)]
struct Input {
    name: &'static str,
    role: TextureRole,
    rgb: bool,
    fallback: [f32; 3],
}

impl Input {
    const fn color(name: &'static str, role: TextureRole, fallback: [f32; 3]) -> Self {
        Self {
            name,
            role,
            rgb: true,
            fallback,
        }
    }

    const fn scalar(name: &'static str, role: TextureRole, fallback: f32) -> Self {
        Self {
            name,
            role,
            rgb: false,
            fallback: [fallback; 3],
        }
    }

    fn has_constant(self) -> bool {
        !matches!(
            self.role,
            TextureRole::Normal
                | TextureRole::ClearcoatNormal
                | TextureRole::Displacement
                | TextureRole::Occlusion
        )
    }

    fn value(
        self,
        node: usize,
        value: Option<&crate::layer::Value<'_>>,
        network: &Network<'_, '_, '_, '_>,
    ) -> Result<[f32; 3], ImportError> {
        match value {
            Some(value) if self.rgb => network.vector(node, self.name, value),
            Some(value) => network
                .number(node, self.name, value)
                .map(|value| [value; 3]),
            None => Ok(self.fallback),
        }
    }

    fn validate(
        self,
        node: usize,
        model: Model,
        value: [f32; 3],
        network: &mut Network<'_, '_, '_, '_>,
    ) -> Result<[f32; 3], ImportError> {
        let projected = self.project(model, value);
        if value != projected {
            network.loss(
                node,
                "usd.material_value",
                self.name,
                "authored constant cannot be represented by this material input",
            )?;
        }
        Ok(projected)
    }

    fn project(self, model: Model, value: [f32; 3]) -> [f32; 3] {
        if !self.has_constant() {
            self.fallback
        } else if self.role == TextureRole::Emissive
            || (model == Model::Standard && self.role == TextureRole::SpecularColor)
        {
            value.map(|lane| lane.max(0.0))
        } else {
            value.map(|lane| lane.clamp(0.0, 1.0))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Preview,
    MaterialXPreview,
    Standard,
}

#[derive(Clone, Copy)]
struct MaterialXControls {
    ior: f32,
    cutoff: f32,
    opacity_mode: &'static str,
}

struct Prepared<'layer> {
    shader: usize,
    model: Model,
    specular: bool,
    inputs: [Input; INPUTS.len()],
    uniform: [[f32; 3]; INPUTS.len()],
    samples: [Option<Sample<'layer>>; INPUTS.len()],
    controls: Option<MaterialXControls>,
}

impl<'layer> Prepared<'layer> {
    fn new(shader: usize, model: Model) -> Self {
        Self {
            shader,
            model,
            specular: false,
            inputs: INPUTS,
            uniform: INPUTS.map(|input| input.fallback),
            samples: [None; INPUTS.len()],
            controls: None,
        }
    }

    fn read(
        target: usize,
        primitive: &Primitive,
        network: &mut Network<'_, 'layer, '_, '_>,
    ) -> Result<Option<Self>, ImportError> {
        // The MaterialX render context takes precedence over the universal
        // terminal, which can also connect to a supported MaterialX shader.
        for terminal in ["outputs:mtlx:surface", "outputs:surface"] {
            let (signal, depth) = network.trace(target, terminal, 0)?;
            let Some(Signal::Output(port)) = signal else {
                if terminal == "outputs:surface" || network.authored(target, terminal)?.1.is_some()
                {
                    network.loss(
                        target,
                        "usd.material_surface",
                        terminal,
                        "material has no supported surface output",
                    )?;
                }
                continue;
            };
            let model = match (network.shader(port.node)?, port.name) {
                (Some("UsdPreviewSurface"), "outputs:surface") if terminal == "outputs:surface" => {
                    return Self::read_preview(target, port.node, primitive, network).map(Some);
                }
                (Some("ND_standard_surface_surfaceshader"), "outputs:out") => Some(Model::Standard),
                (Some("ND_UsdPreviewSurface_surfaceshader"), "outputs:out") => {
                    Some(Model::MaterialXPreview)
                }
                _ => None,
            };
            if let Some(model) = model {
                return materialx::read(
                    target, terminal, port.node, depth, model, primitive, network,
                )
                .map(Some);
            }
            network.loss(
                port.node,
                "usd.material_surface",
                port.name,
                "unsupported shader or output for this surface context",
            )?;
        }
        Ok(None)
    }

    fn read_preview(
        target: usize,
        shader: usize,
        primitive: &Primitive,
        network: &mut Network<'_, 'layer, '_, '_>,
    ) -> Result<Self, ImportError> {
        let specular = match network.scalar(shader, "inputs:useSpecularWorkflow", 0.0)? {
            0.0 => false,
            1.0 => true,
            _ => {
                network.loss(
                    shader,
                    "usd.material_value",
                    "inputs:useSpecularWorkflow",
                    "expected workflow selector 0 or 1",
                )?;
                false
            }
        };
        let displacement = match network.signal(target, "outputs:displacement")? {
            Some(Signal::Output(Port {
                node,
                name: "outputs:displacement",
            })) if node == shader => true,
            Some(_) => {
                network.loss(
                    target,
                    "usd.material_connection",
                    "outputs:displacement",
                    "expected the Preview Surface displacement output",
                )?;
                false
            }
            None => false,
        };
        if network.authored(target, "outputs:volume")?.1.is_some() {
            network.loss(
                target,
                "usd.material_connection",
                "outputs:volume",
                "volume shading is outside this profile",
            )?;
        }
        let mut prepared = Self::new(shader, Model::Preview);
        prepared.specular = specular;
        let skip_images = network.ctx.image_load_policy() == ImageLoadPolicy::Skip;
        for (slot, mut input) in INPUTS.into_iter().take(PREVIEW_INPUT_COUNT).enumerate() {
            network.ctx.check_cancelled()?;
            if matches!((slot, specular), (METALLIC, true) | (SPECULAR, false))
                || slot == DISPLACEMENT && !displacement
                || slot == COAT_ROUGHNESS && !prepared.active(COAT)
            {
                continue;
            }
            if slot == DIFFUSE && specular {
                input.role = TextureRole::Diffuse;
            }
            prepared.inputs[slot] = input;
            match network.signal(shader, input.name)? {
                Some(Signal::Output(port)) => {
                    if let Some(output) = Output::from_port(port.name, input.rgb)
                        && network.shader(port.node)? == Some("UsdUVTexture")
                    {
                        if !skip_images || input.has_constant() {
                            (prepared.uniform[slot], prepared.samples[slot]) =
                                Sample::read(port, input.role, output, primitive, network)?;
                        }
                    } else {
                        network.loss(
                            shader,
                            "usd.material_connection",
                            input.name,
                            "expected a matching UsdUVTexture output",
                        )?;
                        prepared.uniform[slot] = input.value(
                            shader,
                            network.authored(shader, input.name)?.0,
                            network,
                        )?;
                    }
                }
                Some(Signal::Value(literal)) => {
                    prepared.uniform[slot] = input.value(shader, Some(literal.value), network)?
                }
                None => {}
            }
        }
        Ok(prepared)
    }

    fn active(&self, slot: usize) -> bool {
        self.samples[slot].is_some() || self.uniform[slot] != [0.0; 3]
    }
}

fn reserve_entry<K: Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    budget: &DecodeBudget,
    resource: &'static str,
) -> Result<(), ImportError> {
    if map.len() == map.capacity() {
        let buckets = map
            .capacity()
            .max(4)
            .checked_mul(3)
            .ok_or_else(|| ImportError::allocation(resource, 1))?;
        budget.charge_arrays(&[(buckets, size_of::<(K, V)>() + 1)])?;
        try_reserve_map(map, 1, resource)?;
    }
    Ok(())
}
