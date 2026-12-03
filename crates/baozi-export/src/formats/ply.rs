use std::io::{BufWriter, Write};

use baozi_core::{
    Mat4, NormalTransform, Positions, Primitive, Scene, SceneSpace, TopologyKind, Vec3,
};

use crate::context::EncodeProgress;
use crate::util::{placements, reverse_winding_for_ccw_cross, warn_flattened_scene};
use crate::{ExportContext, ExportError, ExportFormatInfo, ExportOption, FormatExporter};

mod properties;
mod writer;

use properties::{Attributes, BoundAttributes, Element, Layout};
use writer::{Rows, Scalar, Unsigned};

/// Encoding used for the PLY 1.0 body.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlyEncoding {
    /// Write the numeric properties in binary little-endian form.
    #[default]
    BinaryLittleEndian,
    /// Write the numeric properties as text.
    Ascii,
}

impl ExportOption for PlyEncoding {}

/// Writes PLY point clouds and polygonal surfaces.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlyExporter;

impl FormatExporter for PlyExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("ply", "Stanford PLY", &["ply"])
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        warn_flattened_scene(scene, ctx, |_, _, _| false)?;
        if !scene.materials.is_empty()
            || !scene.textures.is_empty()
            || !scene.samplers.is_empty()
            || !scene.images.is_empty()
        {
            ctx.warn_loss("ply.materials", "PLY export omits materials and textures")?;
        }
        if scene.name.is_some()
            || scene.nodes.iter().any(|node| node.name.is_some())
            || scene.meshes.iter().any(|mesh| mesh.name.is_some())
        {
            ctx.warn_loss("ply.names", "PLY export omits scene, node, and mesh names")?;
        }
        if scene.space != SceneSpace::UNKNOWN {
            ctx.warn_loss(
                "ply.space",
                "PLY export cannot declare the source coordinate and UV conventions",
            )?;
        }
        if scene
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
            .any(|primitive| primitive.bounds.is_some())
        {
            ctx.warn_loss("ply.bounds", "PLY omits authored primitive bounds")?;
        }

        let encoding = ctx.option::<PlyEncoding>().copied().unwrap_or_default();
        let geometry = Geometry::new(scene, ctx)?;
        let vertex = Layout::new(
            Element::Vertex,
            geometry.sources.iter().map(|source| &source.vertex),
            ctx,
        )?;
        let face = FaceLayout::new(&geometry, vertex.normals(), ctx)?;

        ctx.check_cancelled()?;
        let mut writer = BufWriter::new(writer);
        let format = match encoding {
            PlyEncoding::BinaryLittleEndian => "binary_little_endian",
            PlyEncoding::Ascii => "ascii",
        };
        writeln!(writer, "ply\nformat {format} 1.0")?;
        writeln!(writer, "element vertex {}", geometry.vertices)?;
        let coord_type = if geometry.double { "double" } else { "float" };
        for axis in ["x", "y", "z"] {
            writeln!(writer, "property {coord_type} {axis}")?;
        }
        vertex.declare(&mut writer)?;
        if geometry.faces != 0 {
            face.declare(&mut writer, geometry.faces)?;
        }
        writer.write_all(b"end_header\n")?;

        let mut rows = Rows::new(encoding, &mut writer);
        let total = u64::from(geometry.vertices).saturating_add(geometry.faces as u64);
        let mut progress = EncodeProgress::new(ctx, total);
        for source in &geometry.sources {
            source.write_vertices(&mut rows, &vertex, geometry.double, ctx, &mut progress)?;
        }
        for source in geometry.sources.iter().filter(|source| source.faces() != 0) {
            source.write_faces(&mut rows, &face, ctx, &mut progress)?;
        }
        writer.into_inner().map_err(|error| error.into_error())?;
        Ok(())
    }
}

#[derive(Default)]
struct Geometry<'a> {
    sources: Vec<Source<'a>>,
    vertices: u32,
    faces: usize,
    max_face_corners: u32,
    double: bool,
}

