use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Write;

use baozi_core::{
    AttributeDomain, LogicalMesh, Mat4, NormalTransform, Positions, Primitive, Scene, SceneSpace,
    TopologyKind, TypedAttribute,
};
use earcut::Earcut;

use crate::context::EncodeProgress;
use crate::util::{PlacementName, placements, reverse_winding_for_ccw_cross, warn_flattened_scene};
use crate::{ExportContext, ExportError, ExportFormatInfo, ExportOption, FormatExporter};

const BINARY_HEADER: &[u8] = b"Baozi STL";
const HEADER_BYTES: usize = 80;
const FACET_BYTES: usize = 50;

/// Selects the STL representation. Both encodings store single-precision facets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum StlEncoding {
    /// Write a binary facet table.
    #[default]
    Binary,
    /// Write text solids and facets.
    Ascii,
}

impl ExportOption for StlEncoding {}

/// Writes world-space STL facets, with one solid per nonempty placement in ASCII.
#[derive(Debug, Clone, Copy, Default)]
pub struct StlExporter;

impl FormatExporter for StlExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("stl", "STL", &["stl"])
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        warn_flattened_scene(scene, ctx, |_, _, _| false)?;
        let encoding = ctx.option::<StlEncoding>().copied().unwrap_or_default();
        let mut solids = Vec::new();
        let mut names = HashMap::new();
        let mut emitted_nodes = vec![false; scene.nodes.len()];
        let mut emitted_meshes = vec![false; scene.meshes.len()];
        let mut facets = 0_u64;
        let mut losses = Losses {
            names: scene.name.is_some(),
            ..Losses::default()
        };

        let worlds = scene.compute_world_transforms();
        for placement in placements(scene, &worlds) {
            ctx.check_cancelled()?;
            if placement
                .instance
                .is_some_and(|id| !scene[id].collision_role.is_manufacturable())
            {
                continue;
            }
            let mesh = &scene[placement.mesh];
            if !losses.inspect(mesh) {
                continue;
            }
            emitted_meshes[placement.mesh.index()] = true;
            let mesh_name = mesh.name.as_deref();
            let node_name = placement.node.and_then(|node| {
                emitted_nodes[node.index()] = true;
                scene[node].name.as_deref()
            });
            losses.names |= mesh_name == Some("") || node_name == Some("");
            let node_name = node_name.filter(|name| !name.is_empty());
            let name = node_name.or(mesh_name);
            losses.names |= mesh_name.zip(name).is_some_and(|(mesh, name)| mesh != name);
            let name_owner = PlacementName::source(placement, node_name);
            let raw_name = name.unwrap_or_default();
            if encoding == StlEncoding::Ascii {
                names
                    .entry(name_owner)
                    .or_insert_with(|| solid_name(raw_name, &mut losses.names));
            } else {
                // The importer reconstructs this synthetic label from any binary STL.
                losses.names |= !matches!(raw_name, "" | "<STL_BINARY>");
            }
            solids.push(Solid {
                mesh,
                name_owner,
                transform: FacetTransform::new(placement.transform, scene.space, 1.0)?,
            });
        }
        losses.hierarchy =
            emitted_nodes.contains(&false) || scene.nodes.iter().any(|node| node.parent.is_some());
        losses.names |= scene
            .nodes
            .iter()
            .zip(emitted_nodes)
            .any(|(node, emitted)| !emitted && node.name.is_some());
        losses.names |= scene
            .meshes
            .iter()
            .zip(emitted_meshes)
            .any(|(mesh, emitted)| !emitted && mesh.name.is_some());

        // Validate and count the emitted facets before writing the binary header.
        for solid in &solids {
            solid.for_each_facet(ctx, |facet| {
                facets = facets.saturating_add(1);
                if encoding == StlEncoding::Binary && facets > u64::from(u32::MAX) {
                    return Err(invalid("binary STL facet count exceeds u32"));
                }
                losses.normals |= facet.normal_lost;
                losses.precision |= facet.position_rounded;
                Ok(())
            })?;
        }
        losses.report(scene, encoding, ctx)?;
        if solids.is_empty() {
            ctx.warn_loss("stl.empty", "STL contains no triangle facets")?;
        }

        ctx.check_cancelled()?;
        match encoding {
            StlEncoding::Binary => write_binary(writer, &solids, facets as u32, ctx),
            StlEncoding::Ascii => write_ascii(writer, &solids, &names, facets, ctx),
        }
    }
}

