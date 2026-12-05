use baozi_core::{AttributeDomain, Primitive, TexcoordChannel, TexcoordValues};

use super::{
    PackUvs, UvPackDestination,
    budget::{Buffer, Work},
    geometry::{Geometry, Island, UNUSED, source_uv, verify_triangles},
    layout::Placement,
};
use crate::PostProcessError;

pub(super) struct Edit {
    channel: TexcoordChannel,
    append: Option<Vec<TexcoordChannel>>,
}

impl Edit {
    pub fn apply(self, draw: &mut Primitive, destination: usize, clear_frame: bool) {
        if let Some(mut channels) = self.append {
            channels.append(&mut draw.texcoords);
            channels.push(self.channel);
            draw.texcoords = channels;
        } else {
            draw.texcoords[destination] = self.channel;
        }
        if clear_frame {
            draw.tangents = None;
            draw.bitangents = None;
        }
    }
}

pub(super) fn stage(
    draw: &Primitive,
    pass: PackUvs,
    destination: usize,
    geometry: &Geometry<'_>,
    islands: &[Island],
    placements: &[Placement],
    work: &Work<'_, '_>,
) -> Result<Edit, PostProcessError> {
    let input = &draw.texcoords[pass.source_set as usize];
    let owners = if input.domain == AttributeDomain::Vertex {
        vertex_islands(draw, &geometry.corner_islands, work)?
    } else {
        None
    };
    let domain = if owners.is_some() {
        AttributeDomain::Vertex
    } else {
        AttributeDomain::Corner
    };
    let content = Content {
        resolution: f64::from(pass.target_resolution),
        padding: pass.padding_px,
    };
    let rows = owners.as_deref().unwrap_or(&geometry.corner_islands);
    let input_row = |row| {
        if domain == AttributeDomain::Corner && input.domain == AttributeDomain::Vertex {
            draw.vertex_index(row)
        } else {
            row
        }
    };
    let mut coordinates = work.buffer();
    coordinates.reserve_exact(rows.len())?;
    for (row, &island) in rows.iter().enumerate() {
        work.tick(1)?;
        let uv = if island == UNUSED {
            [content.lower(content.padding); 2]
        } else {
            content.transform(
                source_uv(&input.values, input_row(row)),
                &islands[island],
                placements[island],
            )?
        };
        coordinates.push(uv)?;
    }
    let corner_uv = |corner| {
        coordinates[if domain == AttributeDomain::Vertex {
            draw.vertex_index(corner)
        } else {
            corner
        }]
    };
    let source_corner_uv = |corner| {
        source_uv(
            &input.values,
            if input.domain == AttributeDomain::Vertex {
                draw.vertex_index(corner)
            } else {
                corner
            },
        )
    };
    verify_triangles(geometry, corner_uv, Some(source_corner_uv), work)?;
    let values = match &input.values {
        TexcoordValues::Vec2(_) => TexcoordValues::Vec2(coordinates.into_vec()),
        TexcoordValues::Vec3(source) => {
            let mut result = work.buffer();
            result.reserve_exact(rows.len())?;
            for (row, &[u, v]) in coordinates.iter().enumerate() {
                work.tick(1)?;
                let w = source[input_row(row)][2];
                if !w.is_finite() {
                    return Err(PostProcessError::invalid(
                        "UV packing encountered a non-finite third texture coordinate",
                    ));
                }
                result.push([u, v, w])?;
            }
            TexcoordValues::Vec3(result.into_vec())
        }
        _ => unreachable!("validated UV encoding"),
    };
    let (name, append) = if matches!(pass.destination, UvPackDestination::Replace(_)) {
        let name = draw.texcoords[destination]
            .name
            .as_deref()
            .map(|source| {
                let charge = work.charge(source.len())?;
                let mut name = String::new();
                name.try_reserve_exact(source.len())?;
                name.push_str(source);
                charge.retain();
                Ok::<_, PostProcessError>(name)
            })
            .transpose()?;
        (name, None)
    } else {
        // Reserve on a separate vector so allocation failure leaves even the source capacity intact.
        let mut channels = work.buffer();
        channels.reserve_exact(
            destination
                .checked_add(1)
                .ok_or_else(|| super::budget::exhausted("max_scratch_bytes"))?,
        )?;
        (None, Some(channels.into_vec()))
    };
    Ok(Edit {
        channel: TexcoordChannel {
            name,
            domain,
            values,
        },
        append,
    })
}

fn vertex_islands<'a>(
    draw: &Primitive,
    corners: &[usize],
    work: &'a Work<'_, '_>,
) -> Result<Option<Buffer<'a, usize>>, PostProcessError> {
    let mut owners = work.filled(draw.positions.len(), UNUSED)?;
    for (corner, &island) in corners.iter().enumerate() {
        work.tick(1)?;
        let owner = &mut owners[draw.vertex_index(corner)];
        if *owner != UNUSED && *owner != island {
            return Ok(None);
        }
        *owner = island;
    }
    Ok(Some(owners))
}

struct Content {
    resolution: f64,
    padding: u32,
}

impl Content {
    fn lower(&self, pixel: u32) -> f32 {
        let value = (f64::from(pixel) / self.resolution) as f32;
        if self.pixel_offset(value, pixel) < 0.0 {
            value.next_up()
        } else {
            value
        }
    }

    fn pixel_offset(&self, coordinate: f32, pixel: u32) -> f64 {
        f64::from(coordinate).mul_add(self.resolution, -f64::from(pixel))
    }

    fn transform(
        &self,
        uv: [f32; 2],
        island: &Island,
        placement: Placement,
    ) -> Result<[f32; 2], PostProcessError> {
        let extent = island.bounds.extent();
        let fraction = std::array::from_fn::<_, 2, _>(|axis| {
            (f64::from(uv[axis]) - island.bounds.min[axis]) / extent[axis]
        });
        let [u, v] = std::array::from_fn(|axis| fraction[axis] * placement.extent_px[axis]);
        let offset = if placement.rotated {
            [placement.extent_px[1] - v, u]
        } else {
            [u, v]
        };
        let rect = placement.rect;
        let min = [rect.x + self.padding, rect.y + self.padding];
        let max = [rect.right() - self.padding, rect.bottom() - self.padding];
        let output = std::array::from_fn(|axis| {
            (f64::from(self.lower(min[axis])) + offset[axis] / self.resolution) as f32
        });
        for (axis, &coordinate) in output.iter().enumerate() {
            if !(0.0..=1.0).contains(&coordinate)
                || self.pixel_offset(coordinate, min[axis]) < 0.0
                || self.pixel_offset(coordinate, max[axis]) > 0.0
            {
                return Err(PostProcessError::invalid(
                    "UV packing could not preserve pixel padding at f32 precision",
                ));
            }
        }
        Ok(output)
    }
}
