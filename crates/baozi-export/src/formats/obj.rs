//! Wavefront OBJ geometry and companion MTL libraries.

mod mtl;

use std::{
    borrow::Cow,
    collections::{HashMap, hash_map::Entry},
    io::{self, Write},
};

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, CustomAttributeData, Mat4, MetadataValue,
    NormalTransform, Positions, Primitive, Scene, SceneSpace, TexcoordChannel, TexcoordValues,
    TopologyKind, TypedAttribute, UvOrigin, Vec3,
};

use crate::context::EncodeProgress;
use crate::util::{PlacementName, placements, reverse_winding_for_ccw_cross, warn_flattened_scene};
use crate::{ExportContext, ExportError, ExportErrorKind, ExportFormatInfo, FormatExporter};

/// Exports visible Wavefront geometry and, when supported, material and image sidecars.
#[derive(Debug, Default, Clone, Copy)]
pub struct ObjExporter;

impl FormatExporter for ObjExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("obj", "Wavefront OBJ", &["obj"])
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        warn_flattened_scene(scene, ctx, |mesh, key, value| match (key, value) {
            ("obj:ordinal", MetadataValue::Uint(_)) => true,
            ("obj:object", MetadataValue::String(value)) => mesh.name.as_ref() == Some(value),
            _ => false,
        })?;
        let space = scene.space;
        if space.handedness.is_some()
            || space.up_axis.is_some()
            || space.front_axis.is_some()
            || space.unit_scale_to_meters.is_some()
        {
            ctx.warn_loss(
                "obj.scene_space",
                "OBJ retains the authored coordinate axes and units numerically but cannot declare them or their handedness",
            )?;
        }
        if scene.name.is_some() {
            ctx.warn_loss("obj.scene_name", "OBJ cannot declare a scene name")?;
        }
        let flip_v = space.uv_origin == Some(UvOrigin::TopLeft);
        let mut objects = Vec::new();
        let mut names = HashMap::new();
        let mut emitted_nodes = vec![false; scene.nodes.len()];
        let mut totals = Indices::default();
        let mut elements = 0_u64;
        let mut has_smoothing_state = false;
        let mut warned_empty_mesh_name = false;
        let worlds = scene.compute_world_transforms();
        for placement in placements(scene, &worlds) {
            ctx.check_cancelled()?;
            if placement
                .instance
                .is_some_and(|id| !scene[id].collision_role.is_visual())
            {
                continue;
            }
            let mesh = &scene[placement.mesh];
            if !warned_empty_mesh_name && mesh.name.as_deref() == Some("") {
                ctx.warn_loss("obj.object_name", "OBJ cannot declare an empty mesh name")?;
                warned_empty_mesh_name = true;
            }
            let frame = Frame::new(placement.transform, space)?;
            let mut geometry = Vec::new();
            for primitive in &mesh.primitives {
                ctx.check_cancelled()?;
                use TopologyKind::*;
                let surface = match primitive.topology {
                    Triangles | TriangleStrip | TriangleFan | Polygons => true,
                    Points | Lines | LineStrip | LineLoop => false,
                    _ => {
                        ctx.warn_loss(
                            "obj.topology",
                            "OBJ omits unsupported primitive topologies",
                        )?;
                        continue;
                    }
                };
                if primitive.face_count() == 0 {
                    ctx.warn_loss(
                        "obj.empty_geometry",
                        "OBJ omits primitives with no elements",
                    )?;
                    continue;
                }
                elements = elements.saturating_add(primitive.face_count() as u64);
                if surface {
                    if primitive.smoothing_groups.is_some() {
                        has_smoothing_state = true;
                    } else if has_smoothing_state && primitive.normals.is_none() {
                        ctx.warn_loss("obj.smoothing_default", "OBJ needs an explicit smoothing state here; these faces will be marked hard")?;
                    }
                }
                geometry.push(Geometry::prepare(
                    primitive,
                    surface,
                    &frame,
                    &mut totals,
                    ctx,
                )?);
            }
            if geometry.is_empty() {
                ctx.warn_loss("obj.empty_geometry", "OBJ omits objects with no elements")?;
                continue;
            }
            let mesh_name = mesh.name.as_deref().filter(|name| !name.is_empty());
            let node_name = placement
                .node
                .and_then(|node| {
                    emitted_nodes[node.index()] = true;
                    scene[node].name.as_deref()
                })
                .filter(|name| !name.is_empty());
            let name = node_name.or(mesh_name);
            if mesh_name
                .zip(name)
                .is_some_and(|(mesh, object)| mesh != object)
            {
                ctx.warn_loss(
                    "obj.object_name",
                    "OBJ can only store one name per placed mesh",
                )?;
            }
            let name_owner = PlacementName::source(placement, node_name);
            if let Entry::Vacant(entry) = names.entry(name_owner) {
                entry.insert(statement_name(name.unwrap_or_default(), "object", ctx)?);
            }
            objects.push((name_owner, frame, geometry));
        }
        if scene
            .nodes
            .iter()
            .zip(emitted_nodes)
            .any(|(node, emitted)| {
                node.name
                    .as_deref()
                    .is_some_and(|name| !emitted || name.is_empty())
                    && (node.mesh_instances.is_empty()
                        || !node.children.is_empty()
                        || node
                            .mesh_instances
                            .iter()
                            .any(|&id| scene[id].collision_role.is_visual()))
            })
        {
            ctx.warn_loss(
                "obj.node_name",
                "OBJ omits names of nodes without exported geometry and cannot declare an empty node name",
            )?;
        }
        if objects.is_empty() {
            return Err(
                ExportErrorKind::InvalidData("OBJ needs at least one element".into()).into(),
            );
        }

        let mut library = mtl::prepare(scene, flip_v, ctx)?;
        if let Some(library) = &mut library {
            library.write_sidecars(ctx)?;
            writeln!(writer, "mtllib {}", library.filename)?;
        }

        let mut output = Output {
            writer,
            material: None,
            smoothing: None,
        };
        let total = [totals.vertex, totals.texcoord, totals.normal]
            .into_iter()
            .fold(elements, |total, rows| total.saturating_add(rows as u64));
        let mut progress = EncodeProgress::new(ctx, total);
        for (name_owner, frame, primitives) in objects {
            ctx.check_cancelled()?;
            let name = &names[&name_owner];
            if name.is_empty() {
                writeln!(output.writer, "o")?;
            } else {
                writeln!(output.writer, "o {name}")?;
            }
            for geometry in primitives {
                let material = library.as_ref().and_then(|library| {
                    geometry
                        .primitive
                        .material_for_variant(None)
                        .map(|id| library.names[id.index()].as_str())
                });
                geometry.write_rows(&frame, flip_v, output.writer, ctx, &mut progress)?;
                output.use_material(material)?;
                geometry.write_elements(&mut output, frame.reverse_winding, ctx, &mut progress)?;
            }
        }
        Ok(())
    }
}

