use std::{
    collections::{HashMap, hash_map::Entry},
    io::Write,
};

use baozi_core::{LogicalMesh, MeshId, Positions, Primitive, TopologyKind};

use crate::{ExportContext, ExportError};

use super::{
    MAX_COUNT, ResourceIds, Space, Xml,
    appearance::{Appearance, FaceLosses, Property},
    xml::checked_attribute,
};

pub(super) struct Mesh<'a> {
    pub(super) name: Option<&'a str>,
    pub(super) surfaces: Vec<Surface<'a>>,
}

impl<'a> Mesh<'a> {
    pub(super) fn plan(
        id: MeshId,
        mesh: &'a LogicalMesh,
        space: &Space,
        appearance: &mut Appearance<'a>,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Self, ExportError> {
        ctx.check_cancelled()?;
        let name = checked_attribute(
            mesh.name.as_deref(),
            ctx,
            "3mf.names",
            format_args!("mesh {id} name"),
        )?;
        if !mesh.morph_targets.is_empty() {
            ctx.warn_loss(
                "3mf.morph_targets",
                format!("mesh {id}: 3MF exports the base geometry without morph targets"),
            )?;
        }
        if !mesh.metadata.is_empty() {
            ctx.warn_loss(
                "3mf.metadata",
                format!("mesh {id}: 3MF omits mesh metadata"),
            )?;
        }
        let mut surfaces = Vec::new();
        for (index, primitive) in mesh.primitives.iter().enumerate() {
            let label = format!("mesh {id} primitive {index}");
            if let Some(surface) = Surface::plan(primitive, &label, space, appearance, ids, ctx)? {
                surfaces.push(surface);
            }
        }
        if surfaces.is_empty() {
            ctx.warn_loss(
                "3mf.empty_geometry",
                format!("mesh {id}: 3MF omits meshes with no writable triangles"),
            )?;
        }
        Ok(Self { name, surfaces })
    }
}

pub(super) struct Surface<'a> {
    positions: &'a Positions,
    vertices: Vec<usize>,
    triangles: Vec<Triangle>,
}

struct Triangle {
    vertices: [u32; 3],
    property: Option<Property>,
}

pub(super) enum SolidTopology {
    Closed,
    Welded(WeldedVertices),
    Open,
}

pub(super) struct WeldedVertices {
    positions: Vec<[f64; 3]>,
    remaps: Vec<Vec<u32>>,
}