#[derive(Default)]
struct Losses {
    polygons: bool,
    topology: bool,
    attributes: bool,
    normals: bool,
    precision: bool,
    hierarchy: bool,
    names: bool,
}

impl Losses {
    fn inspect(&mut self, mesh: &LogicalMesh) -> bool {
        let mut has_facets = false;
        for primitive in &mesh.primitives {
            self.attributes |= primitive.tangents.is_some()
                || primitive.bitangents.is_some()
                || !primitive.texcoords.is_empty()
                || !primitive.colors.is_empty()
                || primitive.smoothing_groups.is_some()
                || !primitive.custom_attributes.is_empty()
                || primitive.bounds.is_some();
            let corners = primitive.corner_count();
            let emits_facets = match primitive.topology {
                TopologyKind::Triangles
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan => primitive.face_count() != 0,
                TopologyKind::Polygons => {
                    self.polygons |= corners != 0;
                    corners != 0
                }
                TopologyKind::Points
                | TopologyKind::Lines
                | TopologyKind::LineLoop
                | TopologyKind::LineStrip => {
                    self.topology |= corners != 0;
                    continue;
                }
                _ => {
                    self.topology = true;
                    continue;
                }
            };
            self.precision |= emits_facets && !matches!(primitive.positions, Positions::F32(_));
            has_facets |= emits_facets;
        }
        has_facets
    }

    fn report(
        self,
        scene: &Scene,
        encoding: StlEncoding,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let materials = !scene.materials.is_empty()
            || !scene.textures.is_empty()
            || !scene.samplers.is_empty()
            || !scene.images.is_empty();
        let space = scene.space.handedness.is_some()
            || scene.space.up_axis.is_some()
            || scene.space.front_axis.is_some()
            || scene.space.unit_scale_to_meters.is_some()
            || scene.space.front_face_winding.is_some()
            || scene.space.uv_origin.is_some();
        let name_message = match encoding {
            StlEncoding::Binary => "binary STL omits scene, node, and mesh names",
            StlEncoding::Ascii => "ASCII STL keeps one ASCII solid name per placement",
        };
        for (lost, code, message) in [
            (
                self.polygons,
                "stl.triangulation",
                "STL triangulates polygon faces",
            ),
            (
                self.topology,
                "stl.topology",
                "STL omits points, lines, and unsupported primitive topologies",
            ),
            (
                self.precision,
                "stl.precision",
                "STL uses F32 positions and may round input or transformed coordinates",
            ),
            (
                materials,
                "stl.materials",
                "STL omits materials, textures, images, and samplers",
            ),
            (
                self.attributes,
                "stl.attributes",
                "STL omits tangents, bitangents, texture coordinates, colors, smoothing groups, custom attributes, and bounds",
            ),
            (
                self.normals,
                "stl.normals",
                "STL substitutes geometric normals where authored normals cannot be represented as one normal per facet",
            ),
            (
                space,
                "stl.space",
                "STL cannot store coordinate conventions, units, or UV origin declarations",
            ),
            (
                self.hierarchy,
                "stl.hierarchy",
                "STL flattens node hierarchies and omits nodes without exported facets",
            ),
            (self.names, "stl.names", name_message),
        ] {
            if lost {
                ctx.warn_loss(code, message)?;
            }
        }
        Ok(())
    }
}

fn solid_name<'a>(name: &'a str, lost: &mut bool) -> Cow<'a, str> {
    let trimmed = name.trim_ascii();
    *lost |= trimmed != name;
    let portable = |ch| matches!(ch, '\t' | ' '..='~');
    if trimmed.chars().all(portable) {
        Cow::Borrowed(trimmed)
    } else {
        *lost = true;
        Cow::Owned(
            trimmed
                .chars()
                .map(|ch| if portable(ch) { ch } else { '_' })
                .collect(),
        )
    }
}

