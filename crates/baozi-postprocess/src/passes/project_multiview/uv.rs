use std::{cell::Cell, ops::Range};

use baozi_core::{Primitive, TopologyKind, UvOrigin};

use super::super::{
    PackUvs, UvPackLimits, lightmap_uv as charts,
    normals::{cross, dot, sub},
    pack_uvs::{budget::Work as PackWork, geometry as pack, layout},
};
use super::ProjectMultiviewConfig;
use super::budget::{Buffer, Work, exhausted};
use super::geometry::{Geometry, Triangle};
use super::shelf;
use crate::PostProcessError;

const MAX_RECTS_ISLAND_LIMIT: usize = 256;

pub(super) struct Atlas<'a> {
    pub islands: Buffer<'a, Island>,
    pub faces: Buffer<'a, PackedFace>,
}

pub(super) struct Island {
    pub rect: layout::Rect,
    pub faces: Range<usize>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct PackedFace {
    pub triangle: usize,
    pub uv: [[f32; 2]; 3],
}

pub(super) fn pack<'a>(
    geometry: &Geometry<'_>,
    origin: Option<UvOrigin>,
    config: &ProjectMultiviewConfig,
    work: &'a Work<'_, '_>,
) -> Result<Atlas<'a>, PostProcessError> {
    let mut atlas = Atlas {
        islands: work.buffer(),
        faces: work.buffer(),
    };
    let mut inputs = work.buffer();
    let mut coordinates = work.buffer();
    let resolution = config.resolution();
    for draw in &*geometry.draws {
        work.step()?;
        if !geometry.projectable(draw) {
            continue;
        }
        let triangles = &geometry.triangles[draw.triangles.clone()];
        let mut positions = work.buffer();
        positions.reserve(
            triangles
                .len()
                .checked_mul(3)
                .ok_or_else(|| exhausted("chart memory"))?,
        )?;
        let origin = triangles[0].world[0];
        let radius = geometry.center.radius();
        for triangle in triangles {
            work.step()?;
            for point in local_points(triangle, origin, radius) {
                positions.push(point)?;
            }
        }
        // The chart builder consumes mesh-local positions. Feed it world-space edge lengths
        // with a single common scale so stretching a placement also stretches its charts.
        let allocation = work.charge(positions.len() * size_of::<[f64; 3]>())?;
        let primitive = Primitive::new(TopologyKind::Triangles, positions.to_vec().into());
        drop(positions);
        let chart_work = chart_work(work);
        let mut generated = charts::Buffer::new(&chart_work.memory);
        let mut faces = charts::Buffer::new(&chart_work.memory);
        charts::project_charts(
            &primitive,
            draw.primitive,
            1.0,
            &mut generated,
            &mut faces,
            &chart_work,
        )?;
        let _live = work.charge(chart_work.memory.live.get())?;
        work.charge_steps(chart_work.steps.get())?;
        drop(primitive);
        drop(allocation);
        for chart in &generated.values {
            work.step()?;
            let mut area_uv = 0.0;
            let mut area_world = 0.0;
            let start = atlas.faces.len();
            let min = chart.bounds.min;
            let max = chart.bounds.max;
            let points = &faces.values[chart.faces.clone()];
            // Keep normalized f64 chart points until the final atlas cells are known.
            for face in points {
                work.step()?;
                let [a, b, c] = local_points(
                    &triangles[face.index],
                    triangles[face.index].world[0],
                    radius,
                );
                let area = cross(sub(b, a), sub(c, a));
                area_world += dot(area, area).sqrt();
                area_uv += charts::orient(face.points[0], face.points[1], face.points[2]);
                coordinates.push(face.points)?;
                atlas.faces.push(PackedFace {
                    triangle: draw.triangles.start + face.index,
                    uv: [[0.0; 2]; 3],
                })?;
            }
            let density = (area_world / area_uv).sqrt();
            if !density.is_finite() || density == 0.0 {
                return Err(PostProcessError::invalid(
                    "multiview UV chart has unrepresentable world area",
                ));
            }
            atlas.islands.push(Island {
                rect: layout::Rect::default(),
                faces: start..atlas.faces.len(),
            })?;
            inputs.push(pack::Island::from_weighted_bounds(
                pack::Bounds { min, max },
                density,
            ))?;
        }
    }
    let mut padding = initial_padding(inputs.len(), resolution, config.dilation_px());
    let placements = if inputs.len() <= MAX_RECTS_ISLAND_LIMIT {
        let pass = PackUvs::default()
            .with_target_resolution(resolution)
            .with_padding_px(padding)
            .with_limits(
                UvPackLimits::default()
                    .with_max_comparisons(work.steps_left())
                    .with_max_scratch_bytes(work.remaining()),
            );
        let pack_work = PackWork::new(pass.limits, work.context);
        let packed = layout::pack(&inputs, pass, &pack_work)?;
        work.charge_steps(pack_work.comparisons.get())?;
        let mut out = work.buffer();
        out.reserve(packed.len())?;
        for &placement in &*packed {
            work.step()?;
            out.push(placement)?;
        }
        out
    } else {
        loop {
            if let Some(packed) = shelf::pack(&inputs, resolution, padding, work)? {
                break packed;
            }
            if padding > 1 {
                padding /= 2;
            } else {
                return Err(PostProcessError::invalid(format!(
                    "multiview shelf packer found no feasible layout for {} islands at {resolution}px with {padding}px padding",
                    inputs.len(),
                )));
            }
        }
    };
    let side = f64::from(resolution);
    for (index, (island, placement)) in atlas.islands.iter_mut().zip(&*placements).enumerate() {
        work.step()?;
        island.rect = placement.rect;
        let bounds = inputs[index].bounds;
        let extent = std::array::from_fn::<_, 2, _>(|axis| bounds.max[axis] - bounds.min[axis]);
        let placed_extent = if placement.rotated {
            [placement.extent_px[1], placement.extent_px[0]]
        } else {
            placement.extent_px
        };
        let offset = [placement.rect.x + padding, placement.rect.y + padding].map(f64::from);
        let mut rounded = work.buffer();
        rounded.reserve(island.faces.len())?;
        for face in island.faces.clone() {
            work.step()?;
            let uv = coordinates[face].map(|point| {
                let [u, v] =
                    std::array::from_fn(|axis| (point[axis] - bounds.min[axis]) / extent[axis]);
                let p = if placement.rotated {
                    [1.0 - v, u]
                } else {
                    [u, v]
                };
                std::array::from_fn(|axis| {
                    let value = (offset[axis] + p[axis] * placed_extent[axis]) / side;
                    if axis == 1 {
                        // Both row orders round exactly on this grid, including export UV flips.
                        let step = f64::from(f32::EPSILON) * 0.5;
                        ((value / step).round() * step) as f32
                    } else {
                        value as f32
                    }
                })
            });
            if !uv.into_iter().flatten().all(|p| (0.0..=1.0).contains(&p)) {
                return Err(PostProcessError::invalid(
                    "multiview atlas UV is out of bounds",
                ));
            }
            rounded.push(charts::ProjectedFace::new(
                face,
                uv.map(|point| point.map(f64::from)),
            ))?;
            atlas.faces[face].uv = uv.map(|[u, v]| {
                [
                    u,
                    if origin == Some(UvOrigin::BottomLeft) {
                        1.0 - v
                    } else {
                        v
                    },
                ]
            });
        }
        let verify_bounds = charts::Bounds {
            min: offset.map(|x| x / side),
            max: std::array::from_fn(|axis| (offset[axis] + placed_extent[axis]) / side),
        };
        let verify = chart_work(work);
        if charts::folded_face(&mut rounded, verify_bounds, &verify)?.is_some() {
            return Err(PostProcessError::invalid(
                "multiview atlas UV loses area or overlaps at f32 precision",
            ));
        }
        work.charge_steps(verify.steps.get())?;
    }
    Ok(atlas)
}