impl WeldedVertices {
    fn plan(
        surfaces: &[Surface<'_>],
        ctx: &ExportContext<'_>,
    ) -> Result<Option<Self>, ExportError> {
        let mut positions = Vec::new();
        let mut remaps = Vec::with_capacity(surfaces.len());
        let mut index = HashMap::new();
        for (part, surface) in surfaces.iter().enumerate() {
            let mut remap = Vec::with_capacity(surface.vertices.len());
            for (vertex, &source) in surface.vertices.iter().enumerate() {
                if vertex.is_multiple_of(1024) {
                    ctx.check_cancelled()?;
                }
                let position = surface.positions.get_f64(source);
                let key = position.map(|lane| if lane == 0.0 { 0 } else { lane.to_bits() });
                let id = match index.entry(key) {
                    Entry::Occupied(mut entry) => {
                        let (id, previous_part) = entry.get_mut();
                        if *previous_part == part {
                            // Coincident vertices within one surface do not identify a seam.
                            return Ok(None);
                        }
                        *previous_part = part;
                        *id
                    }
                    Entry::Vacant(entry) => {
                        let id = positions.len() as u32;
                        positions.push(position);
                        entry.insert((id, part));
                        id
                    }
                };
                remap.push(id);
            }
            remaps.push(remap);
        }
        Ok(Some(Self { positions, remaps }))
    }
}

impl<'a> Surface<'a> {
    fn plan(
        primitive: &'a Primitive,
        label: &str,
        space: &Space,
        appearance: &mut Appearance<'a>,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<Self>, ExportError> {
        ctx.check_cancelled()?;
        match primitive.topology {
            TopologyKind::Triangles => (),
            TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                ctx.warn_loss(
                    "3mf.topology",
                    format!("{label}: 3MF expands triangle strips and fans into triangle lists"),
                )?;
            }
            _ => {
                ctx.warn_loss(
                    "3mf.topology",
                    format!(
                        "{label}: 3MF omits non-triangle topology {:?}",
                        primitive.topology
                    ),
                )?;
                return Ok(None);
            }
        }
        check_attributes(primitive, label, ctx)?;
        if primitive.face_count() == 0 {
            ctx.warn_loss(
                "3mf.empty_geometry",
                format!("{label}: 3MF omits primitives with no triangles"),
            )?;
            return Ok(None);
        }
        let mut vertices = Vec::new();
        let mut remap = vec![u32::MAX; primitive.positions.len()];
        let mut triangles = Vec::new();
        let mut style = None;
        let mut losses = FaceLosses::default();
        let mut degenerate = false;
        for face in 0..primitive.face_count() {
            if face.is_multiple_of(1024) {
                ctx.check_cancelled()?;
            }
            let mut corners = primitive
                .triangle_corners(face)
                .expect("validated triangle topology");
            if space.reverse_winding {
                corners.swap(1, 2);
            }
            let [a, b, c] = corners.map(|corner| primitive.vertex_index(corner));
            if a == b || a == c || b == c {
                if !degenerate {
                    ctx.warn_loss(
                        "3mf.degenerate_triangle",
                        format!("{label}: 3MF omitted triangles with repeated vertex indices"),
                    )?;
                    degenerate = true;
                }
                continue;
            }
            if style.is_none() {
                style = Some(appearance.plan_style(primitive, label, ids, ctx)?);
            }
            let source = [a, b, c];
            let mut mapped = [0; 3];
            for (target, input) in mapped.iter_mut().zip(source) {
                let index = &mut remap[input];
                if *index == u32::MAX {
                    *index = u32::try_from(vertices.len())
                        .map_err(|_| ExportError::invalid_data("3MF mesh vertex count overflow"))?;
                    vertices.push(input);
                }
                *target = *index;
            }
            let property = appearance.face_properties(
                style.as_ref().expect("triangle style"),
                face,
                (corners, source),
                space.flip_v,
                &mut losses,
            )?;
            triangles.push(Triangle {
                vertices: mapped,
                property,
            });
        }
        if triangles.is_empty() {
            return Ok(None);
        }
        losses.report(label, ctx)?;
        if vertices.len() != primitive.positions.len() {
            ctx.warn_loss(
                "3mf.unused_vertices",
                format!("{label}: 3MF omitted vertices that belong to no writable triangles"),
            )?;
        }
        Ok(Some(Self {
            positions: &primitive.positions,
            vertices,
            triangles,
        }))
    }

    pub(super) fn default_property(&self) -> Option<Property> {
        self.triangles[0].property
    }

    pub(super) fn check_counts(surfaces: &[Self]) -> Result<usize, ExportError> {
        let mut vertices = 0_usize;
        let mut triangles = 0_usize;
        for surface in surfaces {
            vertices = vertices.saturating_add(surface.vertices.len());
            triangles = triangles.saturating_add(surface.triangles.len());
        }
        if vertices > MAX_COUNT || triangles > MAX_COUNT {
            return Err(ExportError::invalid_data(
                "3MF mesh exceeds vertex or triangle count limits",
            ));
        }
        Ok(triangles)
    }

    pub(super) fn solid_topology(
        surfaces: &[Self],
        triangles: usize,
        ctx: &ExportContext<'_>,
    ) -> Result<SolidTopology, ExportError> {
        if triangles < 4 {
            return Ok(SolidTopology::Open);
        }
        if opposite_edges(surfaces, None, ctx)? {
            return Ok(SolidTopology::Closed);
        }
        // The 3MF importer gives each surface property its own vertex arena.
        if surfaces.len() > 1
            && let Some(welded) = WeldedVertices::plan(surfaces, ctx)?
            && opposite_edges(surfaces, Some(&welded), ctx)?
        {
            return Ok(SolidTopology::Welded(welded));
        }
        Ok(SolidTopology::Open)
    }

    pub(super) fn write<W: Write>(
        surfaces: &[Self],
        welded: Option<&WeldedVertices>,
        space: &Space,
        xml: &mut Xml<W>,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        xml.start("mesh", &[])?;
        xml.start("vertices", &[])?;
        if let Some(welded) = welded {
            write_positions(welded.positions.iter().copied(), space, xml, ctx)?;
        } else {
            let positions = surfaces.iter().flat_map(|surface| {
                surface
                    .vertices
                    .iter()
                    .map(|&vertex| surface.positions.get_f64(vertex))
            });
            write_positions(positions, space, xml, ctx)?;
        }
        xml.end("vertices")?;
        xml.start("triangles", &[])?;
        let mut offset = 0;
        for (part, surface) in surfaces.iter().enumerate() {
            for (index, triangle) in surface.triangles.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    ctx.check_cancelled()?;
                }
                let vertices = placement_indices(triangle, part, offset, welded);
                triangle.write(vertices, xml)?;
            }
            offset += surface.vertices.len() as u32;
        }
        xml.end("triangles")?;
        xml.end("mesh")
    }
}