fn statement_name<'a>(
    name: &'a str,
    kind: &str,
    ctx: &mut ExportContext<'_>,
) -> Result<Cow<'a, str>, ExportError> {
    const MAX_NAME_BYTES: usize = 64 * 1024;
    let unsafe_char = |ch: char| ch.is_control() || ch == '#' || (kind == "material" && ch == '"');
    if name.len() <= MAX_NAME_BYTES
        && name == name.trim_ascii()
        && !name.ends_with('\\')
        && !name.contains(unsafe_char)
    {
        return Ok(Cow::Borrowed(name));
    }
    ctx.warn_loss(
        "obj.name",
        format!("OBJ cannot spell this {kind} name verbatim"),
    )?;
    let mut clean = String::new();
    for ch in name.trim_ascii().chars() {
        let ch = if unsafe_char(ch) { '_' } else { ch };
        if clean.len() + ch.len_utf8() > MAX_NAME_BYTES {
            break;
        }
        clean.push(ch);
    }
    clean.truncate(clean.trim_ascii_end().len());
    if clean.ends_with('\\') {
        clean.pop();
        clean.push('_');
    }
    Ok(Cow::Owned(clean))
}

struct Frame {
    world: Mat4,
    normal_transform: NormalTransform,
    preserve_normals: bool,
    reverse_winding: bool,
}

impl Frame {
    fn new(world: Mat4, space: SceneSpace) -> Result<Self, ExportError> {
        let normal_transform = world
            .normal_transform()
            .filter(|_| world.is_finite() && world.is_affine())
            .ok_or_else(|| {
                ExportErrorKind::InvalidData("non-finite or non-affine OBJ placement".into())
            })?;
        Ok(Self {
            world,
            normal_transform,
            preserve_normals: world.columns[..3] == Mat4::IDENTITY.columns[..3],
            reverse_winding: reverse_winding_for_ccw_cross(space, normal_transform.is_reflected()),
        })
    }

