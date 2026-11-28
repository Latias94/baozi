//! Indexed COLLADA meshes with independent corner attribute streams.

use baozi_core::{Positions, Primitive, TopologyKind};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    invalid, push,
    source::unique_child,
    xml::{Document, Element},
};

mod inputs;
mod topology;

use inputs::{Layout, PositionInput, Sources};

const UNMAPPED: u32 = u32::MAX;

pub(crate) struct Geometry<'a> {
    pub(crate) parts: Vec<Part<'a>>,
    /// Includes positions that no face references.
    pub(crate) control_point_count: usize,
}

pub(crate) struct Part<'a> {
    pub(crate) primitive: Primitive,
    pub(crate) material: Option<&'a str>,
    /// Original POSITION accessor row for each output vertex.
    pub(crate) control_points: Vec<u32>,
}

pub(crate) fn read<'a>(
    geometry: Element<'a>,
    doc: &'a Document<'a>,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Geometry<'a>, ImportError> {
    if geometry.name() != "geometry" {
        return Err(invalid("expected a geometry element"));
    }
    let mut bodies = geometry
        .children()
        .filter(|child| matches!(child.name(), "mesh" | "convex_mesh" | "spline" | "brep"));
    let body = bodies
        .next()
        .ok_or_else(|| invalid("geometry is missing its mesh or other body"))?;
    if bodies.next().is_some() {
        return Err(invalid("geometry has more than one body"));
    }
    if body.name() != "mesh" {
        ctx.recover(
            "collada.geometry_body",
            format!("unsupported COLLADA {} geometry", body.name()),
            None,
        )?;
        return Ok(Geometry {
            parts: Vec::new(),
            control_point_count: 0,
        });
    }

    let mut sources = Sources::new(body, doc, budget, ctx)?;
    let vertices =
        unique_child(body, "vertices")?.ok_or_else(|| invalid("mesh has no vertices element"))?;
    let positions = PositionInput::read(vertices, &mut sources, budget, ctx)?;
    let control_point_count = positions.count(&sources);
    if control_point_count > u32::MAX as usize {
        return Err(invalid("mesh control point count exceeds u32"));
    }
    let mut parts = Vec::new();
    let mut remap = Vec::new();
    for child in body.children() {
        ctx.check_cancelled()?;
        let kind = match child.name() {
            "source" | "vertices" | "extra" => continue,
            "triangles" => TopologyKind::Triangles,
            "polylist" | "polygons" => TopologyKind::Polygons,
            "lines" => TopologyKind::Lines,
            "linestrips" => TopologyKind::LineStrip,
            "trifans" => TopologyKind::TriangleFan,
            "tristrips" => TopologyKind::TriangleStrip,
            name => {
                ctx.recover(
                    "collada.mesh_element",
                    format!("unsupported COLLADA mesh element {name}"),
                    None,
                )?;
                continue;
            }
        };
        let count = crate::source::number(child, "count", None)?;
        let material = child
            .attr("material")
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let Some(layout) = Layout::read(child, vertices, count, &mut sources, budget, ctx)? else {
            // The schema permits a vacant primitive without an input or index list.
            topology::read(child, kind, count, 1, budget, ctx, |_, _| {
                Err(invalid("a nonempty primitive is missing its VERTEX input"))
            })?;
            continue;
        };
        topology::read(
            child,
            kind,
            count,
            layout.stride,
            budget,
            ctx,
            |run, ctx| {
                if remap.is_empty() {
                    remap = budget.array(control_point_count, "COLLADA control point remap")?;
                    for point in 0..control_point_count {
                        checkpoint(point, ctx)?;
                        remap.push(UNMAPPED);
                    }
                }
                let tuples = run.indices.chunks_exact(layout.stride);
                let projection = positions.project(
                    &sources,
                    tuples.clone().map(|tuple| tuple[layout.position_offset]),
                    &mut remap,
                    budget,
                    ctx,
                )?;
                let mut primitive = Primitive::new(kind, Positions::F64(projection.positions));
                primitive.indices = Some(projection.indices);
                primitive.polygon_face_sizes = run.face_sizes;
                layout.project(&mut primitive, &sources, tuples, budget, ctx)?;
                push(
                    &mut parts,
                    Part {
                        primitive,
                        material,
                        control_points: projection.control_points,
                    },
                    ctx,
                )
            },
        )?;
    }
    if parts.is_empty() && control_point_count > 0 {
        // A morph target may supply positions without drawable faces.
        budget.count_geometry(control_point_count, 0)?;
        let values = positions.all_rows(&sources, budget, ctx)?;
        let mut control_points = budget.array(control_point_count, "COLLADA control points")?;
        for index in 0..control_point_count {
            checkpoint(index, ctx)?;
            control_points.push(index as u32);
        }
        let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F64(values));
        primitive.indices = Some(Vec::new());
        push(
            &mut parts,
            Part {
                primitive,
                material: None,
                control_points,
            },
            ctx,
        )?;
    }
    Ok(Geometry {
        parts,
        control_point_count,
    })
}

/// Reads all POSITION accessor rows in control point order without reading any faces.
pub(crate) fn read_positions<'a>(
    geometry: Element<'a>,
    doc: &'a Document<'a>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Vec<[f64; 3]>, ImportError> {
    if geometry.name() != "geometry" {
        return Err(invalid("expected a geometry element"));
    }
    let mesh =
        unique_child(geometry, "mesh")?.ok_or_else(|| invalid("geometry has no mesh positions"))?;
    let vertices =
        unique_child(mesh, "vertices")?.ok_or_else(|| invalid("mesh has no vertices element"))?;
    let mut sources = Sources::new(mesh, doc, budget, ctx)?;
    let input = PositionInput::read(vertices, &mut sources, budget, ctx)?;
    input.all_rows(&sources, budget, ctx)
}

fn checkpoint(index: usize, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    if index & 4095 == 0 {
        ctx.check_cancelled()?;
    }
    Ok(())
}