struct Solid<'a> {
    mesh: &'a LogicalMesh,
    name_owner: PlacementName,
    transform: FacetTransform,
}

impl Solid<'_> {
    fn for_each_facet(
        &self,
        ctx: &ExportContext<'_>,
        mut visit: impl FnMut(Facet) -> Result<(), ExportError>,
    ) -> Result<(), ExportError> {
        for primitive in &self.mesh.primitives {
            ctx.check_cancelled()?;
            for_each_facet(
                primitive,
                &self.transform,
                primitive.normals.as_ref(),
                ctx,
                &mut visit,
            )?;
        }
        Ok(())
    }
}

struct Facet {
    vertices: [[f32; 3]; 3],
    normal: [f32; 3],
    normal_lost: bool,
    position_rounded: bool,
}

fn for_each_facet(
    primitive: &Primitive,
    transform: &FacetTransform,
    normals: Option<&TypedAttribute<[f32; 3]>>,
    ctx: &ExportContext<'_>,
    mut visit: impl FnMut(Facet) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    for_each_triangle(primitive, transform, ctx, |face, mut corners| {
        ctx.check_cancelled()?;
        if transform.reverse_winding {
            corners.swap(1, 2);
        }
        let indices = corners.map(|corner| primitive.vertex_index(corner));
        let [a, b, c] = indices.map(|index| transform.position(primitive.positions.get_f64(index)));
        let [(a, rounded_a), (b, rounded_b), (c, rounded_c)] = [a?, b?, c?];
        let vertices = [a, b, c];
        let authored = normals.and_then(|normals| {
            let normal = match normals.domain {
                AttributeDomain::Face => normals.values[face],
                AttributeDomain::Vertex | AttributeDomain::Corner => {
                    let slots = if normals.domain == AttributeDomain::Vertex {
                        indices
                    } else {
                        corners
                    };
                    let [a, b, c] = slots.map(|slot| normals.values[slot]);
                    if a != b || a != c {
                        return None;
                    }
                    a
                }
                _ => return None,
            };
            transform.normal(normal)
        });
        visit(Facet {
            vertices,
            normal: authored.unwrap_or_else(|| geometric_normal(vertices)),
            normal_lost: normals.is_some() && authored.is_none(),
            position_rounded: rounded_a || rounded_b || rounded_c,
        })
    })
}

fn for_each_triangle(
    primitive: &Primitive,
    transform: &FacetTransform,
    ctx: &ExportContext<'_>,
    mut visit: impl FnMut(usize, [usize; 3]) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    match primitive.topology {
        TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            for face in 0..primitive.face_count() {
                let corners = primitive
                    .triangle_corners(face)
                    .ok_or_else(|| invalid("invalid STL triangle corners"))?;
                visit(face, corners)?;
            }
        }
        TopologyKind::Polygons => {
            let sizes = primitive
                .polygon_face_sizes
                .as_deref()
                .expect("validated polygon sizes");
            let mut earcut = Earcut::new();
            let mut points = Vec::new();
            let mut triangles = Vec::new();
            let mut start = 0;
            for (face, &size) in sizes.iter().enumerate() {
                let end = start + size as usize;
                triangles.clear();
                if size > 3 {
                    points.clear();
                    points
                        .try_reserve(size as usize)
                        .map_err(|_| invalid("could not reserve STL polygon positions"))?;
                    let position = |corner| {
                        let index = primitive.vertex_index(corner);
                        transform.position(primitive.positions.get_f64(index))
                    };
                    // Project the same coordinates that will be written to the STL facets.
                    let origin = position(start)?.0.map(f64::from);
                    for corner in start..end {
                        ctx.check_cancelled()?;
                        let point = position(corner)?.0.map(f64::from);
                        points.push(std::array::from_fn(|axis| point[axis] - origin[axis]));
                    }
                    triangulate_polygon(&points, &mut earcut, &mut triangles, ctx)?;
                }
                if triangles.is_empty() {
                    for corner in start + 1..end - 1 {
                        visit(face, [start, corner, corner + 1])?;
                    }
                } else {
                    for corners in triangles.as_chunks::<3>().0 {
                        visit(face, corners.map(|corner| start + corner))?;
                    }
                }
                start = end;
            }
        }
        _ => {}
    }
    Ok(())
}