fn initial_padding(island_count: usize, resolution: u32, dilation_px: u32) -> u32 {
    let desired = if island_count <= 64 {
        4.max(dilation_px.min(resolution / 16))
            .max(resolution / 512)
    } else {
        dilation_px.clamp(1, 4).min((resolution / 16).max(1))
    };
    let mut padding = desired.min((resolution / 4).max(1));
    let atlas_area = u64::from(resolution) * u64::from(resolution);
    while padding > 1 {
        let cell = u64::from(padding) * 2 + 2;
        let min_needed = (island_count as u64).saturating_mul(cell * cell);
        if min_needed <= atlas_area / 2 {
            break;
        }
        padding /= 2;
    }
    padding.max(1)
}

fn local_points(triangle: &Triangle, origin: [f64; 3], radius: f64) -> [[f64; 3]; 3] {
    triangle.world.map(|point| {
        std::array::from_fn(|axis| {
            let delta = point[axis] - origin[axis];
            if delta.is_finite() {
                delta / radius
            } else {
                point[axis] / radius - origin[axis] / radius
            }
        })
    })
}

fn chart_work<'a, 'ctx>(work: &'a Work<'_, 'ctx>) -> charts::Work<'a, 'ctx> {
    charts::Work {
        context: work.context,
        steps: Cell::new(0),
        max_steps: work.steps_left(),
        memory: charts::Memory {
            live: Cell::new(0),
            limit: work.remaining(),
        },
    }
}
