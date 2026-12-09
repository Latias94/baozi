use std::collections::{HashMap, hash_map::Entry};

use baozi_core::Scene;

use baozi_export::{ExportContext, ExportError};

use super::super::super::layer::{Layer, Prim, PropertyValue, Value};
use super::{Adjustment, Coordinates, Group, Images, Input, Preview, Textures};

type Connections = [Option<String>; Input::ALL.len()];

impl Textures {
    pub(in super::super) fn write(
        self,
        layer: &mut Layer,
        material: usize,
        preview: &Preview,
        scene: &Scene,
        images: &mut Images<'_>,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let mut network = Network {
            layer,
            material,
            readers: HashMap::new(),
            connections: Default::default(),
        };
        for (ordinal, group) in self.groups.into_iter().enumerate() {
            ctx.check_cancelled()?;
            let source = &scene[group.texture];
            let asset = images.path(source.image, ctx)?;
            let name = source
                .name
                .as_deref()
                .or_else(|| source.sampler.and_then(|id| scene[id].name.as_deref()));
            network.texture(ordinal, group, asset, name);
        }
        network.surface(preview);
        Ok(())
    }
}

struct Network<'a> {
    layer: &'a mut Layer,
    material: usize,
    readers: HashMap<u32, String>,
    connections: Connections,
}

impl Network<'_> {
    fn surface(self, preview: &Preview) {
        let Self {
            layer,
            material,
            connections,
            ..
        } = self;
        if connections[Input::Normal as usize].is_some() {
            layer.prims[material].attribute(
                "inputs:frame:tangentsPrimvarName",
                "string",
                Value::String("tangents".into()),
            );
        }
        let surface = shader(layer, material, "Surface", "UsdPreviewSurface");
        let surface_path = layer.path(surface);
        for output in ["outputs:surface", "outputs:displacement"] {
            if output == "outputs:surface" || connections[Input::Displacement as usize].is_some() {
                connect(
                    &mut layer.prims[material],
                    output,
                    "token",
                    Some(format!("{surface_path}.{output}")),
                );
                connect(&mut layer.prims[surface], output, "token", None);
            }
        }
        let prim = &mut layer.prims[surface];
        let workflow = prim.attribute(
            "inputs:useSpecularWorkflow",
            "int",
            Value::Int(i32::from(preview.specular_workflow)),
        );
        if let PropertyValue::Attribute { uniform, .. } = &mut workflow.value {
            *uniform = true;
        }
        for (name, value) in [
            ("inputs:ior", preview.ior),
            (
                "inputs:opacityThreshold",
                (preview.opacity_threshold != 0.0).then_some(preview.opacity_threshold),
            ),
        ] {
            if let Some(value) = value {
                prim.attribute(name, "float", Value::Float(value));
            }
        }
        if preview.opacity_presence {
            token(prim, "inputs:opacityMode", "presence");
        }
        for (input, path) in Input::ALL.into_iter().zip(connections) {
            let (name, type_name) = input.port();
            if path.is_some() {
                connect(prim, name, type_name, path);
            } else if preview.writes_constant(input) {
                prim.attribute(name, type_name, input.value(preview.values[input as usize]));
            }
        }
    }

    fn coordinates(&mut self, ordinal: usize, uv: Coordinates) -> String {
        let coordinates = match self.readers.entry(uv.set) {
            Entry::Occupied(entry) => entry.into_mut().clone(),
            Entry::Vacant(entry) => {
                let reader = shader(
                    self.layer,
                    self.material,
                    format!("ReadUV{}", uv.set),
                    "UsdPrimvarReader_float2",
                );
                let name = if uv.set == 0 {
                    "st".into()
                } else {
                    format!("st{}", uv.set)
                };
                let prim = &mut self.layer.prims[reader];
                prim.attribute("inputs:varname", "string", Value::String(name));
                connect(prim, "outputs:result", "float2", None);
                entry
                    .insert(format!("{}.outputs:result", self.layer.path(reader)))
                    .clone()
            }
        };
        if uv.is_identity() {
            return coordinates;
        }
        let transform = shader(
            self.layer,
            self.material,
            format!("UVTransform{ordinal}"),
            "UsdTransform2d",
        );
        let prim = &mut self.layer.prims[transform];
        connect(prim, "inputs:in", "float2", Some(coordinates));
        prim.attribute("inputs:scale", "float2", Value::Vec2(uv.scale));
        prim.attribute("inputs:rotation", "float", Value::Float(uv.degrees));
        prim.attribute("inputs:translation", "float2", Value::Vec2(uv.translation));
        connect(prim, "outputs:result", "float2", None);
        format!("{}.outputs:result", self.layer.path(transform))
    }

    fn texture(&mut self, ordinal: usize, group: Group, asset: &str, name: Option<&str>) {
        let coordinates = self.coordinates(ordinal, group.coordinates);
        let texture = shader(
            self.layer,
            self.material,
            format!("Texture{ordinal}"),
            "UsdUVTexture",
        );
        let path = self.layer.path(texture);
        let prim = &mut self.layer.prims[texture];
        prim.display_name(name);
        prim.attribute("inputs:file", "asset", Value::Asset(asset.into()));
        token(
            prim,
            "inputs:sourceColorSpace",
            group.color.unwrap_or("raw"),
        );
        connect(prim, "inputs:st", "float2", Some(coordinates));
        for (input, wrap) in ["inputs:wrapS", "inputs:wrapT"]
            .into_iter()
            .zip(group.wraps)
        {
            token(prim, input, wrap);
        }
        let adjustments = group
            .adjustments
            .map(|lane| lane.unwrap_or(Adjustment::UNIT));
        let fallback = adjustments.map(|lane| lane.fallback);
        let scale = adjustments.map(|lane| lane.scale);
        let bias = adjustments.map(|lane| lane.bias);
        prim.attribute("inputs:fallback", "float4", Value::Vec4(fallback));
        if scale != [1.0; 4] {
            prim.attribute("inputs:scale", "float4", Value::Vec4(scale));
        }
        if bias != [0.0; 4] {
            prim.attribute("inputs:bias", "float4", Value::Vec4(bias));
        }
        for (input, output) in group.targets {
            let (name, type_name) = output.port();
            if !prim.properties.iter().any(|property| property.name == name) {
                connect(prim, name, type_name, None);
            }
            self.connections[input as usize] = Some(format!("{path}.{name}"));
        }
    }
}

fn shader(layer: &mut Layer, parent: usize, name: impl Into<String>, id: &str) -> usize {
    let shader = layer.add_prim(Some(parent), name, "Shader");
    let prim = &mut layer.prims[shader];
    if let PropertyValue::Attribute { uniform, .. } = &mut prim
        .attribute("info:id", "token", Value::Token(id.into()))
        .value
    {
        *uniform = true;
    }
    shader
}

fn token(prim: &mut Prim, name: &str, value: &str) {
    prim.attribute(name, "token", Value::Token(value.into()));
}

fn connect(prim: &mut Prim, name: &str, type_name: &'static str, target: Option<String>) {
    prim.property(
        name,
        PropertyValue::Attribute {
            type_name,
            uniform: false,
            default: None,
            samples: Vec::new(),
            connection: target,
        },
    );
}