impl<'a> Geometry<'a> {
    fn new(scene: &'a Scene, ctx: &mut ExportContext<'_>) -> Result<Self, ExportError> {
        let mut geometry = Self::default();
        let mut has_points = false;
        let worlds = scene.compute_world_transforms();
        for placement in placements(scene, &worlds) {
            ctx.check_cancelled()?;
            let transform = Transform::new(placement.transform, scene.space)?;
            for primitive in &scene[placement.mesh].primitives {
                ctx.check_cancelled()?;
                let points = match primitive.topology {
                    TopologyKind::Points => true,
                    TopologyKind::Triangles
                    | TopologyKind::TriangleStrip
                    | TopologyKind::TriangleFan
                    | TopologyKind::Polygons => false,
                    TopologyKind::Lines | TopologyKind::LineStrip | TopologyKind::LineLoop => {
                        ctx.warn_loss("ply.lines", "PLY export omits line primitives")?;
                        continue;
                    }
                    _ => {
                        ctx.warn_loss(
                            "ply.topology",
                            "PLY omits unsupported primitive topologies",
                        )?;
                        continue;
                    }
                };
                if !points && primitive.indices.as_ref().is_some_and(Vec::is_empty) {
                    ctx.warn_loss(
                        "ply.empty_surface",
                        "PLY omits surfaces with explicitly empty index lists",
                    )?;
                    continue;
                }
                let vertex_count = if points {
                    primitive.corner_count()
                } else {
                    primitive.positions.len()
                };
                geometry.double |= match primitive.positions {
                    Positions::F32(_) => false,
                    Positions::F64(_) => true,
                    _ => {
                        ctx.warn_loss(
                            "ply.position_encoding",
                            "PLY writes unsupported position encodings as double-precision XYZ coordinates",
                        )?;
                        true
                    }
                };
                if vertex_count == 0 {
                    continue;
                }
                let (vertex, face) = Attributes::collect(primitive, points, &transform, ctx)?;
                let source = Source {
                    primitive,
                    transform,
                    base: geometry.vertices,
                    vertex_count,
                    vertex,
                    face,
                    points,
                };
                has_points |= points;
                geometry.vertices = u32::try_from(vertex_count)
                    .ok()
                    .and_then(|count| geometry.vertices.checked_add(count))
                    .ok_or_else(|| invalid("PLY vertex count exceeds uint range"))?;
                geometry.faces = geometry
                    .faces
                    .checked_add(source.faces())
                    .ok_or_else(|| invalid("PLY face count overflows"))?;
                if source.faces() != 0 {
                    let largest = primitive
                        .polygon_face_sizes
                        .as_deref()
                        .map_or(3, |sizes| sizes.iter().copied().max().unwrap_or(3));
                    geometry.max_face_corners = geometry.max_face_corners.max(largest);
                }
                geometry.double = source.check_transformed_positions(geometry.double, ctx)?;
                geometry.sources.push(source);
            }
        }
        if has_points && geometry.faces != 0 {
            ctx.warn_loss(
                "ply.mixed_topology",
                "PLY stores standalone points as unreferenced vertices when faces are present",
            )?;
        }
        Ok(geometry)
    }
}

struct Source<'a> {
    primitive: &'a Primitive,
    transform: Transform,
    base: u32,
    vertex_count: usize,
    vertex: Attributes<'a>,
    face: Attributes<'a>,
    points: bool,
}

