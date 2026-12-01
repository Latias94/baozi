use std::collections::HashMap;
use std::mem::size_of;

use baozi_core::{ColorInterpretation, Primitive};
use baozi_import::util::alloc::try_reserve_map;
use baozi_import::{ByteReservation, ImportError};
use glam::{DAffine2, DVec2};

use crate::layer::{Property, Value, field};

use super::super::{
    network::{Literal, MAX_LINKS, Network, Port, Signal},
    texture::{ImageSource, Output},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Float,
    Color3,
    Vector2,
    Vector3,
    Integer,
    Boolean,
    String,
    Filename,
}

impl Kind {
    fn from_suffix(suffix: &str) -> Option<Self> {
        Some(match suffix {
            "float" => Self::Float,
            "color3" => Self::Color3,
            "vector2" => Self::Vector2,
            "vector3" => Self::Vector3,
            "integer" => Self::Integer,
            "boolean" => Self::Boolean,
            "string" => Self::String,
            "filename" => Self::Filename,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum Source<'a> {
    Constant,
    Image {
        image: ImageSource<'a>,
        output: Output,
        factor: [f32; 3],
    },
    Normal {
        image: Option<ImageSource<'a>>,
        strength: f32,
    },
    Uv {
        index: i64,
        transform: DAffine2,
    },
}

#[derive(Clone, Copy)]
pub(super) struct Number<'a> {
    pub(super) fallback: [f32; 3],
    pub(super) source: Source<'a>,
}

impl<'a> Number<'a> {
    pub(super) const fn constant(fallback: [f32; 3]) -> Self {
        Self {
            fallback,
            source: Source::Constant,
        }
    }

    pub(super) fn uv(index: i64) -> Self {
        Self {
            fallback: [0.0; 3],
            source: Source::Uv {
                index,
                transform: DAffine2::IDENTITY,
            },
        }
    }

    pub(super) const fn geometric_normal() -> Self {
        Self {
            fallback: [0.0, 0.0, 1.0],
            source: Source::Normal {
                image: None,
                strength: 1.0,
            },
        }
    }

    pub(super) fn multiply(
        self,
        rhs: Self,
        node: usize,
        name: &str,
        network: &mut Network<'_, '_, '_, '_>,
    ) -> Result<Self, ImportError> {
        let product = |a: [f32; 3], b: [f32; 3]| {
            let result = std::array::from_fn(|lane| a[lane] * b[lane]);
            if result.into_iter().all(f32::is_finite) {
                Ok(result)
            } else {
                Err(network.invalid(
                    node,
                    name,
                    "MaterialX multiplication exceeds the scene range",
                ))
            }
        };
        let fallback = product(self.fallback, rhs.fallback)?;
        let source = match (self.source, rhs.source) {
            (Source::Constant, Source::Constant) => Source::Constant,
            (Source::Constant, source) | (source, Source::Constant) => {
                let multiplier = if matches!(self.source, Source::Constant) {
                    self.fallback
                } else {
                    rhs.fallback
                };
                match source {
                    Source::Image {
                        image,
                        output,
                        factor,
                    } => {
                        let factor = product(factor, multiplier)?;
                        if factor == [0.0; 3] {
                            Source::Constant
                        } else {
                            Source::Image {
                                image,
                                output,
                                factor,
                            }
                        }
                    }
                    Source::Uv { index, transform } => Source::Uv {
                        index,
                        transform: DAffine2::from_scale(DVec2::new(
                            f64::from(multiplier[0]),
                            f64::from(multiplier[1]),
                        )) * transform,
                    },
                    _ => {
                        network.loss(
                            node,
                            "usd.materialx_expression",
                            name,
                            "a transformed normal cannot be multiplied",
                        )?;
                        Source::Constant
                    }
                }
            }
            _ => {
                network.loss(
                    node,
                    "usd.materialx_expression",
                    name,
                    "a product of two varying inputs cannot be represented",
                )?;
                Source::Constant
            }
        };
        Ok(Self { fallback, source })
    }
}

#[derive(Clone, Copy)]
pub(super) enum Datum<'a> {
    Number(Number<'a>),
    Integer(i64),
    Boolean(bool),
    Text(
        &'a str,
        Option<&'a str>,
        Option<&'a baozi_import::AssetPath>,
    ),
}

#[derive(Clone, Copy)]
struct Evaluated<'a> {
    kind: Kind,
    datum: Datum<'a>,
}

#[derive(Clone, Copy, Default)]
struct Frame {
    node: usize,
    depth: usize,
    deepest: usize,
}

// Each MaterialX node in this profile has one output. Cache results to bound the work on shared DAGs.
pub(super) struct Graph<'a, 'n, 'layer, 'data, 'options> {
    pub(super) network: &'a mut Network<'n, 'layer, 'data, 'options>,
    pub(super) primitive: &'a Primitive,
    completed: HashMap<usize, (Option<Evaluated<'layer>>, usize)>,
    reservation: Option<ByteReservation>,
    frames: [Frame; MAX_LINKS],
    active: usize,
    surface: usize,
    root_depth: usize,
}

impl<'a, 'n, 'layer, 'data, 'options> Graph<'a, 'n, 'layer, 'data, 'options> {
    pub(super) fn new(
        network: &'a mut Network<'n, 'layer, 'data, 'options>,
        primitive: &'a Primitive,
        surface: usize,
        root_depth: usize,
    ) -> Self {
        Self {
            network,
            primitive,
            completed: HashMap::new(),
            reservation: None,
            frames: [Frame::default(); MAX_LINKS],
            active: 0,
            surface,
            root_depth,
        }
    }

