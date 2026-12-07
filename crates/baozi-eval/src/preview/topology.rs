use std::ops::Range;

use baozi_core::{CancellationToken, Primitive, TopologyKind, Vec3};

use crate::audit::{ContactAnalysis, ContactTriangleRef};
use crate::{EvalError, EvaluatedPrimitive, checkpoint};

use super::albedo::PrimitiveAlbedo;
use super::clip::{Barycentric, ClipPlane};
use super::contact::ContactPaint;
use super::geometry::{Geometry, Triangle, Vertex};
use super::scene::{PrimitivePlacement, Recenter};
use super::shaded::{CornerAttributes, PrimitiveShaded};
use super::{CoverageReport, PreviewError};

pub(super) fn visit_polygon_faces(
    primitive: &Primitive,
    cancellation: Option<&CancellationToken>,
    mut visit: impl FnMut(usize, Option<Range<usize>>) -> Result<(), PreviewError>,
) -> Result<(), PreviewError> {
    let Some(sizes) = &primitive.polygon_face_sizes else {
        return visit(0, None);
    };
    let limit = primitive.corner_count();
    let mut start = 0_usize;
    for (face, &size) in sizes.iter().enumerate() {
        checkpoint(cancellation, face)?;
        let end = start.saturating_add(size as usize);
        visit(face, (size >= 3 && end <= limit).then_some(start..end))?;
        start = end;
    }
    if start < limit {
        visit(sizes.len(), None)?;
    }
    Ok(())
}

pub(super) enum FaceAppearance<'a, 'scene> {
    Plain,
    Albedo(&'a PrimitiveAlbedo<'scene>),
    Shaded(&'a PrimitiveShaded<'scene>, CornerAttributes<'a>),
    Contact(&'a ContactAnalysis, usize),
}

pub(super) struct FaceInput<'a, 'scene> {
    pub(super) placed: &'a PrimitivePlacement<'scene>,
    pub(super) base: usize,
    pub(super) evaluated: &'a EvaluatedPrimitive,
    pub(super) coverage: &'a mut CoverageReport,
    pub(super) flip_winding: bool,
    pub(super) appearance: FaceAppearance<'a, 'scene>,
    pub(super) polygon_scale: Option<f64>,
    pub(super) cancellation: Option<&'a CancellationToken>,
    pub(super) section: Option<Section<'a>>,
    pub(super) ghost: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Section<'a> {
    pub(super) plane: ClipPlane,
    pub(super) center: &'a Recenter,
    pub(super) normals: Option<&'a [[f32; 3]]>,
}

impl Section<'_> {
    // A plane clips a triangle to at most a quad, emitted as two independent triangles.
    pub(super) const MAX_TRIANGLES_PER_CANDIDATE: usize = 2;
}

#[derive(Clone, Copy)]
pub(super) struct TriangleSource {
    pub(super) face: usize,
    pub(super) corners: [usize; 3],
    pub(super) vertices: [usize; 3],
    pub(super) points: TrianglePoints,
    pub(super) normal: Vec3,
}

#[derive(Clone, Copy)]
pub(super) enum TrianglePoints {
    Recentered([Vec3; 3]),
    World([[f64; 3]; 3]),
}

impl TrianglePoints {
    pub(super) fn edges(self) -> [[f64; 3]; 2] {
        match self {
            Self::Recentered([a, b, c]) => {
                [b - a, c - a].map(|edge| edge.to_array().map(f64::from))
            }
            Self::World([a, b, c]) => {
                let mut edges = [b, c].map(|point| std::array::from_fn(|i| point[i] - a[i]));
                if !edges.into_iter().flatten().all(f64::is_finite) {
                    edges =
                        [b, c].map(|point| std::array::from_fn(|i| point[i] * 0.5 - a[i] * 0.5));
                }
                // Tangent orientation depends on the ratio of edge lengths.
                let scale = edges
                    .into_iter()
                    .flatten()
                    .map(f64::abs)
                    .fold(0.0, f64::max);
                edges.map(|edge| edge.map(|value| value / scale))
            }
        }
    }
}

pub(super) fn assemble<'scene>(
    geometry: &mut Geometry<'scene>,
    input: FaceInput<'_, 'scene>,
) -> Result<(), PreviewError> {
    let FaceInput {
        cancellation,
        placed,
        evaluated,
        flip_winding,
        ..
    } = input;
    let primitive = placed.primitive;
    let mut faces = Faces { geometry, input };
    if primitive.topology == TopologyKind::Polygons {
        visit_polygon_faces(primitive, cancellation, |face, corners| {
            let reflected = placed.is_face_reflected(evaluated, face);
            let submission = match corners {
                Some(corners) => {
                    faces.polygon(face, corners, flip_winding ^ reflected, cancellation)?
                }
                None => Submission::Skipped,
            };
            faces.input.coverage.skipped_polygon_faces +=
                usize::from(submission == Submission::Skipped);
            faces.input.coverage.reflected_faces +=
                usize::from(submission == Submission::Drawn && reflected);
            Ok(())
        })?;
    } else {
        for face in 0..primitive.face_count() {
            checkpoint(cancellation, face)?;
            let Some(corners) = primitive.triangle_corners(face) else {
                if matches!(faces.input.appearance, FaceAppearance::Contact(..)) {
                    continue;
                }
                return Err(EvalError::InvalidData("invalid preview triangle").into());
            };
            let reflected = placed.is_face_reflected(evaluated, face);
            let submission = faces.triangle(face, 0, corners, flip_winding ^ reflected)?;
            faces.input.coverage.reflected_faces +=
                usize::from(submission == Submission::Drawn && reflected);
        }
    }
    Ok(())
}

