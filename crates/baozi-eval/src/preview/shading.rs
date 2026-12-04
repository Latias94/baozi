use baozi_core::Vec3;

use super::camera::{Basis, Camera};
use super::geometry::Triangle;
use super::raster::mix;
use super::{PreviewConfig, PreviewMode};

const CLAY: [u8; 3] = [214, 196, 177];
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
            key: (-0.5 * basis.right + 0.78 * basis.up + 0.55 * basis.front).normalize_or_zero(),
            fill: (0.82 * basis.right + 0.22 * basis.up + 0.48 * basis.front).normalize_or_zero(),
            up: basis.up,
            toward: camera.toward,
        }
    }

    pub(super) fn painter(
        &self,
        triangle: &Triangle,
        normals: [Vec3; 3],
        backface: bool,
        edge_scales: impl FnOnce() -> [f64; 3],
    ) -> Painter<'_> {
        let highlight = backface && self.highlight_backfaces;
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
        let color = if self.mode == PreviewMode::Meshlets {
            triangle.color
        } else {
            CLAY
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
    Wire {
        fill: [u8; 3],
        stroke: [u8; 3],
        scales: [f64; 3],
    },
}

impl Painter<'_> {
    pub(super) fn color(&self, weights: [f64; 3], edges: [f64; 3]) -> [u8; 3] {
        match *self {
            Self::Flat(rgb) => rgb,
            Self::Smooth {
                normals: [a, b, c],
                surface,
            } => {
                let [x, y, z] = weights.map(|weight| weight as f32);
                surface.color((a * x + b * y + c * z).normalize_or_zero())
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
        }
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
