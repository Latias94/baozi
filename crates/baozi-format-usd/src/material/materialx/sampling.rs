use baozi_core::{TexcoordValues, TexelFilter, TextureAddressMode, TextureTransform, Vec2};
use baozi_import::{ImageLoadPolicy, ImportError};
use glam::{DAffine2, DMat2, DVec2};

use crate::xform::checkpoint;

use super::super::{
    network::{Coordinates, to_srt},
    texture::{ImageSource, Output, SourceColor},
};
use super::graph::{Datum, Graph, Kind, Number, Source};

impl<'layer> Graph<'_, '_, 'layer, '_, '_> {
    pub(super) fn image(&mut self, node: usize, kind: Kind) -> Result<Number<'layer>, ImportError> {
        let fallback = self.uniform(node, "inputs:default", kind, [0.0; 3])?;
        let constant = Number::constant(fallback);
        if self.network.ctx.image_load_policy() == ImageLoadPolicy::Skip {
            return Ok(constant);
        }
        let Datum::Text(reference, inherited_space, origin) = self.input(
            node,
            "inputs:file",
            Kind::Filename,
            Datum::Text("", None, None),
        )?
        else {
            unreachable!("a filename input produces text")
        };
        if reference.is_empty() {
            return Ok(constant);
        }
        if reference.contains(['<', '{', '['])
            || !self.text(node, "inputs:framerange", "")?.is_empty()
            || self.integer(node, "inputs:frameoffset", 0)? != 0
        {
            self.network.loss(
                node, "usd.texture_asset", "inputs:file",
                "MaterialX filename substitutions, tiled images and image sequences are unsupported",
            )?;
            return Ok(constant);
        }
        if !self.text(node, "inputs:layer", "")?.is_empty() {
            self.network.loss(
                node,
                "usd.texture_asset",
                "inputs:layer",
                "image layers cannot be selected",
            )?;
            return Ok(constant);
        }

