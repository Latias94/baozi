use std::fmt::Display;

use baozi_core::{Primitive, TexcoordValues, TextureTransform, Vec2};
use baozi_import::{ImportContext, ImportError, ImportLimits, SourceLocation};
use glam::{DAffine2, DVec2};

use crate::Files;
use crate::layer::{ListOp, Prim, Property, Specifier, Value, field};
use crate::stage::Index;
use crate::xform;

pub(super) struct Network<'a, 'layer, 'data, 'options> {
    pub(super) index: &'a Index<'layer, 'data>,
    pub(super) files: &'a Files<'a>,
    pub(super) ctx: &'a mut ImportContext<'options>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Port<'a> {
    pub(super) node: usize,
    pub(super) name: &'a str,
}

pub(super) enum Signal<'a, 'data> {
    Value(Literal<'a, 'data>),
    Output(Port<'a>),
}

#[derive(Clone, Copy)]
pub(super) struct Literal<'a, 'data> {
    pub(super) value: &'a Value<'data>,
    pub(super) property: &'a Property<'data>,
}

pub(super) const MAX_LINKS: usize = 64;

impl<'layer, 'data> Network<'_, 'layer, 'data, '_> {
    pub(super) fn prim(&self, node: usize) -> &'layer Prim<'data> {
        self.index.nth(node)
    }

    fn active(&self, node: usize) -> bool {
        std::iter::successors(Some(node), |&node| self.index.parent(node)).all(|node| {
            let prim = self.prim(node);
            prim.specifier == Specifier::Def
                && !matches!(field(&prim.fields, "active"), Some(Value::Bool(false)))
        })
    }

    pub(super) fn shader(&mut self, node: usize) -> Result<Option<&'layer str>, ImportError> {
        if self.prim(node).type_name != "Shader" {
            return Ok(None);
        }
        let implementation = self.text(node, "info:implementationSource", "id")?;
        if implementation != "id" {
            return Ok(None);
        }
        self.text(node, "info:id", "").map(Some)
    }

