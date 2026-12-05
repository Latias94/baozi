use std::ops::Range;

use baozi_core::{CancellationToken, Primitive, TopologyKind, Vec3};

use crate::audit::{ContactAnalysis, ContactTriangleRef};
use crate::{EvalError, EvaluatedPrimitive, checkpoint};

use super::albedo::PrimitiveAlbedo;
use super::contact::ContactPaint;
use super::geometry::{Geometry, Triangle};
use super::scene::PrimitivePlacement;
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
}

#[derive(Clone, Copy)]
pub(super) struct TriangleSource {
    pub(super) face: usize,
    pub(super) corners: [usize; 3],
    pub(super) vertices: [usize; 3],
    pub(super) points: [Vec3; 3],
    pub(super) normal: Vec3,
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
            let added = match corners {
                Some(corners) => {
                    faces.polygon(face, corners, flip_winding ^ reflected, cancellation)?
                }
                None => false,
            };
            faces.input.coverage.skipped_polygon_faces += usize::from(!added);
            faces.input.coverage.reflected_faces += usize::from(added && reflected);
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
            let added = faces.triangle(face, 0, corners, flip_winding ^ reflected)?;
            faces.input.coverage.reflected_faces += usize::from(added && reflected);
        }
    }
    Ok(())
}

struct Faces<'a, 'scene> {
    geometry: &'a mut Geometry<'scene>,
    input: FaceInput<'a, 'scene>,
}

impl Faces<'_, '_> {
    fn triangle(
        &mut self,
        face_index: usize,
        subtriangle: usize,
        mut corners: [usize; 3],
        reverse: bool,
    ) -> Result<bool, EvalError> {
        let contact = match self.input.appearance {
            FaceAppearance::Contact(analysis, body_index) => {
                let source = ContactTriangleRef::new(
                    body_index,
                    self.input.placed.index,
                    face_index,
                    subtriangle,
                );
                let Some(paint) = ContactPaint::admitted(analysis, source) else {
                    return Ok(false);
                };
                Some(paint)
            }
            _ => None,
        };
        let mut indices = [0; 3];
        for (index, corner) in indices.iter_mut().zip(corners) {
            let Some(vertex) = self.input.placed.primitive.try_vertex_index(corner) else {
                // An omitted body has no face attribution. Its valid faces are still visible.
                return if contact.is_some() {
                    Ok(false)
                } else {
                    Err(EvalError::InvalidData(
                        "preview triangle references an unknown vertex",
                    ))
                };
            };
            *index = self.input.base + vertex;
        }
        if reverse {
            indices.swap(1, 2);
            corners.swap(1, 2);
        }
        let points = indices.map(|index| self.geometry.vertices[index].position);
        let Some(normal) = geometric_normal(points) else {
            self.input.coverage.skipped_degenerate_triangles += 1;
            return Ok(false);
        };
        self.geometry.triangles.push(Triangle {
            indices,
            normal,
            color: [0; 3],
        });
        match &self.input.appearance {
            FaceAppearance::Plain => {}
            FaceAppearance::Albedo(source) => {
                self.geometry.albedo.as_mut().unwrap().push(source.triangle(
                    face_index,
                    corners,
                    indices.map(|index| index - self.input.base),
                    self.input.coverage,
                ));
            }
            FaceAppearance::Shaded(source, frames) => {
                let triangle = TriangleSource {
                    face: face_index,
                    corners,
                    vertices: indices.map(|index| index - self.input.base),
                    points,
                    normal,
                };
                self.geometry.shaded.as_mut().unwrap().push(source.triangle(
                    triangle,
                    frames,
                    self.input.coverage,
                )?);
            }
            FaceAppearance::Contact(..) => {
                self.geometry
                    .contact
                    .as_mut()
                    .unwrap()
                    .push(contact.expect("contact face was admitted"));
            }
        }
        Ok(true)
    }

    fn polygon(
        &mut self,
        face_index: usize,
        corners: Range<usize>,
        reverse: bool,
        cancellation: Option<&CancellationToken>,
    ) -> Result<bool, EvalError> {
        let primitive = self.input.placed.primitive;
        let mut scale = self.input.polygon_scale;
        for (index, corner) in corners.clone().enumerate() {
            checkpoint(cancellation, index)?;
            let Some(vertex) = primitive.try_vertex_index(corner) else {
                return Ok(false);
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
            return Ok(false);
        }
        let mut added = false;
        let first_triangle = corners.start + 2;
        for corner in first_triangle..corners.end {
            checkpoint(cancellation, corner)?;
            added |= self.triangle(
                face_index,
                corner - first_triangle,
                [corners.start, corner - 1, corner],
                reverse,
            )?;
        }
        Ok(added)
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
