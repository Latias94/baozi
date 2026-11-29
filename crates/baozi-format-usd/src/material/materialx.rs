//! MaterialX 1.39.3 Standard Surface and USD Preview Surface projection from Sdf shader networks.

use baozi_core::{Primitive, TextureRole};
use baozi_import::ImportError;

use super::{
    COAT, COAT_NORMAL, COAT_ROUGHNESS, DIFFUSE, EMISSIVE, INPUTS, Input, METALLIC,
    MaterialXControls, Model, NORMAL, OPACITY, PREVIEW_INPUT_COUNT, Prepared, ROUGHNESS,
    SHEEN_COLOR, SHEEN_ROUGHNESS, SPECULAR, SPECULAR_FACTOR, TRANSMISSION,
    network::Network,
    texture::{Output, Sample},
};

mod graph;
mod sampling;

use graph::{Datum, Graph, Kind, Number, Source};

pub(super) fn read<'layer>(
    target: usize,
    terminal: &str,
    shader: usize,
    depth: usize,
    model: Model,
    primitive: &Primitive,
    network: &mut Network<'_, 'layer, '_, '_>,
) -> Result<Prepared<'layer>, ImportError> {
    let outputs = if terminal == "outputs:mtlx:surface" {
        ["outputs:mtlx:displacement", "outputs:mtlx:volume"]
    } else {
        ["outputs:displacement", "outputs:volume"]
    };
    for output in outputs {
        if network.authored(target, output)?.1.is_some() {
            network.loss(
                target,
                "usd.material_connection",
                output,
                "only the MaterialX surface terminal can be represented",
            )?;
        }
    }
    let mut graph = Graph::new(network, primitive, shader, depth);
    let mut prepared = Prepared::new(shader, model);
    if model == Model::Standard {
        standard(&mut prepared, &mut graph)?;
    } else {
        preview(&mut prepared, &mut graph)?;
    }
    Ok(prepared)
}

fn standard<'layer>(
    prepared: &mut Prepared<'layer>,
    graph: &mut Graph<'_, '_, 'layer, '_, '_>,
) -> Result<(), ImportError> {
    let shader = prepared.shader;
    let [ior, ..] = graph.uniform(shader, "inputs:specular_IOR", Kind::Float, [1.5; 3])?;
    prepared.controls = Some(MaterialXControls {
        ior,
        cutoff: 0.0,
        opacity_mode: "presence",
    });

    for (slot, input, kind) in [
        (
            OPACITY,
            Input::color("inputs:opacity", TextureRole::Opacity, [1.0; 3]),
            Kind::Color3,
        ),
        (
            METALLIC,
            Input::scalar("inputs:metalness", TextureRole::Metallic, 0.0),
            Kind::Float,
        ),
        (
            SPECULAR,
            Input::color(
                "inputs:specular_color",
                TextureRole::SpecularColor,
                [1.0; 3],
            ),
            Kind::Color3,
        ),
        (SPECULAR_FACTOR, INPUTS[SPECULAR_FACTOR], Kind::Float),
        (
            ROUGHNESS,
            Input::scalar("inputs:specular_roughness", TextureRole::Roughness, 0.2),
            Kind::Float,
        ),
        (NORMAL, INPUTS[NORMAL], Kind::Vector3),
        (
            COAT,
            Input::scalar("inputs:coat", TextureRole::Clearcoat, 0.0),
            Kind::Float,
        ),
        (TRANSMISSION, INPUTS[TRANSMISSION], Kind::Float),
    ] {
        read_slot(prepared, graph, slot, input, kind)?;
    }
    if prepared.active(COAT) {
        let roughness = Input::scalar(
            "inputs:coat_roughness",
            TextureRole::ClearcoatRoughness,
            0.1,
        );
        read_slot(prepared, graph, COAT_ROUGHNESS, roughness, Kind::Float)?;
        read_slot(
            prepared,
            graph,
            COAT_NORMAL,
            INPUTS[COAT_NORMAL],
            Kind::Vector3,
        )?;
    }

    for (slot, input, weight, default) in [
        (
            DIFFUSE,
            Input::color("inputs:base_color", TextureRole::BaseColor, [0.8; 3]),
            "inputs:base",
            1.0,
        ),
        (
            EMISSIVE,
            Input::color("inputs:emission_color", TextureRole::Emissive, [1.0; 3]),
            "inputs:emission",
            0.0,
        ),
        (
            SHEEN_COLOR,
            Input::color("inputs:sheen_color", TextureRole::SheenColor, [1.0; 3]),
            "inputs:sheen",
            0.0,
        ),
    ] {
        let weight = graph.number(shader, weight, Kind::Float, Number::constant([default; 3]))?;
        if matches!(weight.source, Source::Constant) && weight.fallback == [0.0; 3] {
            prepared.uniform[slot] = [0.0; 3];
            continue;
        }
        let color = graph.number(
            shader,
            input.name,
            Kind::Color3,
            Number::constant(input.fallback),
        )?;
        let product = color.multiply(weight, shader, input.name, graph.network)?;
        project(prepared, graph.network, slot, input, product)?;
    }
    if prepared.active(SHEEN_COLOR) {
        read_slot(
            prepared,
            graph,
            SHEEN_ROUGHNESS,
            INPUTS[SHEEN_ROUGHNESS],
            Kind::Float,
        )?;
    }
    unsupported_standard_inputs(graph, shader)
}

