//! Clips a conformal visual sheet and rasterizes its projector-space texture.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{Decal, projection::Projection};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::math::{Mat4D, Vec3D, add, canonical_float, dot, is_finite, mul_scalar, sub};
use crate::mesh::PolyMesh;
use crate::ops::auto_uv::{orient_robust, sort_chunks};
use crate::ops::invalid;
use crate::ops::surface_atlas::{PixelTriangle, buffer, surface_triangles};
use crate::recipe::surface::MAX_BAKE_RESOLUTION;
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

pub(crate) struct CardRaster {
    pub(crate) pixels: BakedPixels,
    pub(crate) content: [u32; 2],
    canvas: [u32; 2],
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
        split_pinched_fans(&mut clipped, facing, ledger, control)?;
        Ok(clipped)
    }

    pub(crate) fn card_pixels(
        &self,
        resolution: u32,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<CardRaster, ModelError> {
        let Projection::Planar { width, height, .. } = self.projection else {
            return Err(invalid("mesh_card decals require a planar projection"));
        };
        ledger.check_texture_dimensions(resolution, resolution)?;
        let limit = MAX_BAKE_RESOLUTION.min(ledger.budget().max_texture_dimension);
        let mut density = resolution.next_power_of_two();
        if density > limit {
            density /= 2;
        }
        let longest = width.max(height);
        let content = [width, height]
            .map(|dim| (f64::from(density) * (dim / longest)).round().max(1.0) as u32);
        let canvas = content.map(u32::next_power_of_two);
        let mut pixels = BakedPixels::rectangular(canvas[0], canvas[1], [0; 4], ledger, control)?;
        let result = (|| {
            let [width, height] = content.map(|axis| axis as usize);
            let stride = canvas[0] as usize;
            for (y, row) in pixels
                .data
                .chunks_exact_mut(stride)
                .take(height)
                .enumerate()
            {
                control.check()?;
                let v = 1.0 - (y as f64 + 0.5) / f64::from(content[1]);
                for (x, pixel) in row[..width].iter_mut().enumerate() {
                    if x.is_multiple_of(128) {
                        control.check()?;
                    }
                    let u = (x as f64 + 0.5) / f64::from(content[0]);
                    if let Some(color) = self.pattern.sample([u, v], ledger)? {
                        *pixel = rgba_srgb(color);
                    }
                }
                // Repeat the terminal texel for bilinear sampling at the UV
                // boundary. All remaining padding stays transparent.
                if width < stride {
                    row[width] = row[width - 1];
                }
            }
            if height < canvas[1] as usize {
                pixels
                    .data
                    .copy_within((height - 1) * stride..height * stride, height * stride);
            }
            Ok(())
        })();
        if let Err(error) = result {
            pixels.discard(ledger);
            return Err(error);
        }
        Ok(CardRaster {
            pixels,
            content,
            canvas,
        })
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

#[derive(Clone, Copy)]
struct EdgeUse {
    vertices: [usize; 2],
    corners: [usize; 2],
}

fn split_pinched_fans(
    triangles: &mut [CardTriangle],
    facing: Vec3D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let count = product(triangles.len(), 3)?;
    let search = 1 + count.checked_ilog2().unwrap_or(0) as usize;
    ledger.charge_work(product(count, search + 4)?)?;
    ledger.charge_buffer(count, size_of::<([u64; 3], usize)>() + 32)?;
    let mut vertex_ids = BTreeMap::new();
    let mut vertices = buffer(count, ledger)?;
    let mut edges = buffer(count, ledger)?;
    let mut parents = buffer(count, ledger)?;
    for (face, triangle) in triangles.iter().enumerate() {
        control.check()?;
        let start = 3 * face;
        let ids = triangle.positions.map(|position| {
            let next = vertex_ids.len();
            *vertex_ids.entry(position_key(position)).or_insert(next)
        });
        vertices.extend(ids);
        parents.extend(start..start + 3);
        for side in 0..3 {
            let end = (side + 1) % 3;
            let mut edge = EdgeUse {
                vertices: [ids[side], ids[end]],
                corners: [start + side, start + end],
            };
            if edge.vertices[0] > edge.vertices[1] {
                edge.vertices.swap(0, 1);
                edge.corners.swap(0, 1);
            }
            edges.push(edge);
        }
    }
    sort_chunks(
        &mut edges,
        &mut Vec::new(),
        |a, b| a.vertices.cmp(&b.vertices),
        ledger,
        control,
    )?;
    for pair in edges.windows(2) {
        control.check()?;
        if pair[0].vertices == pair[1].vertices {
            for (a, b) in pair[0].corners.into_iter().zip(pair[1].corners) {
                let a = fan_root(&mut parents, a);
                let b = fan_root(&mut parents, b);
                parents[a.max(b)] = a.min(b);
            }
        }
    }

    let mut seen = buffer(vertex_ids.len(), ledger)?;
    seen.resize(vertex_ids.len(), false);
    let mut detached = Vec::new();
    for (corner, vertex) in vertices.into_iter().enumerate() {
        control.check()?;
        if fan_root(&mut parents, corner) == corner && std::mem::replace(&mut seen[vertex], true) {
            if detached.is_empty() {
                detached = buffer(count, ledger)?;
            }
            detached.push(corner);
        }
    }
    if detached.is_empty() {
        return Ok(());
    }

    // Export and audit can weld coincident coordinates again. Move each
    // detached fan just far enough along the projector depth to remain split
    // after f32 conversion. Its projected footprint and UVs stay in place.
    ledger.charge_work(product(count, search)?)?;
    ledger.charge_buffer(count, size_of::<[u64; 3]>() + 32)?;
    let mut used = BTreeSet::new();
    for triangle in triangles.iter() {
        control.check()?;
        used.extend(triangle.positions.map(export_key));
    }
    let mut moved = buffer(count, ledger)?;
    moved.resize(count, None);
    let axis = (0..3)
        .max_by(|&a, &b| facing[a].abs().total_cmp(&facing[b].abs()))
        .expect("three projector axes");
    for corner in detached {
        let point = triangles[corner / 3].positions[corner % 3];
        let coordinate = point[axis].abs();
        let sample = coordinate as f32;
        let quantum = if sample < f32::MAX {
            f64::from(sample.next_up() - sample)
        } else {
            coordinate.next_up() - coordinate
        };
        let step = mul_scalar(facing, 2.0 * quantum / facing[axis].abs());
        for count in 1.. {
            control.check()?;
            ledger.charge_work(search)?;
            let candidate = add(point, mul_scalar(step, f64::from(count)));
            if !is_finite(candidate) {
                return Err(invalid(
                    "mesh_card pinch separation exceeds finite precision",
                ));
            }
            if used.insert(export_key(candidate)) {
                moved[corner] = Some(candidate);
                break;
            }
        }
    }
    for (face, triangle) in triangles.iter_mut().enumerate() {
        control.check()?;
        for corner in 0..3 {
            if let Some(position) = moved[parents[3 * face + corner]] {
                triangle.positions[corner] = position;
            }
        }
    }
    Ok(())
}

fn fan_root(parents: &mut [usize], corner: usize) -> usize {
    let mut root = corner;
    while parents[root] != root {
        root = parents[root];
    }
    let mut child = corner;
    while parents[child] != root {
        let next = parents[child];
        parents[child] = root;
        child = next;
    }
    root
}

fn position_key(position: Vec3D) -> [u64; 3] {
    position.map(|v| canonical_float(v).to_bits())
}

fn export_key(position: Vec3D) -> [u64; 3] {
    position_key(position.map(|v| {
        let narrowed = f64::from(v as f32);
        if narrowed.is_finite() { narrowed } else { v }
    }))
}

impl CardRaster {
    pub(crate) fn hits_ink(
        &self,
        triangles: &[CardTriangle],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        let size = self.content.map(|axis| axis as usize);
        let stride = self.canvas[0] as usize;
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
                    let alpha = f32::from(self.pixels.data[y * stride + x][3]) / 255.0;
                    if alpha >= CARD_ALPHA_CUTOFF && projected.intersects_cell(x, y) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    pub(crate) fn scale_uvs(
        &self,
        triangles: &mut [CardTriangle],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        // Clipping UVs and image rows both start at the top left.
        let [u, v] =
            std::array::from_fn(|i| f64::from(self.content[i]) / f64::from(self.canvas[i]));
        ledger.charge_work(triangles.len())?;
        for triangle in triangles {
            control.check()?;
            for uv in &mut triangle.uv {
                uv[0] *= u;
                uv[1] *= v;
            }
        }
        Ok(())
    }
}
