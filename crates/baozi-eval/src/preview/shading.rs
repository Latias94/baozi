use baozi_core::{ColorInterpretation, Vec3};

use super::albedo::AlbedoTriangle;
use super::camera::{Basis, Camera};
use super::geometry::Triangle;
use super::raster::mix;
use super::{PreviewConfig, PreviewMode};

const CLAY: [u8; 3] = [214, 196, 177];
const CONTACT_CLAY: [u8; 3] = [193, 188, 183];
const CRIMSON: [u8; 3] = [210, 65, 95];

pub(super) struct Shading {
    mode: PreviewMode,
    highlight_backfaces: bool,
    key: Vec3,
    fill: Vec3,
    up: Vec3,
    pub(super) toward: Vec3,
}

impl Shading {
    pub(super) fn new(config: &PreviewConfig, camera: &Camera, basis: &Basis) -> Self {
        Self {
            mode: config.mode,
            highlight_backfaces: config.highlight_backfaces,
            key: (-0.5 * basis.right() + 0.78 * basis.up() + 0.55 * basis.front())
                .normalize_or_zero(),
            fill: (0.82 * basis.right() + 0.22 * basis.up() + 0.48 * basis.front())
                .normalize_or_zero(),
            up: basis.up(),
            toward: camera.toward(),
        }
    }

    pub(super) fn painter<'a>(
        &'a self,
        triangle: &Triangle,
        normals: [Vec3; 3],
        backface: bool,
        albedo: Option<(&'a AlbedoTriangle<'a>, bool)>,
        edge_scales: impl FnOnce() -> [f64; 3],
    ) -> Painter<'a> {
        if self.mode == PreviewMode::Depth {
            // Coverage is resolved first, then the winning depth is encoded for the panel.
            return Painter::Flat([0; 3]);
        }
        let highlight = backface
            && !triangle.ghost
            && self.highlight_backfaces
            && self.mode != PreviewMode::Contact;
        if self.mode == PreviewMode::PartId {
            let rgb = triangle.color;
            return Painter::Flat(if highlight {
                mix(rgb, [24, 22, 32], 0.25)
            } else {
                rgb
            });
        }
        if self.mode == PreviewMode::Wireframe {
            let (fill, stroke) = if highlight {
                ([61, 33, 46], [238, 121, 149])
            } else {
                ([32, 38, 50], [220, 232, 255])
            };
            return Painter::Wire {
                fill,
                stroke,
                scales: edge_scales(),
            };
        }
        let color = match self.mode {
            PreviewMode::Meshlets => triangle.color,
            PreviewMode::Contact => CONTACT_CLAY,
            _ => CLAY,
        };
        let surface = Surface {
            shading: self,
            backface,
            highlight,
            color,
        };
        let normals = normals.map(|normal| {
            if normal.dot(triangle.normal) > 0.0 {
                normal
            } else {
                triangle.normal
            }
        });
        if let Some((triangle, reverse)) = albedo {
            return Painter::Albedo {
                triangle,
                normals,
                surface,
                reverse,
            };
        }
        if normals[0] == normals[1] && normals[1] == normals[2] {
            Painter::Flat(surface.color(normals[0]))
        } else {
            Painter::Smooth { normals, surface }
        }
    }
}

pub(super) enum Painter<'a> {
    Flat([u8; 3]),
    Smooth {
        normals: [Vec3; 3],
        surface: Surface<'a>,
    },
    Albedo {
        triangle: &'a AlbedoTriangle<'a>,
        normals: [Vec3; 3],
        surface: Surface<'a>,
        reverse: bool,
    },
    Wire {
        fill: [u8; 3],
        stroke: [u8; 3],
        scales: [f64; 3],
    },
}

impl Painter<'_> {
    pub(super) fn color(
        &self,
        mut weights: [f64; 3],
        edges: [f64; 3],
        sampled: &mut bool,
    ) -> Option<[u8; 3]> {
        Some(match *self {
            Self::Flat(rgb) => rgb,
            Self::Smooth {
                normals: [a, b, c],
                surface,
            } => {
                let [x, y, z] = weights.map(|weight| weight as f32);
                surface.color((a * x + b * y + c * z).normalize_or_zero())
            }
            Self::Albedo {
                triangle,
                normals: [a, b, c],
                surface,
                reverse,
            } => {
                let [x, y, z] = weights.map(|weight| weight as f32);
                let normal = (a * x + b * y + c * z).normalize_or_zero();
                if reverse {
                    weights.swap(1, 2);
                }
                let color = triangle.color(weights, sampled)?;
                surface.albedo(color, normal, triangle.double_sided)
            }
            Self::Wire {
                fill,
                stroke,
                scales,
            } => {
                let distance = edges
                    .into_iter()
                    .zip(scales)
                    .map(|(edge, scale)| edge * scale)
                    .fold(f64::INFINITY, f64::min);
                mix(fill, stroke, (1.35 - distance).clamp(0.0, 1.0) as f32)
            }
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Surface<'a> {
    shading: &'a Shading,
    backface: bool,
    highlight: bool,
    color: [u8; 3],
}

impl Surface<'_> {
    fn albedo(self, color: [f32; 3], normal: Vec3, double_sided: bool) -> [u8; 3] {
        let normal = if self.backface { -normal } else { normal };
        let directional = normal.dot(self.shading.key).clamp(0.0, 1.0);
        let light = 0.68 + 0.32 * directional;
        let rgb = ColorInterpretation::linear_to_srgb_rgb(color.map(|channel| channel * light))
            .map(|channel| (channel * 255.0).round() as u8);
        if self.highlight && !double_sided {
            mix(rgb, CRIMSON, 0.72)
        } else {
            rgb
        }
    }

    fn color(self, normal: Vec3) -> [u8; 3] {
        if self.shading.mode == PreviewMode::Normals {
            let rgb = normal
                .to_array()
                .map(|n| ((0.5 * n + 0.5) * 255.0).round() as u8);
            return if self.highlight {
                mix(rgb, CRIMSON, 0.72)
            } else {
                rgb
            };
        }
        let normal = if self.backface { -normal } else { normal };
        let sky = 0.5 + 0.5 * normal.dot(self.shading.up);
        let ambient = 0.38 + 0.13 * sky;
        let key = 0.56 * normal.dot(self.shading.key).max(0.0);
        let fill = 0.25 * normal.dot(self.shading.fill).max(0.0);
        let rim = 0.12
            * (1.0 - normal.dot(self.shading.toward).abs())
                .max(0.0)
                .powi(2);
        let light = [
            ambient + key + 0.64 * fill + 0.65 * rim,
            ambient + 0.91 * key + 0.83 * fill + 0.83 * rim,
            ambient + 0.79 * key + fill + rim,
        ];
        let base = if self.highlight { CRIMSON } else { self.color };
        std::array::from_fn(|channel| {
            let intensity = if self.highlight {
                0.42 + 0.65 * light[channel]
            } else {
                light[channel]
            };
            (f32::from(base[channel]) * intensity).round() as u8
        })
    }
}