    fn record_depth(&mut self, depth: usize) {
        if let Some(parent) = self.frames[..self.active].last_mut() {
            parent.deepest = parent.deepest.max(depth);
        }
    }

    pub(super) fn input(
        &mut self,
        node: usize,
        name: &str,
        kind: Kind,
        default: Datum<'layer>,
    ) -> Result<Datum<'layer>, ImportError> {
        let depth = self.frames[..self.active]
            .last()
            .map_or(self.root_depth, |frame| frame.depth);
        let (signal, hops) = self.network.trace(node, name, depth)?;
        let end = depth + hops;
        self.record_depth(end);
        let literal = match signal {
            Some(Signal::Value(literal)) => Some(literal),
            Some(Signal::Output(port)) => {
                if let Some(value) = self.evaluate(port, end)? {
                    if value.kind == kind || (kind == Kind::Filename && value.kind == Kind::String)
                    {
                        return Ok(value.datum);
                    }
                    self.network.loss(
                        node,
                        "usd.material_connection",
                        name,
                        format_args!(
                            "MaterialX input expects {kind:?}, received {:?}",
                            value.kind
                        ),
                    )?;
                }
                self.network.authored_literal(node, name)?.0
            }
            None => None,
        };
        literal.map_or(Ok(default), |literal| {
            self.literal(node, name, kind, literal)
        })
    }

