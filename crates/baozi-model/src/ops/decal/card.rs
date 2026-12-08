//! Clips a conformal visual sheet and rasterizes its projector-space texture.

use std::sync::Arc;

use super::{Decal, projection::Projection};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::math::{Mat4D, Vec3D, add, dot, is_finite, mul_scalar, sub};
use crate::mesh::PolyMesh;
use crate::ops::auto_uv::orient_robust;
use crate::ops::invalid;
use crate::ops::surface_atlas::{PixelTriangle, buffer, surface_triangles};
use crate::texture::baked::{BakedPixels, rgba_srgb};

pub(crate) const CARD_ALPHA_CUTOFF: f32 = 0.5;

pub(crate) struct DecalCard {
    pub(crate) triangles: Vec<CardTriangle>,
    pub(crate) material: MaterialSlotId,
    pub(crate) name: String,
}

#[derive(Clone)]
pub(crate) struct PlacedDecalCard {
    pub(crate) card: Arc<DecalCard>,
    pub(crate) to_local: Mat4D,
}

pub(crate) struct CardTriangle {
    pub(crate) positions: [Vec3D; 3],
    pub(crate) uv: [[f64; 2]; 3],
    pub(crate) normal: Vec3D,
}

impl Decal<'_> {
    pub(crate) fn clip_card(
        &self,
        mesh: &PolyMesh,
        selected: &[bool],
        lift: f64,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<CardTriangle>, ModelError> {
        let Projection::Planar {
            origin,
            u,
            v,
            facing,
            width,
            height,
            depth,
            ..
        } = self.projection
        else {
            return Err(invalid("mesh_card decals require a planar projection"));
        };
        let triangles = surface_triangles(mesh, Some(selected), ledger, control)?;
        let mut polygon = buffer(9, ledger)?;
        let mut scratch = buffer(9, ledger)?;
        let mut clipped = Vec::new();
        let planes = [
            (0, 0.0, true),
            (0, 1.0, false),
            (1, 0.0, true),
            (1, 1.0, false),
            (2, -depth, true),
            (2, depth, false),
        ];
        ledger.charge_work(product(triangles.len(), 54)?)?;
        for tri in &triangles {
            control.check()?;
            if !self.may_target(tri) {
                continue;
            }
            polygon.clear();
            for position in tri.positions {
                let p = sub(position, origin);
                let projected = [
                    dot(u, p) / width + 0.5,
                    dot(v, p) / height + 0.5,
                    dot(facing, p),
                ];
                if !is_finite(projected) {
                    return Err(invalid(
                        "mesh_card projector coordinates exceed finite precision",
                    ));
                }
                polygon.push(Vertex {
                    position,
                    projected,
                });
            }
            let lift = mul_scalar(tri.normal, lift);
            for (axis, boundary, greater) in planes {
                clip_plane(&polygon, &mut scratch, axis, boundary, greater);
                std::mem::swap(&mut polygon, &mut scratch);
                if polygon.len() < 3 {
                    break;
                }
            }
            for i in 1..polygon.len().saturating_sub(1) {
                let vertices = [polygon[0], polygon[i], polygon[i + 1]];
                let uv = vertices.map(|vertex| vertex.uv());
                if orient_robust(uv[0], uv[1], uv[2]).abs() <= 8.0 * f64::EPSILON {
                    continue;
                }
                let positions = vertices.map(|vertex| add(vertex.position, lift));
                if !positions.into_iter().all(is_finite) {
                    return Err(invalid("mesh_card lift exceeds finite coordinates"));
                }
                ledger.charge_geometry(3, 1)?;
                if clipped.len() == clipped.capacity() {
                    let grow = clipped.len().max(4);
                    ledger.charge_buffer(grow, size_of::<CardTriangle>())?;
                    clipped.try_reserve_exact(grow).map_err(|error| {
                        ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string())
                    })?;
                }
                clipped.push(CardTriangle {
                    positions,
                    uv,
                    normal: tri.normal,
                });
            }
        }
        Ok(clipped)
    }

    pub(crate) fn card_pixels(
        &self,
        resolution: u32,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(BakedPixels, [u32; 2]), ModelError> {
        let Projection::Planar { width, height, .. } = self.projection else {
            return Err(invalid("mesh_card decals require a planar projection"));
        };
        let longest = width.max(height);
        let size = [width, height]
            .map(|dim| (f64::from(resolution) * (dim / longest)).round().max(1.0) as u32);
        let mut pixels = BakedPixels::rectangular(size[0], size[1], [0; 4], ledger, control)?;
        let result = (|| {
            for (y, row) in pixels.data.chunks_exact_mut(size[0] as usize).enumerate() {
                control.check()?;
                let v = 1.0 - (y as f64 + 0.5) / f64::from(size[1]);
                for (x, pixel) in row.iter_mut().enumerate() {
                    if x.is_multiple_of(128) {
                        control.check()?;
                    }
                    let u = (x as f64 + 0.5) / f64::from(size[0]);
                    if let Some(color) = self.pattern.sample([u, v], ledger)? {
                        *pixel = rgba_srgb(color);
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            pixels.discard(ledger);
            return Err(error);
        }
        Ok((pixels, size))
    }

    pub(crate) fn card_glyph_height(&self, height: u32) -> Option<f64> {
        self.pattern.cap_height_uv().map(|v| v * f64::from(height))
    }
}

#[derive(Clone, Copy)]
struct Vertex {
    position: Vec3D,
    projected: Vec3D,
}

impl Vertex {
    fn uv(self) -> [f64; 2] {
        [
            self.projected[0].clamp(0.0, 1.0),
            (1.0 - self.projected[1]).clamp(0.0, 1.0),
        ]
    }
}

fn clip_plane(input: &[Vertex], output: &mut Vec<Vertex>, axis: usize, bound: f64, greater: bool) {
    output.clear();
    let inside = |vertex: Vertex| {
        let coordinate = vertex.projected[axis];
        if greater {
            coordinate >= bound
        } else {
            coordinate <= bound
        }
    };
    let Some(&last) = input.last() else { return };
    let mut previous = last;
    for &current in input {
        let current_inside = inside(current);
        if inside(previous) != current_inside
            && previous.projected[axis] != bound
            && current.projected[axis] != bound
        {
            // Sort endpoints so shared triangle edges are clipped the same way in both directions.
            let (a, b) = if previous.projected[axis] < current.projected[axis] {
                (previous, current)
            } else {
                (current, previous)
            };
            let left = bound - a.projected[axis];
            let right = b.projected[axis] - bound;
            let t = if left <= right {
                let ratio = left / right;
                ratio / (1.0 + ratio)
            } else {
                (1.0 + right / left).recip()
            };
            let lerp = |a, b| add(mul_scalar(a, 1.0 - t), mul_scalar(b, t));
            let mut projected = lerp(a.projected, b.projected);
            projected[axis] = bound;
            output.push(Vertex {
                position: lerp(a.position, b.position),
                projected,
            });
        }
        if current_inside {
            output.push(current);
        }
        previous = current;
    }
}

pub(crate) fn hits_ink(
    triangles: &[CardTriangle],
    pixels: &BakedPixels,
    size: [u32; 2],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let size = size.map(|axis| axis as usize);
    for triangle in triangles {
        control.check()?;
        let Some(projected) = PixelTriangle::from_uv(triangle.uv, size) else {
            continue;
        };
        let [[lo_x, hi_x], [lo_y, hi_y]] = projected.bounds(size, false);
        ledger.charge_bake_work(product(hi_x - lo_x, hi_y - lo_y)?)?;
        for y in lo_y..hi_y {
            control.check()?;
            for x in lo_x..hi_x {
                let alpha = f32::from(pixels.data[y * size[0] + x][3]) / 255.0;
                if alpha >= CARD_ALPHA_CUTOFF && projected.intersects_cell(x, y) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