struct Faces<'a, 'scene> {
    geometry: &'a mut Geometry<'scene>,
    input: FaceInput<'a, 'scene>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Submission {
    Skipped,
    Clipped,
    Drawn,
}

impl Faces<'_, '_> {
    fn triangle(
        &mut self,
        face_index: usize,
        subtriangle: usize,
        mut corners: [usize; 3],
        reverse: bool,
    ) -> Result<Submission, EvalError> {
        let contact = match self.input.appearance {
            FaceAppearance::Contact(analysis, body_index) => {
                let source = ContactTriangleRef::new(
                    body_index,
                    self.input.placed.index,
                    face_index,
                    subtriangle,
                );
                let Some(paint) = ContactPaint::admitted(analysis, source) else {
                    return Ok(Submission::Skipped);
                };
                Some(paint)
            }
            _ => None,
        };
        let mut vertices = [0; 3];
        for (index, corner) in vertices.iter_mut().zip(corners) {
            let Some(vertex) = self.input.placed.primitive.try_vertex_index(corner) else {
                // An omitted body has no face attribution. Its valid faces are still visible.
                return if contact.is_some() {
                    Ok(Submission::Skipped)
                } else {
                    Err(EvalError::InvalidData(
                        "preview triangle references an unknown vertex",
                    ))
                };
            };
            *index = vertex;
        }
        if reverse {
            vertices.swap(1, 2);
            corners.swap(1, 2);
        }
        if let Some(section) = self.input.section {
            return self.clipped(face_index, corners, vertices, contact, section);
        }
        let indices = vertices.map(|vertex| self.input.base + vertex);
        let points = indices.map(|index| self.geometry.vertices[index].position);
        let Some(normal) = geometric_normal(points) else {
            self.input.coverage.skipped_degenerate_triangles += 1;
            return Ok(Submission::Skipped);
        };
        self.push(
            TriangleSource {
                face: face_index,
                corners,
                vertices,
                points: TrianglePoints::Recentered(points),
                normal,
            },
            indices,
            contact,
            None,
        )?;
        Ok(Submission::Drawn)
    }