impl Source<'_> {
    fn faces(&self) -> usize {
        if self.points {
            0
        } else {
            self.primitive.face_count()
        }
    }

    fn vertex_indices(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.vertex_count).map(|row| {
            if self.points {
                self.primitive.vertex_index(row)
            } else {
                row
            }
        })
    }

    fn check_transformed_positions(
        &self,
        mut double: bool,
        ctx: &ExportContext<'_>,
    ) -> Result<bool, ExportError> {
        if self.transform.matrix == Mat4::IDENTITY {
            return Ok(double);
        }
        for vertex in self.vertex_indices() {
            ctx.check_cancelled()?;
            let position = self
                .transform
                .point(self.primitive.positions.get_f64(vertex));
            if !position.into_iter().all(f64::is_finite) {
                return Err(invalid("PLY transformed position is non-finite"));
            }
            if !double
                && position
                    .into_iter()
                    .any(|value| f64::from(value as f32) != value)
            {
                double = true;
            }
        }
        Ok(double)
    }

    fn write_vertices(
        &self,
        rows: &mut Rows<'_>,
        layout: &Layout<'_>,
        double: bool,
        ctx: &ExportContext<'_>,
        progress: &mut EncodeProgress<'_, '_>,
    ) -> Result<(), ExportError> {
        let attributes = layout.bind(&self.vertex);
        for vertex in self.vertex_indices() {
            ctx.check_cancelled()?;
            let position = self
                .transform
                .point(self.primitive.positions.get_f64(vertex));
            for component in position {
                rows.scalar(if double {
                    Scalar::F64(component)
                } else {
                    Scalar::F32(component as f32)
                })?;
            }
            attributes.write_row(rows, vertex, &self.transform)?;
            progress.advance(1)?;
        }
        Ok(())
    }

    fn write_faces(
        &self,
        rows: &mut Rows<'_>,
        layout: &FaceLayout<'_>,
        ctx: &ExportContext<'_>,
        progress: &mut EncodeProgress<'_, '_>,
    ) -> Result<(), ExportError> {
        let attributes = layout.properties.bind(&self.face);
        if let Some(sizes) = self.primitive.polygon_face_sizes.as_deref() {
            let mut start = 0;
            for (face, &count) in sizes.iter().enumerate() {
                ctx.check_cancelled()?;
                self.write_face(rows, layout, &attributes, face, count, |corner| {
                    start + corner
                })?;
                start += count as usize;
                progress.advance(1)?;
            }
        } else {
            for face in 0..self.faces() {
                ctx.check_cancelled()?;
                let corners = self
                    .primitive
                    .triangle_corners(face)
                    .ok_or_else(|| invalid("invalid PLY triangle corners"))?;
                self.write_face(rows, layout, &attributes, face, 3, |corner| corners[corner])?;
                progress.advance(1)?;
            }
        }
        Ok(())
    }

    fn write_face(
        &self,
        rows: &mut Rows<'_>,
        layout: &FaceLayout<'_>,
        attributes: &BoundAttributes<'_>,
        face: usize,
        count: u32,
        corner_at: impl Fn(usize) -> usize,
    ) -> std::io::Result<()> {
        let corners = (0..count as usize).map(|offset| {
            let offset = if self.transform.reverse_winding && offset != 0 {
                count as usize - offset
            } else {
                offset
            };
            corner_at(offset)
        });
        rows.scalar(layout.index_count.scalar(count))?;
        for corner in corners.clone() {
            rows.scalar(Scalar::U32(
                self.base + self.primitive.vertex_index(corner) as u32,
            ))?;
        }
        if let (Some(count_type), Some(uv)) = (layout.uv_count, attributes.corner_uv) {
            rows.scalar(count_type.scalar(2 * count))?;
            for corner in corners {
                for component in uv[corner] {
                    rows.scalar(Scalar::F32(component))?;
                }
            }
        }
        attributes.write_row(rows, face, &self.transform)
    }
}

struct FaceLayout<'a> {
    properties: Layout<'a>,
    index_count: Unsigned,
    uv_count: Option<Unsigned>,
}

impl<'a> FaceLayout<'a> {
    fn new(
        geometry: &Geometry<'a>,
        vertex_normals: bool,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Self, ExportError> {
        let sources = geometry.sources.iter().filter(|source| source.faces() != 0);
        let max = geometry.max_face_corners;
        let uv_limit = max.checked_mul(2);
        let properties = Layout::new(
            Element::Face {
                vertex_normals,
                uv_fits: uv_limit.is_some(),
            },
            sources.map(|source| &source.face),
            ctx,
        )?;
        let uv_count = uv_limit
            .filter(|_| properties.has_corner_uv())
            .map(Unsigned::for_max);
        Ok(Self {
            properties,
            index_count: Unsigned::for_max(max),
            uv_count,
        })
    }

    fn declare(&self, writer: &mut dyn Write, count: usize) -> std::io::Result<()> {
        writeln!(writer, "element face {count}")?;
        writeln!(
            writer,
            "property list {} uint vertex_indices",
            self.index_count.name()
        )?;
        if let Some(count) = self.uv_count {
            writeln!(writer, "property list {} float texcoord", count.name())?;
        }
        self.properties.declare(writer)
    }
}

#[derive(Clone, Copy)]
struct Transform {
    matrix: Mat4,
    normal_transform: NormalTransform,
    reverse_winding: bool,
}

impl Transform {
    fn new(matrix: Mat4, space: SceneSpace) -> Result<Self, ExportError> {
        let normal_transform = matrix
            .normal_transform()
            .filter(|_| matrix.is_finite() && matrix.is_affine())
            .ok_or_else(|| invalid("PLY placement is not a finite affine transform"))?;
        Ok(Self {
            matrix,
            normal_transform,
            reverse_winding: reverse_winding_for_ccw_cross(space, normal_transform.is_reflected()),
        })
    }

    fn point(&self, value: [f64; 3]) -> [f64; 3] {
        if self.matrix == Mat4::IDENTITY {
            value
        } else {
            self.matrix.transform_point3_f64(value)
        }
    }

    fn normal(&self, value: [f32; 3]) -> [f32; 3] {
        if self.matrix.columns[..3] == Mat4::IDENTITY.columns[..3] || value == [0.0; 3] {
            return value;
        }
        self.normal_transform
            .transform(value.into())
            .map_or([0.0; 3], Vec3::to_array)
    }
}

fn invalid(message: &str) -> ExportError {
    ExportError::invalid_data(message)
}