    fn position(&self, point: [f64; 3]) -> [f64; 3] {
        if self.world == Mat4::IDENTITY {
            point
        } else {
            self.world.transform_point3_f64(point)
        }
    }

    fn normal(&self, normal: [f32; 3]) -> [f32; 3] {
        if self.preserve_normals {
            return normal;
        }
        self.normal_transform
            .transform(normal.into())
            .map_or([0.0; 3], Vec3::to_array)
    }
}

#[derive(Clone, Copy, Default)]
struct Indices {
    vertex: usize,
    texcoord: usize,
    normal: usize,
}

struct Geometry<'a> {
    primitive: &'a Primitive,
    texcoord: Option<&'a TexcoordChannel>,
    normals: Option<&'a TypedAttribute<[f32; 3]>>,
    color: Option<&'a ColorChannel>,
    color_widths: Option<&'a [u32]>,
    starts: Indices,
}

impl<'a> Geometry<'a> {
    fn prepare(
        primitive: &'a Primitive,
        surface: bool,
        frame: &Frame,
        totals: &mut Indices,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Self, ExportError> {
        if !matches!(primitive.positions, Positions::F32(_) | Positions::F64(_)) {
            ctx.warn_loss(
                "obj.position_encoding",
                "OBJ writes unsupported position encodings as double-precision XYZ coordinates",
            )?;
        }
        let points = primitive.topology == TopologyKind::Points;
        if !surface && primitive.smoothing_groups.is_some() {
            ctx.warn_loss(
                "obj.smoothing",
                "OBJ smoothing groups apply only to polygonal faces",
            )?;
        }
        if primitive.tangents.is_some() || primitive.bitangents.is_some() {
            ctx.warn_loss("obj.tangent_frame", "OBJ omits tangents and bitangents")?;
        }
        if primitive.bounds.is_some() {
            ctx.warn_loss("obj.bounds", "OBJ omits authored primitive bounds")?;
        }
        let normals = match &primitive.normals {
            Some(_) if !surface => {
                ctx.warn_loss(
                    "obj.normals",
                    "OBJ points and lines cannot reference normals",
                )?;
                None
            }
            Some(_) if frame.normal_transform.is_singular() => {
                ctx.warn_loss(
                    "obj.normals",
                    "OBJ cannot bake normals through a singular placement",
                )?;
                None
            }
            Some(normals) if !obj_attribute_domain(normals.domain) => {
                ctx.warn_loss(
                    "obj.normals",
                    "OBJ omits normals in unsupported attribute domains",
                )?;
                None
            }
            normals => normals.as_ref(),
        };
        let texcoord = if points {
            if !primitive.texcoords.is_empty() {
                ctx.warn_loss(
                    "obj.texcoords",
                    "OBJ points cannot reference texture coordinates",
                )?;
            }
            None
        } else {
            if primitive.texcoords.len() > 1 {
                ctx.warn_loss(
                    "obj.texcoords",
                    "OBJ can only store the first texture coordinate channel",
                )?;
            }
            let mut texcoord = primitive.texcoord(0);
            if texcoord.is_some_and(|channel| {
                !obj_attribute_domain(channel.domain)
                    || !matches!(
                        channel.values,
                        TexcoordValues::Vec2(_) | TexcoordValues::Vec3(_)
                    )
            }) {
                ctx.warn_loss(
                    "obj.texcoords",
                    "OBJ omits unsupported texture coordinate layouts",
                )?;
                texcoord = None;
            }
            if texcoord.is_some_and(|channel| channel.name.is_some()) {
                ctx.warn_loss(
                    "obj.texcoord_name",
                    "OBJ omits texture coordinate channel names",
                )?;
            }
            texcoord
        };

        let color = primitive.colors.iter().find(|channel| {
            channel.domain == AttributeDomain::Vertex
                && channel.color_space == ColorInterpretation::LinearColor
        });
        if primitive.colors.len() > usize::from(color.is_some()) {
            ctx.warn_loss(
                "obj.vertex_colors",
                "OBJ can only store one linear vertex color channel",
            )?;
        }
        if color.is_some_and(|channel| channel.name.is_some()) {
            ctx.warn_loss("obj.color_name", "OBJ omits vertex color channel names")?;
        }
        let mut color_widths = None;
        for attribute in &primitive.custom_attributes {
            if color_widths.is_none()
                && let Some(color) = color
                && attribute.name == "obj:color_components"
                && attribute.domain == AttributeDomain::Vertex
                && attribute.lanes == 1
                && let CustomAttributeData::U32(widths) = &attribute.data
                && widths
                    .iter()
                    .zip(&color.values)
                    .all(|(&width, rgba)| match width {
                        0 => *rgba == [1.0; 4],
                        3 => rgba[3] == 1.0,
                        4 => true,
                        _ => false,
                    })
            {
                color_widths = Some(widths.as_slice());
            } else {
                ctx.warn_loss(
                    "obj.custom_attributes",
                    "OBJ omits custom geometry attributes",
                )?;
            }
        }

        if frame.world != Mat4::IDENTITY {
            for index in 0..primitive.positions.len() {
                ctx.check_cancelled()?;
                if !frame
                    .position(primitive.positions.get_f64(index))
                    .into_iter()
                    .all(f64::is_finite)
                {
                    return Err(ExportError::invalid_data("non-finite baked OBJ position"));
                }
            }
        }

        let starts = *totals;
        let add = |total: &mut usize, more: usize| {
            *total = total
                .checked_add(more)
                .filter(|&end| u32::try_from(end).is_ok())
                .ok_or_else(|| {
                    ExportErrorKind::InvalidData("OBJ index table exceeds u32".into())
                })?;
            Ok::<(), ExportError>(())
        };
        add(&mut totals.vertex, primitive.positions.len())?;
        add(
            &mut totals.texcoord,
            texcoord.map_or(0, |channel| channel.values.len()),
        )?;
        add(
            &mut totals.normal,
            normals.map_or(0, |attribute| attribute.values.len()),
        )?;
        Ok(Self {
            primitive,
            texcoord,
            normals,
            color,
            color_widths,
            starts,
        })
    }

    fn write_rows(
        &self,
        frame: &Frame,
        flip_v: bool,
        writer: &mut dyn Write,
        ctx: &ExportContext<'_>,
        progress: &mut EncodeProgress<'_, '_>,
    ) -> Result<(), ExportError> {
        let compact = self.primitive.positions.as_f32().is_some();
        for index in 0..self.primitive.positions.len() {
            ctx.check_cancelled()?;
            writer.write_all(b"v")?;
            for coordinate in frame.position(self.primitive.positions.get_f64(index)) {
                let narrow = coordinate as f32;
                if compact && f64::from(narrow) == coordinate {
                    write!(writer, " {narrow}")?;
                } else {
                    write!(writer, " {coordinate:e}")?;
                }
            }
            if let Some(color) = self.color {
                let rgba = color.values[index];
                let width = self.color_widths.map_or_else(
                    || if rgba[3] == 1.0 { 3 } else { 4 },
                    |widths| widths[index],
                );
                for value in &rgba[..width as usize] {
                    write!(writer, " {value}")?;
                }
            }
            writeln!(writer)?;
            progress.advance(1)?;
        }
        if let Some(channel) = self.texcoord {
            let v = |value| if flip_v { 1.0 - value } else { value };
            match &channel.values {
                TexcoordValues::Vec2(values) => {
                    for &[u, y] in values {
                        ctx.check_cancelled()?;
                        writeln!(writer, "vt {u} {}", v(y))?;
                        progress.advance(1)?;
                    }
                }
                TexcoordValues::Vec3(values) => {
                    for &[u, y, w] in values {
                        ctx.check_cancelled()?;
                        writeln!(writer, "vt {u} {} {w}", v(y))?;
                        progress.advance(1)?;
                    }
                }
                _ => unreachable!("checked OBJ texture coordinate layout"),
            }
        }
        if let Some(normals) = self.normals {
            for &normal in &normals.values {
                ctx.check_cancelled()?;
                let [x, y, z] = frame.normal(normal);
                writeln!(writer, "vn {x} {y} {z}")?;
                progress.advance(1)?;
            }
        }
        Ok(())
    }

    fn write_elements(
        &self,
        out: &mut Output<'_>,
        reverse: bool,
        ctx: &ExportContext<'_>,
        progress: &mut EncodeProgress<'_, '_>,
    ) -> Result<(), ExportError> {
        use TopologyKind::*;

        let primitive = self.primitive;
        let topology = primitive.topology;
        if matches!(topology, LineStrip | LineLoop)
            && self
                .texcoord
                .is_none_or(|uv| uv.domain != AttributeDomain::Face)
        {
            let closing = (topology == LineLoop).then_some(0);
            self.write_element(
                out.writer,
                "l",
                0,
                (0..primitive.corner_count()).chain(closing),
                false,
                ctx,
            )?;
            return progress.advance(primitive.face_count() as u64);
        }
        let mut polygon_start = 0;
        for face in 0..primitive.face_count() {
            ctx.check_cancelled()?;
            if matches!(topology, Triangles | TriangleStrip | TriangleFan | Polygons) {
                out.smoothing(
                    primitive
                        .smoothing_groups
                        .as_ref()
                        .map(|groups| groups[face]),
                )?;
            }
            match topology {
                Points => {
                    self.write_element(out.writer, "p", face, std::iter::once(face), false, ctx)?
                }
                Lines => {
                    self.write_element(out.writer, "l", face, 2 * face..2 * face + 2, false, ctx)?
                }
                LineStrip | LineLoop => {
                    let next = (face + 1) % primitive.corner_count();
                    self.write_element(
                        out.writer,
                        "l",
                        face,
                        [face, next].into_iter(),
                        false,
                        ctx,
                    )?;
                }
                Triangles | TriangleStrip | TriangleFan => {
                    let corners = primitive.triangle_corners(face).ok_or_else(|| {
                        ExportErrorKind::InvalidData("invalid OBJ triangle corners".into())
                    })?;
                    self.write_element(out.writer, "f", face, corners.into_iter(), reverse, ctx)?;
                }
                Polygons => {
                    let end = polygon_start
                        + primitive
                            .polygon_face_sizes
                            .as_ref()
                            .expect("validated polygons")[face] as usize;
                    self.write_element(out.writer, "f", face, polygon_start..end, reverse, ctx)?;
                    polygon_start = end;
                }
                _ => unreachable!("checked OBJ topology"),
            }
            progress.advance(1)?;
        }
        Ok(())
    }

    fn write_element(
        &self,
        writer: &mut dyn Write,
        keyword: &str,
        face: usize,
        mut corners: impl DoubleEndedIterator<Item = usize>,
        reverse: bool,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        writer.write_all(keyword.as_bytes())?;
        if reverse {
            self.write_corner(
                writer,
                face,
                corners.next().expect("validated face has corners"),
            )?;
            for corner in corners.rev() {
                ctx.check_cancelled()?;
                self.write_corner(writer, face, corner)?;
            }
        } else {
            for corner in corners {
                ctx.check_cancelled()?;
                self.write_corner(writer, face, corner)?;
            }
        }
        writeln!(writer)?;
        Ok(())
    }

    fn write_corner(&self, writer: &mut dyn Write, face: usize, corner: usize) -> io::Result<()> {
        let vertex = self.primitive.vertex_index(corner);
        let domain_index = |domain| match domain {
            AttributeDomain::Vertex => vertex,
            AttributeDomain::Corner => corner,
            AttributeDomain::Face => face,
            _ => unreachable!("checked OBJ attribute domain"),
        };
        write!(writer, " {}", self.starts.vertex + vertex + 1)?;
        if let Some(uv) = self.texcoord {
            write!(
                writer,
                "/{}",
                self.starts.texcoord + domain_index(uv.domain) + 1
            )?;
        }
        if let Some(normal) = self.normals {
            if self.texcoord.is_none() {
                writer.write_all(b"/")?;
            }
            write!(
                writer,
                "/{}",
                self.starts.normal + domain_index(normal.domain) + 1
            )?;
        }
        Ok(())
    }
}

fn obj_attribute_domain(domain: AttributeDomain) -> bool {
    matches!(
        domain,
        AttributeDomain::Vertex | AttributeDomain::Corner | AttributeDomain::Face
    )
}

struct Output<'a> {
    writer: &'a mut dyn Write,
    material: Option<&'a str>,
    smoothing: Option<u32>,
}

impl<'a> Output<'a> {
    fn use_material(&mut self, material: Option<&'a str>) -> io::Result<()> {
        if self.material != material {
            if let Some(name) = material {
                writeln!(self.writer, "usemtl {name}")?;
            } else {
                writeln!(self.writer, "usemtl")?;
            }
            self.material = material;
        }
        Ok(())
    }

    fn smoothing(&mut self, smoothing: Option<u32>) -> io::Result<()> {
        let next = smoothing.or(self.smoothing.map(|_| 0));
        if self.smoothing != next {
            match next {
                Some(0) => writeln!(self.writer, "s off")?,
                Some(group) => writeln!(self.writer, "s {group}")?,
                None => {}
            }
            self.smoothing = next;
        }
        Ok(())
    }
}