fn preview<'layer>(
    prepared: &mut Prepared<'layer>,
    graph: &mut Graph<'_, '_, 'layer, '_, '_>,
) -> Result<(), ImportError> {
    let shader = prepared.shader;
    prepared.specular = match graph.integer(shader, "inputs:useSpecularWorkflow", 0)? {
        0 => false,
        1 => true,
        _ => {
            graph.network.loss(
                shader,
                "usd.material_value",
                "inputs:useSpecularWorkflow",
                "expected workflow selector 0 or 1",
            )?;
            false
        }
    };
    let [ior, ..] = graph.uniform(shader, "inputs:ior", Kind::Float, [1.5; 3])?;
    let [cutoff, ..] = graph.uniform(shader, "inputs:opacityThreshold", Kind::Float, [0.0; 3])?;
    let opacity_mode = match graph.integer(shader, "inputs:opacityMode", 0)? {
        0 => "transparent",
        1 => "presence",
        _ => {
            graph.network.loss(
                shader,
                "usd.material_opacity",
                "inputs:opacityMode",
                "expected MaterialX opacity mode 0 (transparent) or 1 (presence)",
            )?;
            "transparent"
        }
    };
    prepared.controls = Some(MaterialXControls {
        ior,
        cutoff,
        opacity_mode,
    });

    for (slot, mut input) in INPUTS.into_iter().take(PREVIEW_INPUT_COUNT).enumerate() {
        if matches!(
            (slot, prepared.specular),
            (METALLIC, true) | (SPECULAR, false)
        ) || (slot == COAT_ROUGHNESS && !prepared.active(COAT))
        {
            continue;
        }
        if slot == DIFFUSE && prepared.specular {
            input.role = TextureRole::Diffuse;
        }
        let kind = match (input.rgb, slot) {
            (false, _) => Kind::Float,
            (true, NORMAL) => Kind::Vector3,
            (true, _) => Kind::Color3,
        };
        read_slot(prepared, graph, slot, input, kind)?;
    }
    Ok(())
}

fn read_slot<'layer>(
    prepared: &mut Prepared<'layer>,
    graph: &mut Graph<'_, '_, 'layer, '_, '_>,
    slot: usize,
    input: Input,
    kind: Kind,
) -> Result<(), ImportError> {
    let default = if prepared.model == Model::Standard && matches!(slot, NORMAL | COAT_NORMAL) {
        Number::geometric_normal()
    } else {
        Number::constant(input.fallback)
    };
    let value = graph.number(prepared.shader, input.name, kind, default)?;
    project(prepared, graph.network, slot, input, value)
}

fn project<'layer>(
    prepared: &mut Prepared<'layer>,
    network: &mut Network<'_, 'layer, '_, '_>,
    slot: usize,
    input: Input,
    value: Number<'layer>,
) -> Result<(), ImportError> {
    prepared.inputs[slot] = input;
    let shader = prepared.shader;
    let mut fallback = value.fallback;
    let mut source = value.source;
    if slot == OPACITY && input.rgb {
        fallback = [opacity_luminance(fallback); 3];
        if let Source::Image {
            image,
            output,
            factor,
        } = source
        {
            source = if matches!(output, Output::Scalar(0)) {
                Source::Image {
                    image,
                    output,
                    factor: [opacity_luminance(factor); 3],
                }
            } else {
                network.loss(
                    shader,
                    "usd.material_opacity",
                    input.name,
                    "RGB texture luminance cannot be represented by a scalar opacity swizzle",
                )?;
                Source::Constant
            };
        }
    }
    prepared.uniform[slot] = fallback;
    let sample = match source {
        Source::Constant
            if prepared.model == Model::Standard && matches!(slot, NORMAL | COAT_NORMAL) =>
        {
            network.loss(
                shader,
                "usd.materialx_normal",
                input.name,
                "a constant world-space normal cannot be represented",
            )?;
            prepared.uniform[slot] = input.fallback;
            None
        }
        Source::Constant => None,
        Source::Normal { image, strength }
            if prepared.model == Model::Standard && matches!(slot, NORMAL | COAT_NORMAL) =>
        {
            image.map(|source| Sample {
                source,
                role: input.role,
                output: Output::MaterialXRgb,
                strength,
                factor: [1.0; 3],
            })
        }
        Source::Normal { .. } if prepared.model == Model::MaterialXPreview && slot == NORMAL => {
            network.loss(
                shader,
                "usd.materialx_normal",
                input.name,
                "Preview Surface expects a signed tangent-space normal, but normalmap produces a world-space normal",
            )?;
            prepared.uniform[slot] = input.fallback;
            None
        }
        Source::Image {
            image,
            output,
            factor,
        } if !matches!(slot, NORMAL | COAT_NORMAL) => {
            let output = if input.rgb && slot != OPACITY && matches!(output, Output::Scalar(0)) {
                Output::RedRgb
            } else {
                output
            };
            let (strength, factor) = match input.role {
                TextureRole::Displacement => (factor[0], [1.0; 3]),
                TextureRole::Occlusion if factor != [1.0; 3] => {
                    network.loss(
                        shader,
                        "usd.materialx_expression",
                        input.name,
                        "multiplicative occlusion cannot be represented by occlusion strength",
                    )?;
                    return Ok(());
                }
                TextureRole::Occlusion => (1.0, factor),
                _ => (
                    1.0,
                    input.validate(shader, prepared.model, factor, network)?,
                ),
            };
            Some(Sample {
                source: image,
                role: input.role,
                output,
                strength,
                factor,
            })
        }
        _ => {
            network.loss(
                shader,
                "usd.material_connection",
                input.name,
                "this MaterialX expression cannot supply the material input",
            )?;
            None
        }
    };
    prepared.samples[slot] = sample;
    Ok(())
}