    pub(super) fn number(
        &mut self,
        node: usize,
        name: &str,
        kind: Kind,
        default: Number<'layer>,
    ) -> Result<Number<'layer>, ImportError> {
        match self.input(node, name, kind, Datum::Number(default))? {
            Datum::Number(value) => Ok(value),
            _ => unreachable!("a numeric input produces a number"),
        }
    }

    pub(super) fn uniform(
        &mut self,
        node: usize,
        name: &str,
        kind: Kind,
        default: [f32; 3],
    ) -> Result<[f32; 3], ImportError> {
        let number = self.number(node, name, kind, Number::constant(default))?;
        if !matches!(number.source, Source::Constant) {
            self.network.loss(
                node,
                "usd.materialx_input",
                name,
                "a varying input cannot be represented here",
            )?;
        }
        Ok(number.fallback)
    }

    pub(super) fn integer(
        &mut self,
        node: usize,
        name: &str,
        default: i64,
    ) -> Result<i64, ImportError> {
        match self.input(node, name, Kind::Integer, Datum::Integer(default))? {
            Datum::Integer(value) => Ok(value),
            _ => unreachable!("an integer input produces an integer"),
        }
    }

    pub(super) fn text(
        &mut self,
        node: usize,
        name: &str,
        default: &'layer str,
    ) -> Result<&'layer str, ImportError> {
        match self.input(node, name, Kind::String, Datum::Text(default, None, None))? {
            Datum::Text(text, _, _) => Ok(text),
            _ => unreachable!("a string input produces text"),
        }
    }

    fn literal(
        &mut self,
        node: usize,
        name: &str,
        kind: Kind,
        literal: Literal<'layer, 'data>,
    ) -> Result<Datum<'layer>, ImportError> {
        let value = literal.value;
        let network = &mut *self.network;
        let numeric = match kind {
            Kind::Float => [network.number(node, name, value)?; 3],
            Kind::Vector2 => {
                let [x, y] = network.vector(node, name, value)?;
                [x, y, 0.0]
            }
            Kind::Color3 | Kind::Vector3 => {
                let mut lanes = network.vector(node, name, value)?;
                if kind == Kind::Color3 {
                    match color_space(literal.property, node, name, network)? {
                        Some("srgb_texture" | "sRGB") => {
                            lanes = ColorInterpretation::srgb_to_linear_rgb(lanes)
                        }
                        None | Some("raw" | "lin_rec709" | "linear" | "auto") => {}
                        Some(other) => network.loss(
                            node,
                            "usd.texture_color_space",
                            name,
                            format_args!("unsupported MaterialX color space {other:?}"),
                        )?,
                    }
                }
                lanes
            }
            Kind::Integer => match value {
                Value::Integer(value) => return Ok(Datum::Integer(*value)),
                _ => return Err(network.invalid(node, name, "expected a MaterialX integer")),
            },
            Kind::Boolean => match value {
                Value::Bool(value) => return Ok(Datum::Boolean(*value)),
                _ => return Err(network.invalid(node, name, "expected a MaterialX boolean")),
            },
            Kind::String | Kind::Filename => match value {
                Value::AnchoredAsset(asset) => {
                    let color = if kind == Kind::Filename {
                        color_space(literal.property, node, name, network)?
                    } else {
                        None
                    };
                    return Ok(Datum::Text(&asset.0, color, Some(&asset.1)));
                }
                Value::Text(text) | Value::Asset(text) if kind == Kind::Filename => {
                    let color = color_space(literal.property, node, name, network)?;
                    return Ok(Datum::Text(text.as_ref(), color, None));
                }
                Value::Text(text) => return Ok(Datum::Text(text.as_ref(), None, None)),
                _ => {
                    return Err(network.invalid(
                        node,
                        name,
                        "expected a MaterialX string or asset path",
                    ));
                }
            },
        };
        if !numeric.into_iter().all(f32::is_finite) {
            return Err(network.invalid(node, name, "MaterialX color exceeds the scene range"));
        }
        Ok(Datum::Number(Number::constant(numeric)))
    }

    fn evaluate(
        &mut self,
        port: Port<'layer>,
        depth: usize,
    ) -> Result<Option<Evaluated<'layer>>, ImportError> {
        let node = port.node;
        if port.name != "outputs:out" {
            self.network.loss(
                node,
                "usd.material_connection",
                port.name,
                "expected the MaterialX node's outputs:out port",
            )?;
            return Ok(None);
        }
        if node == self.surface
            || self.frames[..self.active]
                .iter()
                .any(|frame| frame.node == node)
        {
            return Err(self
                .network
                .invalid(node, port.name, "cyclic MaterialX shader graph"));
        }
        if let Some(&(value, height)) = self.completed.get(&node) {
            self.network.check_depth(depth + height)?;
            self.record_depth(depth + height);
            return Ok(value);
        }
        self.frames[self.active] = Frame {
            node,
            depth,
            deepest: depth,
        };
        self.active += 1;
        let value = self.evaluate_node(node);
        self.active -= 1;
        let deepest = self.frames[self.active].deepest;
        self.record_depth(deepest);
        let value = value?;
        self.reserve_entry()?;
        self.completed.insert(node, (value, deepest - depth));
        Ok(value)
    }

    fn evaluate_node(&mut self, node: usize) -> Result<Option<Evaluated<'layer>>, ImportError> {
        let id = self.network.shader(node)?.unwrap_or("");
        let (kind, datum) = match id {
            "ND_image_float" | "ND_image_color3" | "ND_image_vector3" => {
                let kind = Kind::from_suffix(&id[9..]).expect("recognized image node");
                (kind, Datum::Number(self.image(node, kind)?))
            }
            "ND_texcoord_vector2" => (
                Kind::Vector2,
                Datum::Number(Number::uv(self.integer(node, "inputs:index", 0)?)),
            ),
            "ND_place2d_vector2" => (Kind::Vector2, Datum::Number(self.place2d(node)?)),
            "ND_normalmap_float" | "ND_normalmap_vector2" => (
                Kind::Vector3,
                Datum::Number(self.normalmap(node, id == "ND_normalmap_vector2")?),
            ),
            _ => {
                if let Some(kind) = id.strip_prefix("ND_constant_").and_then(Kind::from_suffix) {
                    (
                        kind,
                        self.input(node, "inputs:value", kind, default_constant(kind))?,
                    )
                } else if let Some((left, right)) = multiply_kinds(id) {
                    let a = self.number(node, "inputs:in1", left, Number::constant([0.0; 3]))?;
                    let b = self.number(node, "inputs:in2", right, Number::constant([1.0; 3]))?;
                    (
                        left,
                        Datum::Number(a.multiply(b, node, "outputs:out", self.network)?),
                    )
                } else {
                    self.network.loss(
                        node,
                        "usd.materialx_node",
                        "info:id",
                        format_args!("unsupported MaterialX node {id:?}"),
                    )?;
                    return Ok(None);
                }
            }
        };
        Ok(Some(Evaluated { kind, datum }))
    }

    fn reserve_entry(&mut self) -> Result<(), ImportError> {
        if self.completed.len() == self.completed.capacity() {
            let label = "OpenUSD MaterialX graph cache";
            let bytes = self
                .completed
                .capacity()
                .max(4)
                .checked_mul(3 * (size_of::<(usize, (Option<Evaluated<'_>>, usize))>() + 1))
                .ok_or_else(|| ImportError::allocation(label, 1))?;
            let reservation = self.network.ctx.reserve_bytes(label, bytes as u64)?;
            try_reserve_map(&mut self.completed, 1, label)?;
            self.reservation = Some(reservation);
        }
        Ok(())
    }
}

fn default_constant(kind: Kind) -> Datum<'static> {
    match kind {
        Kind::Integer => Datum::Integer(0),
        Kind::Boolean => Datum::Boolean(false),
        Kind::String | Kind::Filename => Datum::Text("", None, None),
        _ => Datum::Number(Number::constant([0.0; 3])),
    }
}

fn multiply_kinds(id: &str) -> Option<(Kind, Kind)> {
    let suffix = id.strip_prefix("ND_multiply_")?;
    let (suffix, scalar) = suffix
        .strip_suffix("FA")
        .map_or((suffix, false), |suffix| (suffix, true));
    let kind = Kind::from_suffix(suffix)?;
    match (kind, scalar) {
        (Kind::Float, false) => Some((kind, kind)),
        (Kind::Color3 | Kind::Vector2 | Kind::Vector3, _) => {
            Some((kind, if scalar { Kind::Float } else { kind }))
        }
        _ => None,
    }
}

fn color_space<'layer>(
    property: &'layer Property<'_>,
    node: usize,
    name: &str,
    network: &Network<'_, '_, '_, '_>,
) -> Result<Option<&'layer str>, ImportError> {
    match field(&property.fields, "colorSpace") {
        Some(Value::Text(space)) => Ok(Some(space.as_ref())),
        None => Ok(None),
        Some(_) => Err(network.invalid(node, name, "expected a colorSpace token")),
    }
}