        let color = match (kind, inherited_space) {
            (Kind::Color3, None | Some("auto")) => SourceColor::Auto,
            (Kind::Color3, Some("sRGB" | "srgb_texture")) => SourceColor::Srgb,
            (_, None | Some("auto" | "raw" | "linear" | "lin_rec709")) => SourceColor::Raw,
            (_, Some(space)) => {
                self.network.loss(
                    node,
                    "usd.texture_color_space",
                    "inputs:file",
                    format_args!("unsupported MaterialX image color space {space:?} for {kind:?}"),
                )?;
                return Ok(constant);
            }
        };
        let mut wrap = [None; 2];
        for (axis, name) in ["inputs:uaddressmode", "inputs:vaddressmode"]
            .into_iter()
            .enumerate()
        {
            let mode = match self.text(node, name, "periodic")? {
                "periodic" => TextureAddressMode::Repeat,
                "mirror" => TextureAddressMode::MirroredRepeat,
                "clamp" => TextureAddressMode::ClampToEdge,
                "constant" => {
                    if fallback != [0.0; 3] {
                        self.network.loss(
                            node,
                            "usd.texture_wrap",
                            name,
                            "a nonblack MaterialX texture border cannot be represented",
                        )?;
                    }
                    TextureAddressMode::ClampToBorder
                }
                mode => {
                    self.network.loss(
                        node,
                        "usd.texture_wrap",
                        name,
                        format_args!("unsupported MaterialX wrap mode {mode:?}"),
                    )?;
                    TextureAddressMode::Repeat
                }
            };
            wrap[axis] = Some(mode);
        }
        let filter = match self.text(node, "inputs:filtertype", "linear")? {
            "closest" => TexelFilter::Nearest,
            "linear" => TexelFilter::Linear,
            mode => {
                self.network.loss(
                    node,
                    "usd.texture_filter",
                    "inputs:filtertype",
                    format_args!("unsupported MaterialX filter {mode:?}"),
                )?;
                TexelFilter::Linear
            }
        };
        let uv = self.number(node, "inputs:texcoord", Kind::Vector2, Number::uv(0))?;
        let Some(coordinates) = self.coordinates(node, uv)? else {
            return Ok(constant);
        };
        let output = if kind == Kind::Float {
            Output::Scalar(0)
        } else {
            Output::MaterialXRgb
        };
        Ok(Number {
            fallback,
            source: Source::Image {
                image: ImageSource {
                    node,
                    reference,
                    origin,
                    coordinates,
                    color,
                    wrap,
                    filter,
                },
                output,
                factor: [1.0; 3],
            },
        })
    }

    pub(super) fn place2d(&mut self, node: usize) -> Result<Number<'layer>, ImportError> {
        let vector2 = |[x, y, _]: [f32; 3]| DVec2::new(f64::from(x), f64::from(y));
        let pivot = vector2(self.uniform(node, "inputs:pivot", Kind::Vector2, [0.0; 3])?);
        let scale = vector2(self.uniform(node, "inputs:scale", Kind::Vector2, [1.0, 1.0, 0.0])?);
        let translate = vector2(self.uniform(node, "inputs:offset", Kind::Vector2, [0.0; 3])?);
        let [degrees, ..] = self.uniform(node, "inputs:rotate", Kind::Float, [0.0; 3])?;
        let order = self.integer(node, "inputs:operationorder", 0)?;
        let uv = self.number(
            node,
            "inputs:texcoord",
            Kind::Vector2,
            Number::constant([0.0; 3]),
        )?;
        if scale.x == 0.0 || scale.y == 0.0 {
            self.network.loss(
                node,
                "usd.texture_transform",
                "inputs:scale",
                "MaterialX placement cannot divide by zero",
            )?;
            return Ok(uv);
        }
        // MaterialX's rotate2d uses the inverse rotation for texture placement.
        let rotation = DMat2::from_angle(-f64::from(degrees).to_radians());
        let scale = DMat2::from_diagonal(scale.recip());
        let (matrix2, translation) = match order {
            0 => (rotation * scale, -translate),
            1 => (scale * rotation, -(scale * rotation) * translate),
            _ => {
                self.network.loss(
                    node,
                    "usd.texture_transform",
                    "inputs:operationorder",
                    "expected MaterialX operation order 0 (SRT) or 1 (TRS)",
                )?;
                (rotation * scale, -translate)
            }
        };
        let placement = DAffine2 {
            matrix2,
            translation: pivot + translation - matrix2 * pivot,
        };
        let source = match uv.source {
            Source::Constant => Source::Constant,
            Source::Uv { index, transform } => Source::Uv {
                index,
                transform: placement * transform,
            },
            _ => {
                self.network.loss(
                    node,
                    "usd.texture_coordinates",
                    "inputs:texcoord",
                    "placement needs a UV set or a constant coordinate",
                )?;
                Source::Constant
            }
        };
        let fallback = placement.transform_point2(vector2(uv.fallback));
        Ok(Number {
            fallback: [fallback.x as f32, fallback.y as f32, 0.0],
            source,
        })
    }

    fn coordinates(
        &mut self,
        node: usize,
        uv: Number<'_>,
    ) -> Result<Option<Coordinates>, ImportError> {
        let result = match uv.source {
            Source::Uv { index, transform } => {
                let Some(set) = self.uv_set(Some(index))? else {
                    self.network.loss(
                        node,
                        "usd.texture_coordinates",
                        "inputs:texcoord",
                        format_args!("missing MaterialX UV set {index}"),
                    )?;
                    return Ok(None);
                };
                let Some(transform) = to_srt(transform) else {
                    self.network.loss(
                        node,
                        "usd.texture_transform",
                        "inputs:texcoord",
                        "MaterialX UV transform contains shear or exceeds the scene range",
                    )?;
                    return Ok(None);
                };
                Some(Coordinates {
                    set,
                    transform,
                    constant: false,
                })
            }
            Source::Constant => {
                let offset = Vec2::new(uv.fallback[0], uv.fallback[1]);
                self.uv_set(None)?
                    .filter(|_| offset.is_finite())
                    .map(|set| Coordinates {
                        set,
                        transform: TextureTransform {
                            offset,
                            scale: Vec2::ZERO,
                            ..TextureTransform::IDENTITY
                        },
                        constant: true,
                    })
            }
            _ => None,
        };
        if result.is_none() {
            self.network.loss(
                node,
                "usd.texture_coordinates",
                "inputs:texcoord",
                "cannot bind MaterialX texture coordinates on this primitive",
            )?;
        }
        Ok(result)
    }

    fn uv_set(&self, index: Option<i64>) -> Result<Option<u32>, ImportError> {
        let mut unnamed = None;
        let mut eligible = 0;
        for (ordinal, channel) in self.primitive.texcoords.iter().enumerate() {
            checkpoint(ordinal, self.network.ctx)?;
            if !matches!(channel.values, TexcoordValues::Vec2(_)) {
                continue;
            }
            let named = channel.name.as_deref().and_then(|name| {
                let suffix = name.strip_prefix("st")?;
                if suffix.is_empty() {
                    Some(0)
                } else {
                    suffix.parse().ok()
                }
            });
            if index.is_none() || (named.is_some() && named == index) {
                return uv_ordinal(ordinal).map(Some);
            }
            if named.is_none() && index == Some(eligible) {
                unnamed = Some(ordinal);
            }
            eligible += 1;
        }
        unnamed.map(uv_ordinal).transpose()
    }

    pub(super) fn normalmap(
        &mut self,
        node: usize,
        vector_scale: bool,
    ) -> Result<Number<'layer>, ImportError> {
        let space = self.text(node, "inputs:space", "tangent")?;
        if space != "tangent" {
            self.network.loss(
                node,
                "usd.materialx_normal",
                "inputs:space",
                format_args!("normal map space {space:?} cannot be represented in tangent space"),
            )?;
            return Ok(Number::geometric_normal());
        }
        let kind = if vector_scale {
            Kind::Vector2
        } else {
            Kind::Float
        };
        let [sx, sy, _] = self.uniform(node, "inputs:scale", kind, [1.0; 3])?;
        if sx != sy {
            self.network.loss(
                node,
                "usd.materialx_normal",
                "inputs:scale",
                "different normal strengths per axis cannot be represented",
            )?;
        }
        for name in ["inputs:normal", "inputs:tangent", "inputs:bitangent"] {
            let (value, connection) = self.network.authored(node, name)?;
            if value.is_some() || connection.is_some() {
                self.network.loss(
                    node,
                    "usd.materialx_normal",
                    name,
                    "a custom normal basis cannot be represented",
                )?;
            }
        }
        let input = self.number(
            node,
            "inputs:in",
            Kind::Vector3,
            Number::constant([0.5, 0.5, 1.0]),
        )?;
        let [x, y, z] = input.fallback;
        let ax = (x * 2.0 - 1.0) * sx;
        let ay = (y * 2.0 - 1.0) * sy;
        let fallback = if input.fallback == [0.0; 3] || (ax == 0.0 && ay == 0.0 && z > 0.5) {
            [0.0, 0.0, 1.0]
        } else {
            [ax, ay, z * 2.0 - 1.0]
        };
        if !fallback.into_iter().all(f32::is_finite) {
            return Err(self.network.invalid(
                node,
                "inputs:in",
                "MaterialX normal exceeds the scene range",
            ));
        }
        let image = match input.source {
            Source::Image {
                image,
                output: Output::MaterialXRgb,
                factor,
            } if factor == [1.0; 3] => Some(image),
            Source::Constant => None,
            _ => {
                self.network.loss(
                    node,
                    "usd.materialx_normal",
                    "inputs:in",
                    "normalmap needs one unmodified vector image or a constant",
                )?;
                None
            }
        };
        Ok(Number {
            fallback,
            source: Source::Normal {
                image,
                strength: sx,
            },
        })
    }
}

fn uv_ordinal(ordinal: usize) -> Result<u32, ImportError> {
    u32::try_from(ordinal).map_err(|_| crate::invalid("OpenUSD UV set index exceeds u32"))
}
