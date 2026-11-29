use std::collections::HashMap;
use std::hash::Hash;
use std::mem::size_of;

use baozi_core::{
    AlphaMode, BlendMode, ClearcoatFactors, Material, MaterialId, PbrMetallicRoughness,
    PbrSpecularGlossiness, Primitive, Scene, ShadingModel, TextureBinding, TextureBlendOp,
    TextureChannel, TextureChannelSwizzle, TextureRole,
};
use baozi_import::{
    AssetPath, DecodeBudget, ImageLoadPolicy, ImportContext, ImportError, try_reserve_map,
};

use crate::layer::push;
use crate::stage::Index;
use crate::{Files, copy_text};

mod image;
mod network;
mod texture;

#[cfg(test)]
mod tests;

use network::{Network, Port, Signal};
use texture::{Output, Resources, Sample};

#[derive(Default)]
pub(crate) struct Materials {
    layers: HashMap<AssetPath, HashMap<Variant, MaterialId>>,
    resources: Resources,
    default_double_sided: Option<MaterialId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Variant {
    material: usize,
    coordinates: [Option<(u32, bool)>; INPUTS.len()],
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
        push(
            &mut scene.materials,
            Material {
                double_sided: true,
                ..Material::default()
            },
            budget,
        )?;
        self.default_double_sided = Some(id);
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve(
        &mut self,
        binding: &str,
        owner_path: &str,
        index: &Index<'_, '_>,
        files: &Files<'_>,
        primitive: &Primitive,
        double_sided: bool,
        scene: &mut Scene,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<MaterialId>, ImportError> {
        ctx.check_cancelled()?;
        let mut network = Network { index, files, ctx };
        let Some(target) = network.lookup(owner_path, binding)? else {
            let location = network.location();
            network.ctx.recover(
                "usd.material_binding",
                format!("OpenUSD {owner_path}.material:binding: cannot resolve {binding}"),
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
        let Some(Prepared {
            shader,
            specular,
            uniform,
            samples,
        }) = Prepared::read(target, primitive, &mut network)?
        else {
            return Ok(None);
        };
        let key = Variant {
            material: target,
            coordinates: samples.map(|sample| sample.map(Sample::uv_key)),
            double_sided,
        };
        if let Some(&id) = self
            .layers
            .get(files.origin)
            .and_then(|layer| layer.get(&key))
        {
            return Ok(Some(id));
        }
        let cutoff = network.scalar(shader, "inputs:opacityThreshold", 0.0)?;
        let ior = network.scalar(shader, "inputs:ior", 1.5)?;
        if ior < 0.0 {
            network.loss(
                shader,
                "usd.material_value",
                "inputs:ior",
                "negative IOR cannot be represented",
            )?;
        }
        let mut material = Material {
            name: Some(copy_text(&network.prim(target).name, network.ctx)?),
            ior: Some(ior.max(0.0)),
            double_sided,
            ..Material::default()
        };
        let mut values = uniform;
        let mut bindings = [None; INPUTS.len()];
        for (slot, sample) in samples.into_iter().enumerate() {
            if slot == COAT_ROUGHNESS && values[COAT][0] == 0.0 && bindings[COAT].is_none() {
                continue;
            }
            if let Some(sample) = sample
                && let Some(binding) =
                    self.resources
                        .binding(sample, &mut network, scene, budget)?
            {
                bindings[slot] = Some(binding);
                values[slot] = sample.factor;
            } else {
                values[slot] = INPUTS[slot].validate(shader, values[slot], &mut network)?;
            }
        }

        let [r, g, b] = values[DIFFUSE];
        let opacity = values[OPACITY][0];
        if cutoff > 0.0 {
            material.alpha_mode = AlphaMode::Mask { cutoff };
        } else if opacity < 1.0 || bindings[OPACITY].is_some() {
            let mode = network.text(shader, "inputs:opacityMode", "transparent")?;
            if mode != "presence" {
                let reason = if mode == "transparent" {
                    "transparent opacity's specular response cannot be retained by alpha blending"
                } else {
                    "unsupported opacity mode"
                };
                network.loss(shader, "usd.material_opacity", "inputs:opacityMode", reason)?;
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
        let coat_normal = bindings[NORMAL]
            .filter(|_| material.clearcoat.is_some())
            .map(|mut normal| {
                normal.role = TextureRole::ClearcoatNormal;
                normal
            });
        combine_texture_bindings(&mut bindings);
        material.bindings = budget.array(
            bindings.iter().flatten().count() + usize::from(coat_normal.is_some()),
            "OpenUSD material texture slots",
        )?;
        material.bindings.extend(bindings.into_iter().flatten());
        material.bindings.extend(coat_normal);
        let id = MaterialId::try_from(scene.materials.len()).map_err(|_| {
            network.invalid(target, "outputs:surface", "material index exceeds u32")
        })?;
        if !self.layers.contains_key(files.origin) {
            budget.charge_arrays(&[(files.origin.as_str().len(), 1)])?;
            reserve_entry(&mut self.layers, budget, "OpenUSD material layers")?;
            self.layers.insert(files.origin.clone(), HashMap::new());
        }
        let variants = self
            .layers
            .get_mut(files.origin)
            .expect("material layer registered");
        reserve_entry(variants, budget, "OpenUSD material variants")?;
        push(&mut scene.materials, material, budget)?;
        variants.insert(key, id);
        Ok(Some(id))
    }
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

fn combine_texture_bindings(bindings: &mut [Option<TextureBinding>; INPUTS.len()]) {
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

const INPUTS: [Input; 11] = [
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
            TextureRole::Normal | TextureRole::Displacement | TextureRole::Occlusion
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
        value: [f32; 3],
        network: &mut Network<'_, '_, '_, '_>,
    ) -> Result<[f32; 3], ImportError> {
        let projected = if !self.has_constant() {
            self.fallback
        } else if self.role == TextureRole::Emissive {
            value.map(|lane| lane.max(0.0))
        } else {
            value.map(|lane| lane.clamp(0.0, 1.0))
        };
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
}

struct Prepared<'layer> {
    shader: usize,
    specular: bool,
    uniform: [[f32; 3]; INPUTS.len()],
    samples: [Option<Sample<'layer>>; INPUTS.len()],
}

impl<'layer> Prepared<'layer> {
    fn read(
        target: usize,
        primitive: &Primitive,
        network: &mut Network<'_, 'layer, '_, '_>,
    ) -> Result<Option<Self>, ImportError> {
        let Some(Signal::Output(Port {
            node: shader,
            name: "outputs:surface",
        })) = network.signal(target, "outputs:surface")?
        else {
            network.loss(
                target,
                "usd.material_surface",
                "outputs:surface",
                "material has no universal Preview Surface output",
            )?;
            return Ok(None);
        };
        if network.shader(shader)? != Some("UsdPreviewSurface") {
            network.loss(
                shader,
                "usd.material_surface",
                "info:id",
                "expected a UsdPreviewSurface shader",
            )?;
            return Ok(None);
        }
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
        let mut uniform = INPUTS.map(|input| input.fallback);
        let mut samples = [None; INPUTS.len()];
        let skip_images = network.ctx.image_load_policy() == ImageLoadPolicy::Skip;
        for (slot, mut input) in INPUTS.into_iter().enumerate() {
            network.ctx.check_cancelled()?;
            if matches!((slot, specular), (METALLIC, true) | (SPECULAR, false))
                || slot == DISPLACEMENT && !displacement
                || slot == COAT_ROUGHNESS && uniform[COAT][0] == 0.0 && samples[COAT].is_none()
            {
                continue;
            }
            if slot == DIFFUSE && specular {
                input.role = TextureRole::Diffuse;
            }
            match network.signal(shader, input.name)? {
                Some(Signal::Output(port)) => {
                    if let Some(output) = Output::from_port(port.name, input.rgb)
                        && network.shader(port.node)? == Some("UsdUVTexture")
                    {
                        if !skip_images || input.has_constant() {
                            (uniform[slot], samples[slot]) =
                                Sample::read(port, input.role, output, primitive, network)?;
                        }
                    } else {
                        network.loss(
                            shader,
                            "usd.material_connection",
                            input.name,
                            "expected a matching UsdUVTexture output",
                        )?;
                        uniform[slot] = input.value(
                            shader,
                            network.authored(shader, input.name)?.0,
                            network,
                        )?;
                    }
                }
                Some(Signal::Value(value)) => {
                    uniform[slot] = input.value(shader, Some(value), network)?
                }
                None => {}
            }
        }
        Ok(Some(Self {
            shader,
            specular,
            uniform,
            samples,
        }))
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