fn opacity_luminance([r, g, b]: [f32; 3]) -> f32 {
    // Standard Surface uses the default ND_luminance_color3 coefficients in MaterialX 1.39.3.
    (f64::from(r) * 0.2722287 + f64::from(g) * 0.6740818 + f64::from(b) * 0.0536895) as f32
}

fn unsupported_standard_inputs(
    graph: &mut Graph<'_, '_, '_, '_, '_>,
    shader: usize,
) -> Result<(), ImportError> {
    for (name, kind, default) in [
        ("inputs:diffuse_roughness", Kind::Float, [0.0; 3]),
        ("inputs:specular_anisotropy", Kind::Float, [0.0; 3]),
        ("inputs:specular_rotation", Kind::Float, [0.0; 3]),
        ("inputs:transmission_color", Kind::Color3, [1.0; 3]),
        ("inputs:transmission_depth", Kind::Float, [0.0; 3]),
        ("inputs:transmission_scatter", Kind::Color3, [0.0; 3]),
        (
            "inputs:transmission_scatter_anisotropy",
            Kind::Float,
            [0.0; 3],
        ),
        ("inputs:transmission_dispersion", Kind::Float, [0.0; 3]),
        ("inputs:transmission_extra_roughness", Kind::Float, [0.0; 3]),
        ("inputs:subsurface", Kind::Float, [0.0; 3]),
        ("inputs:subsurface_color", Kind::Color3, [1.0; 3]),
        ("inputs:subsurface_radius", Kind::Color3, [1.0; 3]),
        ("inputs:subsurface_scale", Kind::Float, [1.0; 3]),
        ("inputs:subsurface_anisotropy", Kind::Float, [0.0; 3]),
        ("inputs:coat_color", Kind::Color3, [1.0; 3]),
        ("inputs:coat_anisotropy", Kind::Float, [0.0; 3]),
        ("inputs:coat_rotation", Kind::Float, [0.0; 3]),
        ("inputs:coat_IOR", Kind::Float, [1.5; 3]),
        ("inputs:coat_affect_color", Kind::Float, [0.0; 3]),
        ("inputs:coat_affect_roughness", Kind::Float, [0.0; 3]),
        ("inputs:thin_film_thickness", Kind::Float, [0.0; 3]),
        ("inputs:thin_film_IOR", Kind::Float, [1.5; 3]),
    ] {
        // Inspect the opinion without projecting or loading resources for an unsupported lobe.
        let (value, connection) = graph.network.authored(shader, name)?;
        let authored = match value {
            Some(value) if kind == Kind::Color3 => graph.network.vector(shader, name, value)?,
            Some(value) => [graph.network.number(shader, name, value)?; 3],
            None => default,
        };
        if connection.is_some() || authored != default {
            graph.network.loss(
                shader,
                "usd.materialx_input",
                name,
                "this Standard Surface input cannot be represented",
            )?;
        }
    }
    let (tangent, connection) = graph.network.authored(shader, "inputs:tangent")?;
    if tangent.is_some() || connection.is_some() {
        graph.network.loss(
            shader,
            "usd.materialx_input",
            "inputs:tangent",
            "a custom shading tangent cannot be represented",
        )?;
    }
    if let Datum::Boolean(true) = graph.input(
        shader,
        "inputs:thin_walled",
        Kind::Boolean,
        Datum::Boolean(false),
    )? {
        graph.network.loss(
            shader,
            "usd.materialx_input",
            "inputs:thin_walled",
            "thin-walled Standard Surface shading cannot be represented",
        )?;
    }
    Ok(())
}