    fn clipped(
        &mut self,
        face: usize,
        corners: [usize; 3],
        vertices: [usize; 3],
        contact: Option<ContactPaint>,
        section: Section<'_>,
    ) -> Result<Submission, EvalError> {
        let world = vertices.map(|index| self.input.placed.position(self.input.evaluated, index));
        let Some(normal) = geometric_normal_f64(world) else {
            self.input.coverage.skipped_degenerate_triangles += 1;
            return Ok(Submission::Skipped);
        };
        let mut clipped = section.plane.triangles(world).peekable();
        if clipped.peek().is_none() {
            return Ok(Submission::Clipped);
        }
        let normals = section.normals.map_or([normal; 3], |normals| {
            vertices.map(|index| {
                let vertex_normal = Vec3::from_array(normals[index]).normalize_or_zero();
                if vertex_normal.dot(normal) > 0.0 {
                    vertex_normal
                } else {
                    normal
                }
            })
        });
        // Normal-map derivatives use the original triangle in world coordinates.
        let source = TriangleSource {
            face,
            corners,
            vertices,
            points: TrianglePoints::World(world),
            normal,
        };
        let mut submission = Submission::Clipped;
        for triangle in clipped {
            let points = triangle.map(|corner| section.center.position(corner.point));
            if geometric_normal(points).is_none() {
                self.input.coverage.skipped_degenerate_triangles += 1;
                continue;
            }
            let weights = Barycentric::new(triangle);
            let start = self.geometry.vertices.len();
            for (position, normal) in points.into_iter().zip(weights.directions(normals)) {
                self.geometry.vertices.push(Vertex { position, normal });
            }
            self.push(
                source,
                [start, start + 1, start + 2],
                contact,
                Some(weights),
            )?;
            submission = Submission::Drawn;
        }
        Ok(submission)
    }

    fn push(
        &mut self,
        source: TriangleSource,
        indices: [usize; 3],
        contact: Option<ContactPaint>,
        weights: Option<Barycentric>,
    ) -> Result<(), EvalError> {
        self.geometry.triangles.push(Triangle {
            indices,
            normal: source.normal,
            color: [0; 3],
            ghost: self.input.ghost,
        });
        match &self.input.appearance {
            FaceAppearance::Plain => {}
            FaceAppearance::Albedo(albedo) => {
                let mut triangle = albedo.triangle(
                    source.face,
                    source.corners,
                    source.vertices,
                    self.input.coverage,
                );
                if let Some(weights) = weights {
                    triangle.clip(weights);
                }
                self.geometry.albedo.as_mut().unwrap().push(triangle);
            }
            FaceAppearance::Shaded(shaded, frames) => {
                let mut triangle = shaded.triangle(source, frames, self.input.coverage)?;
                if let Some(weights) = weights {
                    triangle.clip(weights);
                }
                self.geometry.shaded.as_mut().unwrap().push(triangle);
            }
            FaceAppearance::Contact(..) => {
                self.geometry
                    .contact
                    .as_mut()
                    .unwrap()
                    .push(contact.expect("contact face was admitted"));
            }
        }
        Ok(())
    }