fn triangulate_polygon(
    points: &[[f64; 3]],
    earcut: &mut Earcut<f64>,
    triangles: &mut Vec<usize>,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut previous = points[points.len() - 1];
    let mut normal = [0.0; 3];
    for &point in points {
        ctx.check_cancelled()?;
        let area = cross(previous, point);
        for axis in 0..3 {
            normal[axis] += area[axis];
        }
        previous = point;
    }
    let axis = (0..3)
        .max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .expect("three normal axes");
    let signed_area = normal[axis];
    if signed_area == 0.0 {
        return Ok(());
    }
    let project = |corner: usize| {
        let point = points[corner];
        [point[(axis + 1) % 3], point[(axis + 2) % 3]]
    };
    let turn = |a, b, c| {
        let [[ax, ay], [bx, by], [cx, cy]] = [a, b, c].map(project);
        (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
    };
    let count = points.len();
    let mut strictly_convex = true;
    for corner in 0..count {
        ctx.check_cancelled()?;
        if turn(corner, (corner + 1) % count, (corner + 2) % count) * signed_area <= 0.0 {
            strictly_convex = false;
            break;
        }
    }
    // Preserve the existing fan order for strictly convex rings.
    if strictly_convex {
        return Ok(());
    }
    if count > (i32::MAX as usize) + 1 {
        return Err(invalid("STL polygon exceeds earcut's vertex limit"));
    }
    earcut.earcut((0..count).map(project), &[], triangles);
    ctx.check_cancelled()?;
    if triangles.is_empty() {
        return Err(invalid("could not triangulate STL polygon"));
    }
    for triangle in triangles.as_chunks_mut::<3>().0 {
        ctx.check_cancelled()?;
        let [a, b, c] = *triangle;
        if turn(a, b, c) * signed_area < 0.0 {
            triangle.swap(1, 2);
        }
    }
    Ok(())
}

struct FacetTransform {
    matrix: Mat4,
    units: f64,
    normal_transform: NormalTransform,
    linear_is_identity: bool,
    reverse_winding: bool,
}

impl FacetTransform {
    fn new(matrix: Mat4, space: SceneSpace, units: f64) -> Result<Self, ExportError> {
        let normal_transform = matrix
            .normal_transform()
            .filter(|_| matrix.is_finite() && matrix.is_affine())
            .ok_or_else(|| invalid("STL placement is not a finite affine transform"))?;
        Ok(Self {
            matrix,
            units,
            normal_transform,
            linear_is_identity: matrix.columns[..3] == Mat4::IDENTITY.columns[..3],
            reverse_winding: reverse_winding_for_ccw_cross(space, normal_transform.is_reflected()),
        })
    }

    fn position(&self, position: [f64; 3]) -> Result<([f32; 3], bool), ExportError> {
        const LIMIT: f64 = f32::MAX as f64;
        let world = if self.matrix == Mat4::IDENTITY {
            position
        } else {
            self.matrix.transform_point3_f64(position)
        }
        .map(|value| value * self.units);
        if !world
            .into_iter()
            .all(|value| (-LIMIT..=LIMIT).contains(&value))
        {
            return Err(invalid(
                "STL world-space position exceeds the finite F32 range",
            ));
        }
        let narrowed = world.map(|value| value as f32);
        Ok((narrowed, narrowed.map(f64::from) != world))
    }

    fn normal(&self, normal: [f32; 3]) -> Option<[f32; 3]> {
        if self.linear_is_identity || normal == [0.0; 3] {
            return Some(normal);
        }
        self.normal_transform
            .transform(normal.into())
            .map(|direction| {
                // Keep zero components of computed normals unsigned in ASCII output.
                direction
                    .to_array()
                    .map(|value| if value == 0.0 { 0.0 } else { value })
            })
    }
}

fn cross([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn dot([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> f64 {
    ax * bx + ay * by + az * bz
}

fn unit(vector: [f64; 3]) -> Option<[f32; 3]> {
    let length = dot(vector, vector).sqrt();
    (length > 0.0).then(|| vector.map(|value| (value / length) as f32))
}

fn geometric_normal(vertices: [[f32; 3]; 3]) -> [f32; 3] {
    let [a, b, c] = vertices.map(|vertex| vertex.map(f64::from));
    let edge = |end: [f64; 3]| std::array::from_fn(|i| end[i] - a[i]);
    unit(cross(edge(b), edge(c))).unwrap_or([0.0; 3])
}

fn write_binary(
    writer: &mut dyn Write,
    solids: &[Solid<'_>],
    count: u32,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    writer.write_all(&binary_preamble(count))?;
    let mut progress = EncodeProgress::new(ctx, u64::from(count));
    for solid in solids {
        solid.for_each_facet(ctx, |facet| {
            write_binary_facet(writer, facet)?;
            progress.advance(1)
        })?;
    }
    Ok(())
}

fn binary_preamble(count: u32) -> [u8; HEADER_BYTES + 4] {
    let mut preamble = [0; HEADER_BYTES + 4];
    preamble[..BINARY_HEADER.len()].copy_from_slice(BINARY_HEADER);
    preamble[HEADER_BYTES..].copy_from_slice(&count.to_le_bytes());
    preamble
}

fn write_binary_facet(writer: &mut dyn Write, facet: Facet) -> std::io::Result<()> {
    let mut record = [0; FACET_BYTES];
    let (components, _) = record.as_chunks_mut::<4>();
    let [a, b, c] = facet.vertices;
    for (value, bytes) in [facet.normal, a, b, c]
        .into_iter()
        .flatten()
        .zip(components)
    {
        *bytes = value.to_le_bytes();
    }
    writer.write_all(&record)
}

#[cfg(any(feature = "format-urdf", feature = "format-mjcf"))]
/// Writes a link-local sidecar using geometric normals from the transformed STL corners.
pub(super) fn encode_sidecar(
    primitive: &Primitive,
    matrix: Mat4,
    source_space: SceneSpace,
    units: f64,
    ctx: &ExportContext<'_>,
) -> Result<Vec<u8>, ExportError> {
    let transform = FacetTransform::new(matrix, source_space, units)?;
    let mut bytes = binary_preamble(0).to_vec();
    let mut count = 0_u32;
    for_each_facet(primitive, &transform, None, ctx, |facet| {
        count = count
            .checked_add(1)
            .ok_or_else(|| invalid("binary STL facet count exceeds u32"))?;
        write_binary_facet(&mut bytes, facet)?;
        Ok(())
    })?;
    bytes[HEADER_BYTES..HEADER_BYTES + 4].copy_from_slice(&count.to_le_bytes());
    Ok(bytes)
}

fn write_ascii(
    writer: &mut dyn Write,
    solids: &[Solid<'_>],
    names: &HashMap<PlacementName, Cow<'_, str>>,
    count: u64,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut progress = EncodeProgress::new(ctx, count);
    if solids.is_empty() {
        writer.write_all(b"solid\nendsolid\n")?;
    }
    for solid in solids {
        ctx.check_cancelled()?;
        let name = &names[&solid.name_owner];
        let boundary = |writer: &mut dyn Write, keyword| {
            if name.is_empty() {
                writeln!(writer, "{keyword}")
            } else {
                writeln!(writer, "{keyword} {name}")
            }
        };
        boundary(writer, "solid")?;
        solid.for_each_facet(ctx, |facet| {
            let [x, y, z] = facet.normal;
            writeln!(writer, "  facet normal {x} {y} {z}\n    outer loop")?;
            for [x, y, z] in facet.vertices {
                writeln!(writer, "      vertex {x} {y} {z}")?;
            }
            writer.write_all(b"    endloop\n  endfacet\n")?;
            progress.advance(1)
        })?;
        boundary(writer, "endsolid")?;
    }
    Ok(())
}

fn invalid(message: &str) -> ExportError {
    ExportError::invalid_data(message)
}