fn write_positions<W: Write>(
    positions: impl Iterator<Item = [f64; 3]>,
    space: &Space,
    xml: &mut Xml<W>,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    for (index, position) in positions.enumerate() {
        if index.is_multiple_of(1024) {
            ctx.check_cancelled()?;
        }
        let [x, y, z] = space.position(position)?.map(|v| v.to_string());
        xml.empty("vertex", &[("x", &x), ("y", &y), ("z", &z)])?;
    }
    Ok(())
}

fn opposite_edges(
    surfaces: &[Surface<'_>],
    welded: Option<&WeldedVertices>,
    ctx: &ExportContext<'_>,
) -> Result<bool, ExportError> {
    let mut edges = HashMap::new();
    let mut pairs = 0;
    let mut offset = 0;
    for (part, surface) in surfaces.iter().enumerate() {
        for (index, triangle) in surface.triangles.iter().enumerate() {
            if index.is_multiple_of(1024) {
                ctx.check_cancelled()?;
            }
            let [a, b, c] = placement_indices(triangle, part, offset, welded);
            if a == b || b == c || c == a {
                return Ok(false);
            }
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let (key, direction) = if from < to {
                    ((from, to), 1)
                } else {
                    ((to, from), 2)
                };
                let seen = edges.entry(key).or_insert(0);
                if *seen & direction != 0 {
                    return Ok(false);
                }
                *seen |= direction;
                pairs += usize::from(*seen == 3);
            }
        }
        offset += surface.vertices.len() as u32;
    }
    Ok(pairs == edges.len())
}

fn placement_indices(
    triangle: &Triangle,
    part: usize,
    offset: u32,
    welded: Option<&WeldedVertices>,
) -> [u32; 3] {
    if let Some(welded) = welded {
        triangle
            .vertices
            .map(|vertex| welded.remaps[part][vertex as usize])
    } else {
        triangle.vertices.map(|vertex| vertex + offset)
    }
}

impl Triangle {
    fn write<W: Write>(&self, vertices: [u32; 3], xml: &mut Xml<W>) -> Result<(), ExportError> {
        let [a, b, c] = vertices.map(|vertex| vertex.to_string());
        let mut attrs = [
            ("v1", a.as_str()),
            ("v2", b.as_str()),
            ("v3", c.as_str()),
            ("", ""),
            ("", ""),
            ("", ""),
            ("", ""),
        ];
        let Some(property) = self.property else {
            return xml.empty("triangle", &attrs[..3]);
        };
        let group = property.group.to_string();
        let [first, second, third] = property.indices.map(|index| index.to_string());
        attrs[3] = ("pid", &group);
        attrs[4] = ("p1", &first);
        let mut len = 5;
        if property.indices[1] != property.indices[0] {
            attrs[len] = ("p2", &second);
            len += 1;
        }
        if property.indices[2] != property.indices[0] {
            attrs[len] = ("p3", &third);
            len += 1;
        }
        xml.empty("triangle", &attrs[..len])
    }
}

fn check_attributes(
    primitive: &Primitive,
    label: &str,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    for (lost, code, reason) in [
        (
            primitive.normals.is_some(),
            "3mf.normals",
            "3MF derives normals from the triangle winding",
        ),
        (
            primitive.tangents.is_some() || primitive.bitangents.is_some(),
            "3mf.tangent_frame",
            "3MF omits tangent frames",
        ),
        (
            primitive.smoothing_groups.is_some(),
            "3mf.smoothing",
            "3MF omits smoothing groups",
        ),
        (
            !primitive.custom_attributes.is_empty(),
            "3mf.custom_attributes",
            "3MF omits custom geometric attributes",
        ),
        (
            primitive.influences.is_some(),
            "3mf.skins",
            "3MF omits joint influences",
        ),
        (
            !primitive.material_variants.is_empty(),
            "3mf.material_variants",
            "3MF keeps the base material assignment",
        ),
        (
            primitive.bounds.is_some(),
            "3mf.bounds",
            "3MF derives bounds from vertices",
        ),
        (
            !primitive.metadata.is_empty(),
            "3mf.metadata",
            "3MF omits primitive metadata",
        ),
    ] {
        if lost {
            ctx.warn_loss(code, format!("{label}: {reason}"))?;
        }
    }
    Ok(())
}