    fn polygon(
        &mut self,
        face_index: usize,
        corners: Range<usize>,
        reverse: bool,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Submission, EvalError> {
        let primitive = self.input.placed.primitive;
        let mut scale = self.input.polygon_scale;
        for (index, corner) in corners.clone().enumerate() {
            checkpoint(cancellation, index)?;
            let Some(vertex) = primitive.try_vertex_index(corner) else {
                return Ok(Submission::Skipped);
            };
            if scale.is_some_and(|units| {
                !self
                    .input
                    .placed
                    .position(self.input.evaluated, vertex)
                    .into_iter()
                    .all(|value| (value * units).is_finite())
            }) {
                // Keep the polygon visible when contact cannot express it in meters.
                scale = Some(1.0);
            }
        }
        let point = |corner| {
            let vertex = primitive.vertex_index(corner);
            if let Some(units) = scale {
                self.input
                    .placed
                    .position(self.input.evaluated, vertex)
                    .map(|value| value * units)
            } else {
                self.geometry.vertices[self.input.base + vertex]
                    .position
                    .to_array()
                    .map(f64::from)
            }
        };
        if !convex_planar(corners.clone(), cancellation, point)? {
            return Ok(Submission::Skipped);
        }
        let mut submission = Submission::Skipped;
        let first_triangle = corners.start + 2;
        for corner in first_triangle..corners.end {
            checkpoint(cancellation, corner)?;
            submission = submission.max(self.triangle(
                face_index,
                corner - first_triangle,
                [corners.start, corner - 1, corner],
                reverse,
            )?);
        }
        Ok(submission)
    }
}

pub(crate) fn convex_planar(
    corners: Range<usize>,
    cancellation: Option<&CancellationToken>,
    point: impl Fn(usize) -> [f64; 3],
) -> Result<bool, EvalError> {
    let anchor = corners.start;
    let origin = point(anchor);
    let mut plane = None;
    for corner in anchor + 2..corners.end {
        checkpoint(cancellation, corner)?;
        plane = geometric_normal_f64([origin, point(corner - 1), point(corner)]);
        if plane.is_some() {
            break;
        }
    }
    let Some(plane) = plane else {
        // Let the fan count its zero-area triangles.
        return Ok(true);
    };
    let plane = plane.to_array().map(f64::from);
    let mut first = None;
    let mut previous = None;
    let mut turning = 0.0;
    let turn = |incoming, outgoing| {
        let sine = dot(cross(incoming, outgoing), plane);
        let cosine = dot(incoming, outgoing);
        (sine >= 0.0 && (sine != 0.0 || cosine >= 0.0)).then(|| sine.atan2(cosine))
    };
    for corner in corners.clone() {
        checkpoint(cancellation, corner)?;
        let next = if corner + 1 == corners.end {
            anchor
        } else {
            corner + 1
        };
        let here = point(corner);
        if edge_direction(origin, here).is_some_and(|offset| dot(plane, offset).abs() > 1e-5) {
            return Ok(false);
        }
        let Some(edge) = edge_direction(here, point(next)) else {
            continue;
        };
        if let Some(incoming) = previous {
            let Some(angle) = turn(incoming, edge) else {
                return Ok(false);
            };
            turning += angle;
        }
        first.get_or_insert(edge);
        previous = Some(edge);
    }
    // A convex loop turns once. Self-intersecting stars can turn consistently several times.
    let closing = previous
        .zip(first)
        .and_then(|(last, first)| turn(last, first));
    Ok(closing.is_some_and(|angle| (turning + angle - std::f64::consts::TAU).abs() < 1e-3))
}

pub(super) fn geometric_normal([a, b, c]: [Vec3; 3]) -> Option<Vec3> {
    geometric_normal_f64([a, b, c].map(|point| point.to_array().map(f64::from)))
}

pub(super) fn geometric_normal_f64([a, b, c]: [[f64; 3]; 3]) -> Option<Vec3> {
    let normal = normalize(cross(edge_direction(a, b)?, edge_direction(a, c)?))?;
    Some(Vec3::from_array(normal.map(|value| value as f32)))
}

fn edge_direction(start: [f64; 3], end: [f64; 3]) -> Option<[f64; 3]> {
    let mut edge = std::array::from_fn(|axis| end[axis] - start[axis]);
    if !edge.into_iter().all(f64::is_finite) {
        edge = std::array::from_fn(|axis| end[axis] * 0.5 - start[axis] * 0.5);
    }
    normalize(edge)
}

fn normalize(vector: [f64; 3]) -> Option<[f64; 3]> {
    let scale = vector.into_iter().map(f64::abs).fold(0.0, f64::max);
    if scale == 0.0 {
        return None;
    }
    let scaled = vector.map(|value| value / scale);
    let length = dot(scaled, scaled).sqrt();
    Some(scaled.map(|value| value / length))
}

fn cross([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

fn dot([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> f64 {
    a * x + b * y + c * z
}