    pub(super) fn lookup(&self, owner: &str, target: &str) -> Result<Option<usize>, ImportError> {
        if target.starts_with('/') {
            return Ok(self.index.ordinal(target).filter(|&node| self.active(node)));
        }
        let mut anchor = owner;
        let mut path = target.strip_prefix("./").unwrap_or(target);
        while let Some(parent) = path.strip_prefix("../").or((path == "..").then_some("")) {
            self.ctx.check_cancelled()?;
            let Some((base, _)) = anchor.rsplit_once('/') else {
                return Ok(None);
            };
            anchor = base;
            path = parent;
        }
        if path.is_empty() || path == "." {
            return Ok(self.index.ordinal(anchor).filter(|&node| self.active(node)));
        }
        let len = anchor
            .len()
            .checked_add(path.len())
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| ImportError::invalid_data("OpenUSD shader path length overflow"))?;
        let _scratch = self.ctx.reserve_bytes("OpenUSD shader path", len as u64)?;
        let mut absolute = String::new();
        absolute
            .try_reserve_exact(len)
            .map_err(|_| ImportError::allocation("OpenUSD shader path", len))?;
        absolute.push_str(anchor);
        absolute.push('/');
        absolute.push_str(path);
        Ok(self
            .index
            .ordinal(&absolute)
            .filter(|&node| self.active(node)))
    }

    pub(super) fn signal(
        &mut self,
        node: usize,
        name: &str,
    ) -> Result<Option<Signal<'layer, 'data>>, ImportError> {
        self.trace(node, name, 0).map(|(signal, _)| signal)
    }

    pub(super) fn check_depth(&self, depth: usize) -> Result<(), ImportError> {
        ImportLimits::check_count(
            "OpenUSD shader connection depth",
            depth,
            self.ctx.limits().max_depth.min(MAX_LINKS),
        )
    }

    pub(super) fn trace(
        &mut self,
        node: usize,
        name: &str,
        downstream: usize,
    ) -> Result<(Option<Signal<'layer, 'data>>, usize), ImportError> {
        let mut current = Port { node, name };
        let mut visited = [None; MAX_LINKS];
        let mut fallback = None;
        for depth in 0..=MAX_LINKS {
            self.ctx.check_cancelled()?;
            let hops = depth + 1;
            self.check_depth(downstream + hops)?;
            if visited[..depth].contains(&Some(current)) {
                return Err(self.invalid(current.node, current.name, "cyclic shader connection"));
            }
            visited[depth] = Some(current);
            let (value, target) = self.authored_literal(current.node, current.name)?;
            fallback = value.or(fallback);
            let Some(target) = target else {
                return Ok((fallback.map(Signal::Value), hops));
            };
            let Some((path, name)) = target.rsplit_once('.') else {
                self.loss(
                    current.node,
                    "usd.material_connection",
                    current.name,
                    "expected a shader property path",
                )?;
                return Ok((fallback.map(Signal::Value), hops));
            };
            let Some(node) = self.lookup(self.index.path(current.node), path)? else {
                self.loss(
                    current.node,
                    "usd.material_connection",
                    current.name,
                    format_args!("cannot resolve {target}"),
                )?;
                return Ok((fallback.map(Signal::Value), hops));
            };
            let source = Port { node, name };
            if name.starts_with("outputs:") && self.prim(node).type_name == "Shader" {
                return Ok((Some(Signal::Output(source)), hops));
            }
            if name.starts_with("inputs:")
                || name.starts_with("outputs:")
                    && matches!(self.prim(node).type_name.as_ref(), "NodeGraph" | "Material")
            {
                current = source;
            } else {
                self.loss(
                    current.node,
                    "usd.material_connection",
                    current.name,
                    format_args!("unsupported shader port {target}"),
                )?;
                return Ok((fallback.map(Signal::Value), hops));
            }
        }
        unreachable!("shader connection limit checked before visiting each port")
    }

    pub(super) fn authored(
        &mut self,
        node: usize,
        name: &str,
    ) -> Result<(Option<&'layer Value<'data>>, Option<&'layer str>), ImportError> {
        self.authored_literal(node, name)
            .map(|(literal, target)| (literal.map(|literal| literal.value), target))
    }

    pub(super) fn property(
        &self,
        node: usize,
        name: &str,
    ) -> Result<Option<&'layer Property<'data>>, ImportError> {
        for (index, property) in self.prim(node).properties.iter().enumerate() {
            xform::checkpoint(index, self.ctx)?;
            if property.name == name {
                return Ok(Some(property));
            }
        }
        Ok(None)
    }

    pub(super) fn authored_literal(
        &mut self,
        node: usize,
        name: &str,
    ) -> Result<(Option<Literal<'layer, 'data>>, Option<&'layer str>), ImportError> {
        let mut value = None;
        let mut connection = None;
        let mut samples = None;
        for (index, property) in self.prim(node).properties.iter().enumerate() {
            xform::checkpoint(index, self.ctx)?;
            let property_name = property.name.as_ref();
            if property_name == name {
                value = property
                    .value
                    .as_ref()
                    .filter(|value| !matches!(value, Value::None))
                    .map(|value| Literal { value, property });
            } else if property_name.strip_suffix(".connect") == Some(name) {
                connection = Some(property);
            } else if property_name.strip_suffix(".timeSamples") == Some(name) {
                samples = property.value.as_ref().map(|value| (value, property));
            }
        }
        let target = if let Some(property) = connection {
            if property.fields.iter().any(|field| {
                field.name == "connectionPaths"
                    && matches!(field.operation, Some(ListOp::Delete | ListOp::Reorder))
            }) {
                None
            } else {
                match property.value.as_ref() {
                    Some(Value::Path(path)) => Some(path.as_ref()),
                    Some(Value::Array(values)) => match values.as_slice() {
                        [] => None,
                        [Value::Path(path)] => Some(path.as_ref()),
                        [..] => {
                            self.loss(
                                node,
                                "usd.material_connection",
                                name,
                                "expected a single shader connection",
                            )?;
                            None
                        }
                    },
                    Some(Value::None) | None => None,
                    Some(_) => {
                        return Err(self.invalid(node, name, "invalid shader connection value"));
                    }
                }
            }
        } else {
            None
        };
        if target.is_none()
            && let Some((Value::Dictionary(samples), property)) = samples
            && !samples.is_empty()
        {
            self.loss(
                node,
                "usd.material_time_samples",
                name,
                "animated shader input requires a static snapshot",
            )?;
            if value.is_none() {
                // USD holds the first sample at times before the authored range.
                let mut first = None::<(f64, &Value<'_>)>;
                for (index, (time, sample)) in samples.iter().enumerate() {
                    xform::checkpoint(index, self.ctx)?;
                    let time = xform::scalar(time)?;
                    if first.is_none_or(|(previous, _)| time < previous) {
                        first = Some((time, sample));
                    }
                }
                value = first
                    .map(|(_, sample)| sample)
                    .filter(|sample| !matches!(sample, Value::None))
                    .map(|value| Literal { value, property });
            }
        }
        Ok((value, target))
    }

    pub(super) fn constant(
        &mut self,
        node: usize,
        name: &str,
    ) -> Result<Option<&'layer Value<'data>>, ImportError> {
        match self.signal(node, name)? {
            Some(Signal::Value(literal)) => Ok(Some(literal.value)),
            Some(Signal::Output(_)) => {
                self.loss(
                    node,
                    "usd.material_connection",
                    name,
                    "expected a static value",
                )?;
                self.authored(node, name).map(|(value, _)| value)
            }
            None => Ok(None),
        }
    }

    pub(super) fn text(
        &mut self,
        node: usize,
        name: &str,
        default: &'layer str,
    ) -> Result<&'layer str, ImportError> {
        match self.constant(node, name)? {
            Some(Value::Text(value)) => Ok(value),
            None => Ok(default),
            _ => Err(self.invalid(node, name, "expected a string or token")),
        }
    }

    pub(super) fn scalar(
        &mut self,
        node: usize,
        name: &str,
        default: f32,
    ) -> Result<f32, ImportError> {
        self.constant(node, name)?
            .map_or(Ok(default), |value| self.number(node, name, value))
    }

    pub(super) fn tuple<const N: usize>(
        &mut self,
        node: usize,
        name: &str,
        default: [f32; N],
    ) -> Result<[f32; N], ImportError> {
        self.constant(node, name)?
            .map_or(Ok(default), |value| self.vector(node, name, value))
    }

    pub(super) fn number(
        &self,
        node: usize,
        name: &str,
        value: &Value<'_>,
    ) -> Result<f32, ImportError> {
        value
            .number()
            .map(|value| value as f32)
            .filter(|value| value.is_finite())
            .ok_or_else(|| self.invalid(node, name, "expected a finite shader number"))
    }

    pub(super) fn vector<const N: usize>(
        &self,
        node: usize,
        name: &str,
        value: &Value<'_>,
    ) -> Result<[f32; N], ImportError> {
        let values = value
            .sequence()
            .filter(|values| values.len() == N)
            .ok_or_else(|| {
                self.invalid(node, name, format_args!("expected {N} shader components"))
            })?;
        let mut output = [0.0; N];
        for (number, value) in output.iter_mut().zip(values) {
            *number = self.number(node, name, value)?;
        }
        Ok(output)
    }

    pub(super) fn loss(
        &mut self,
        node: usize,
        code: &'static str,
        name: &str,
        reason: impl Display,
    ) -> Result<(), ImportError> {
        self.ctx.recover(
            code,
            format!("OpenUSD {}.{name}: {reason}", self.index.path(node)),
            Some(self.location()),
        )
    }

    pub(super) fn location(&self) -> SourceLocation {
        SourceLocation::new(self.files.origin.clone())
    }

    pub(super) fn invalid(&self, node: usize, name: &str, reason: impl Display) -> ImportError {
        ImportError::invalid_at(
            format!("OpenUSD {}.{name}: {reason}", self.index.path(node)),
            self.location(),
        )
    }

    pub(super) fn coordinates(
        &mut self,
        texture: usize,
        primitive: &Primitive,
    ) -> Result<Option<Coordinates>, ImportError> {
        let mut node = texture;
        let mut input = "inputs:st";
        let mut transform = DAffine2::IDENTITY;
        let mut single_transform = None;
        let mut visited = [usize::MAX; MAX_LINKS];
        for depth in 0..=MAX_LINKS {
            self.ctx.check_cancelled()?;
            ImportLimits::check_count(
                "OpenUSD UV graph depth",
                depth + 1,
                self.ctx.limits().max_depth.min(MAX_LINKS),
            )?;
            if visited[..depth].contains(&node) {
                return Err(self.invalid(node, input, "cyclic UV graph"));
            }
            visited[depth] = node;
            let source = self.signal(node, input)?;
            let fallback = match source {
                Some(Signal::Output(port)) => {
                    let shader = self.shader(port.node)?;
                    match (shader, port.name) {
                        (Some("UsdPrimvarReader_float2"), "outputs:result") => {
                            let name = self.text(port.node, "inputs:varname", "")?;
                            for (ordinal, channel) in primitive.texcoords.iter().enumerate() {
                                xform::checkpoint(ordinal, self.ctx)?;
                                if !name.is_empty()
                                    && channel.name.as_deref() == Some(name)
                                    && matches!(channel.values, TexcoordValues::Vec2(_))
                                {
                                    let set = u32::try_from(ordinal).map_err(|_| {
                                        self.invalid(node, input, "UV set index exceeds u32")
                                    })?;
                                    let Some(uv_transform) = (if depth <= 1 {
                                        Some(single_transform.unwrap_or_default())
                                    } else {
                                        to_srt(transform)
                                    }) else {
                                        self.loss(node, "usd.texture_transform", input, "chained UV transforms produce shear or exceed the scene range")?;
                                        return Ok(None);
                                    };
                                    return Ok(Some(Coordinates {
                                        set,
                                        transform: uv_transform,
                                        constant: false,
                                    }));
                                }
                            }
                            self.tuple(port.node, "inputs:fallback", [0.0; 2])?
                        }
                        (Some("UsdTransform2d"), "outputs:result") => {
                            let scale = self.tuple(port.node, "inputs:scale", [1.0; 2])?;
                            let translation =
                                self.tuple(port.node, "inputs:translation", [0.0; 2])?;
                            let degrees = self.scalar(port.node, "inputs:rotation", 0.0)?;
                            let radians = f64::from(degrees).to_radians();
                            single_transform = Some(TextureTransform {
                                scale: Vec2::from(scale),
                                offset: Vec2::from(translation),
                                rotation: radians as f32,
                                ..TextureTransform::IDENTITY
                            });
                            transform *= DAffine2::from_scale_angle_translation(
                                DVec2::from_array(scale.map(f64::from)),
                                radians,
                                DVec2::from_array(translation.map(f64::from)),
                            );
                            node = port.node;
                            input = "inputs:in";
                            continue;
                        }
                        _ => {
                            self.loss(
                                node,
                                "usd.texture_coordinates",
                                input,
                                "expected a float2 primvar reader or UV transform result",
                            )?;
                            return Ok(None);
                        }
                    }
                }
                Some(Signal::Value(literal)) => self.vector(node, input, literal.value)?,
                None => [0.0; 2],
            };
            let offset = Vec2::from(
                transform
                    .transform_point2(DVec2::from_array(fallback.map(f64::from)))
                    .to_array()
                    .map(|value| value as f32),
            );
            if offset.is_finite() && !primitive.texcoords.is_empty() {
                return Ok(Some(Coordinates {
                    set: 0,
                    transform: TextureTransform {
                        offset,
                        scale: Vec2::ZERO,
                        ..TextureTransform::IDENTITY
                    },
                    constant: true,
                }));
            }
            self.loss(
                texture,
                "usd.texture_coordinates",
                "inputs:st",
                "cannot bind constant texture coordinates on this primitive",
            )?;
            return Ok(None);
        }
        unreachable!("UV graph limit checked before visiting each node")
    }
}

#[derive(Clone, Copy)]
pub(super) struct Coordinates {
    pub(super) set: u32,
    pub(super) transform: TextureTransform,
    pub(super) constant: bool,
}

pub(super) fn to_srt(affine: DAffine2) -> Option<TextureTransform> {
    let x = affine.matrix2.x_axis;
    let y = affine.matrix2.y_axis;
    let sx = x.length();
    let sy = y.length();
    if x.dot(y).abs() > 1e-12 * sx * sy {
        return None;
    }
    let (rotation, sy) = if sx > 0.0 {
        (x.y.atan2(x.x), sy.copysign(affine.matrix2.determinant()))
    } else {
        ((-y.x).atan2(y.y), sy)
    };
    let transform = TextureTransform {
        offset: Vec2::from(affine.translation.to_array().map(|value| value as f32)),
        scale: Vec2::new(sx as f32, sy as f32),
        rotation: rotation as f32,
        ..TextureTransform::IDENTITY
    };
    transform.is_valid().then_some(transform)
}
