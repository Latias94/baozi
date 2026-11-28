use baozi_core::TopologyKind;
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{invalid, xml::Element};

use super::{checkpoint, unique_child};

pub(super) struct Run {
    pub(super) indices: Vec<u32>,
    pub(super) face_sizes: Option<Vec<u32>>,
}

pub(super) fn read(
    element: Element<'_>,
    topology: TopologyKind,
    count: usize,
    stride: usize,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
    mut emit: impl FnMut(Run, &ImportContext<'_>) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    for child in element.children() {
        match child.name() {
            "input" | "p" | "extra" => {}
            "vcount" if element.name() == "polylist" => {}
            "ph" if element.name() == "polygons" => {}
            other => {
                return Err(invalid(format_args!(
                    "unexpected {other} element in {}",
                    element.name()
                )));
            }
        }
    }
    match topology {
        TopologyKind::Triangles | TopologyKind::Lines => {
            let p = unique_child(element, "p")?.map_or("", Element::text);
            let corners = corner_count(p, stride, ctx)?;
            let arity = if topology == TopologyKind::Triangles {
                3
            } else {
                2
            };
            if count.checked_mul(arity) != Some(corners) {
                return Err(count_mismatch(element));
            }
            if corners > 0 {
                emit(read_run(p, stride, corners, budget, ctx)?, ctx)?;
            }
        }
        TopologyKind::Polygons if element.name() == "polylist" => {
            let counts = unique_child(element, "vcount")?.map_or("", Element::text);
            let p = unique_child(element, "p")?.map_or("", Element::text);
            let corners = corner_count(p, stride, ctx)?;
            if crate::source::token_count(counts, ctx)? != count {
                return Err(count_mismatch(element));
            }
            let mut total = 0usize;
            for (face, size) in counts.split_ascii_whitespace().enumerate() {
                checkpoint(face, ctx)?;
                total = total
                    .checked_add(polygon_size(size)? as usize)
                    .ok_or_else(|| invalid("polylist corner count overflow"))?;
            }
            if total != corners {
                return Err(invalid("polylist vcount does not cover its index stream"));
            }
            if corners > 0 {
                budget.count_geometry(0, corners)?;
                let mut sizes = budget.array(count, "COLLADA polylist face sizes")?;
                for (face, size) in counts.split_ascii_whitespace().enumerate() {
                    checkpoint(face, ctx)?;
                    sizes.push(polygon_size(size)?);
                }
                let mut indices = index_array(budget, stride, corners)?;
                append_indices(&mut indices, p, ctx)?;
                emit(
                    Run {
                        indices,
                        face_sizes: Some(sizes),
                    },
                    ctx,
                )?;
            }
        }
        TopologyKind::Polygons => {
            if let Some(run) = polygons(element, count, stride, budget, ctx)? {
                emit(run, ctx)?;
            }
        }
        TopologyKind::LineStrip | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            let minimum = if topology == TopologyKind::LineStrip {
                2
            } else {
                3
            };
            if element.children_named("p").count() != count {
                return Err(count_mismatch(element));
            }
            for p in element.children_named("p") {
                let text = p.text();
                let corners = corner_count(text, stride, ctx)?;
                if corners < minimum {
                    return Err(invalid(format_args!(
                        "{} run needs at least {minimum} corners",
                        element.name()
                    )));
                }
                emit(read_run(text, stride, corners, budget, ctx)?, ctx)?;
            }
        }
        _ => unreachable!("only COLLADA mesh topologies are passed here"),
    }
    Ok(())
}

fn polygons(
    element: Element<'_>,
    count: usize,
    stride: usize,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<Run>, ImportError> {
    let mut holes = 0;
    let mut faces = 0;
    let mut corners = 0usize;
    for child in element.children() {
        ctx.check_cancelled()?;
        match child.name() {
            "ph" => holes += 1,
            "p" => {
                let size = corner_count(child.text(), stride, ctx)?;
                check_polygon_size(size)?;
                corners = corners
                    .checked_add(size)
                    .ok_or_else(|| invalid("polygon corner count overflow"))?;
                faces += 1;
            }
            _ => {}
        }
    }
    if faces + holes != count {
        return Err(count_mismatch(element));
    }
    if holes != 0 {
        ctx.recover(
            "collada.polygon_holes",
            format!("COLLADA polygons contain {holes} faces with holes"),
            None,
        )?;
    }
    if corners == 0 {
        return Ok(None);
    }
    budget.count_geometry(0, corners)?;
    let mut sizes = budget.array(faces, "COLLADA polygon face sizes")?;
    let mut indices = index_array(budget, stride, corners)?;
    for p in element.children_named("p") {
        let start = indices.len();
        append_indices(&mut indices, p.text(), ctx)?;
        sizes.push(((indices.len() - start) / stride) as u32);
    }
    Ok(Some(Run {
        indices,
        face_sizes: Some(sizes),
    }))
}

fn read_run(
    text: &str,
    stride: usize,
    corners: usize,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Run, ImportError> {
    budget.count_geometry(0, corners)?;
    let mut indices = index_array(budget, stride, corners)?;
    append_indices(&mut indices, text, ctx)?;
    Ok(Run {
        indices,
        face_sizes: None,
    })
}

fn index_array(
    budget: &DecodeBudget,
    stride: usize,
    corners: usize,
) -> Result<Vec<u32>, ImportError> {
    let scalars = corners
        .checked_mul(stride)
        .ok_or_else(|| invalid("index tuple count overflow"))?;
    budget.array(scalars, "COLLADA index tuples")
}

fn append_indices(
    indices: &mut Vec<u32>,
    text: &str,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    for (index, token) in text.split_ascii_whitespace().enumerate() {
        checkpoint(index, ctx)?;
        indices.push(
            token
                .parse()
                .map_err(|_| invalid("invalid unsigned COLLADA index"))?,
        );
    }
    Ok(())
}

fn corner_count(text: &str, stride: usize, ctx: &ImportContext<'_>) -> Result<usize, ImportError> {
    let scalars = crate::source::token_count(text, ctx)?;
    if !scalars.is_multiple_of(stride) {
        return Err(invalid("index data ends with an incomplete tuple"));
    }
    Ok(scalars / stride)
}

fn polygon_size(token: &str) -> Result<u32, ImportError> {
    let size = token
        .parse::<usize>()
        .map_err(|_| invalid("invalid COLLADA polygon face size"))?;
    check_polygon_size(size)
}

fn check_polygon_size(size: usize) -> Result<u32, ImportError> {
    if size < 3 {
        return Err(invalid("a COLLADA polygon needs at least 3 corners"));
    }
    u32::try_from(size).map_err(|_| invalid("COLLADA polygon face size exceeds u32"))
}

fn count_mismatch(element: Element<'_>) -> ImportError {
    invalid(format_args!(
        "{} count does not match its face or run data",
        element.name()
    ))
}
