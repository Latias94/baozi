use std::ops::Range;

use baozi_core::{CancellationToken, Primitive, TopologyKind, Vec3};

use crate::{EvalError, checkpoint};

use super::albedo::{AlbedoTriangle, PrimitiveAlbedo};
use super::geometry::{Geometry, Triangle, Vertex};
use super::scene::SceneInput;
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

pub(super) fn assemble<'scene>(
    primitive: &'scene Primitive,
    base: usize,
    geometry: &mut Geometry<'scene>,
    coverage: &mut CoverageReport,
    flip_scene_winding: bool,
    is_reflected: impl Fn(usize) -> bool,
    input: &SceneInput<'scene>,
) -> Result<(), PreviewError> {
    let cancellation = input.cancellation;
    let albedo = geometry
        .albedo
        .as_mut()
        .map(|output| (PrimitiveAlbedo::new(input, primitive), output));
    let mut faces = Faces {
        primitive,
        base,
        coverage,
        vertices: &geometry.vertices,
        triangles: &mut geometry.triangles,
        albedo,
    };
    if primitive.topology == TopologyKind::Polygons {
        visit_polygon_faces(primitive, cancellation, |face, corners| {
            let reflected = is_reflected(face);
            let added = match corners {
                Some(corners) => {
                    faces.polygon(face, corners, flip_scene_winding ^ reflected, cancellation)?
                }
                None => false,
            };
            faces.coverage.skipped_polygon_faces += usize::from(!added);
            faces.coverage.reflected_faces += usize::from(added && reflected);
            Ok(())
        })?;
    } else {
        for face in 0..primitive.face_count() {
            checkpoint(cancellation, face)?;
            let corners = primitive
                .triangle_corners(face)
                .ok_or(EvalError::InvalidData("invalid preview triangle"))?;
            let reflected = is_reflected(face);
            let added = faces.triangle(face, corners, flip_scene_winding ^ reflected)?;
            faces.coverage.reflected_faces += usize::from(added && reflected);
        }
    }
    Ok(())
}

struct Faces<'a, 'scene> {
    primitive: &'a Primitive,
    base: usize,
    vertices: &'a [Vertex],
    triangles: &'a mut Vec<Triangle>,
    coverage: &'a mut CoverageReport,
    albedo: Option<(PrimitiveAlbedo<'scene>, &'a mut Vec<AlbedoTriangle<'scene>>)>,
}

impl Faces<'_, '_> {
    fn triangle(
        &mut self,
        face_index: usize,
        mut corners: [usize; 3],
        reverse: bool,
    ) -> Result<bool, EvalError> {
        let mut indices = [0; 3];
        for (index, corner) in indices.iter_mut().zip(corners) {
            *index = self.base
                + self
                    .primitive
                    .try_vertex_index(corner)
                    .ok_or(EvalError::InvalidData(
                        "preview triangle references an unknown vertex",
                    ))?;
        }
        if reverse {
            indices.swap(1, 2);
            corners.swap(1, 2);
        }
        let points = indices.map(|index| self.vertices[index].position);
        let Some(normal) = geometric_normal(points) else {
            self.coverage.skipped_degenerate_triangles += 1;
            return Ok(false);
        };
        self.triangles.push(Triangle {
            indices,
            normal,
            color: [0; 3],
        });
        if let Some((source, output)) = &mut self.albedo {
            output.push(source.triangle(
                face_index,
                corners,
                indices.map(|index| index - self.base),
                self.coverage,
            ));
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
        for (index, corner) in corners.clone().enumerate() {
            checkpoint(cancellation, index)?;
            if self.primitive.try_vertex_index(corner).is_none() {
                return Ok(false);
            }
        }
        let point =
            |corner| self.vertices[self.base + self.primitive.vertex_index(corner)].position;
        if !convex_planar(
            corners.clone(),
            cancellation,
            |corners| geometric_normal(corners.map(point)),
            |plane, anchor, corner| {
                let offset = point(corner) - point(anchor);
                plane.dot(offset).abs() > 1e-5 * offset.length()
            },
        )? {
            return Ok(false);
        }
        let mut added = false;
        for corner in corners.start + 2..corners.end {
            checkpoint(cancellation, corner)?;
            added |= self.triangle(face_index, [corners.start, corner - 1, corner], reverse)?;
        }
        Ok(added)
    }
}

pub(super) fn convex_planar(
    corners: Range<usize>,
    cancellation: Option<&CancellationToken>,
    normal: impl Fn([usize; 3]) -> Option<Vec3>,
    off_plane: impl Fn(Vec3, usize, usize) -> bool,
) -> Result<bool, EvalError> {
    let anchor = corners.start;
    let mut plane = None;
    for corner in anchor + 2..corners.end {
        checkpoint(cancellation, corner)?;
        plane = normal([anchor, corner - 1, corner]);
        if plane.is_some() {
            break;
        }
    }
    let Some(plane) = plane else {
        // Let the fan count its zero-area triangles.
        return Ok(true);
    };
    for corner in corners.clone() {
        checkpoint(cancellation, corner)?;
        let previous = if corner == anchor {
            corners.end - 1
        } else {
            corner - 1
        };
        let next = if corner + 1 == corners.end {
            anchor
        } else {
            corner + 1
        };
        if off_plane(plane, anchor, corner)
            || normal([previous, corner, next]).is_some_and(|turn| plane.dot(turn) < 0.0)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn geometric_normal([a, b, c]: [Vec3; 3]) -> Option<Vec3> {
    let [a, b, c] = [a, b, c].map(|point| point.to_array().map(f64::from));
    let [u, v, w] = std::array::from_fn(|axis| b[axis] - a[axis]);
    let [x, y, z] = std::array::from_fn(|axis| c[axis] - a[axis]);
    let normal = [v * z - w * y, w * x - u * z, u * y - v * x];
    let length_squared: f64 = normal.into_iter().map(|value| value * value).sum();
    if length_squared == 0.0 {
        return None;
    }
    Some(Vec3::from_array(
        normal.map(|value| (value / length_squared.sqrt()) as f32),
    ))
}
