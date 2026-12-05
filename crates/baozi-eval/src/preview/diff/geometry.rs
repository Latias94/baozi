use std::{mem::size_of, ops::Range};

use baozi_core::{AttributeDomain, TopologyKind, Vec3};

use crate::deform::{PlacedPrimitive, deform_wide_positions};
use crate::preview::albedo::{AlbedoTriangle, attribute_index};
use crate::preview::scene::{PrimitivePlacement, SceneInput};
use crate::preview::topology::{convex_planar, visit_polygon_faces};
use crate::{EvalError, EvaluatedPrimitive, check_cancelled, checkpoint};

use super::admission::SceneAdmission;
use super::appearance::{Appearance, AppearanceSamples};
use super::space::{CanonicalSpace, dot, include};
use super::{ComparisonCaptureCoverage, VisualDiffMode};

pub(super) struct Triangle {
    pub(super) indices: [usize; 3],
    pub(super) normal: Vec3,
}

#[derive(Default)]
pub(super) struct Geometry<'a> {
    pub(super) vertices: Vec<[f64; 3]>,
    pub(super) triangles: Vec<Triangle>,
    pub(super) albedo: Vec<AlbedoTriangle<'a>>,
    pub(super) normals: Vec<[Vec3; 3]>,
    pub(super) coverage: ComparisonCaptureCoverage,
}

impl<'a> Geometry<'a> {
    pub(super) fn bytes(vertices: usize, triangles: usize, mode: VisualDiffMode) -> Option<usize> {
        let triangle_bytes = size_of::<Triangle>()
            + match mode {
                VisualDiffMode::Albedo => size_of::<AlbedoTriangle<'_>>(),
                VisualDiffMode::Normals => size_of::<[Vec3; 3]>(),
                VisualDiffMode::Clay => 0,
            };
        vertices
            .checked_mul(size_of::<[f64; 3]>())?
            .checked_add(triangles.checked_mul(triangle_bytes)?)
    }

    pub(super) fn build(
        input: &SceneInput<'a>,
        admission: &SceneAdmission,
        space: &CanonicalSpace,
        mode: VisualDiffMode,
    ) -> Result<Self, EvalError> {
        let mut geometry = Self::default();
        geometry.coverage.space = space.report;
        geometry
            .vertices
            .try_reserve_exact(admission.surface_vertices)?;
        geometry.triangles.try_reserve_exact(admission.triangles)?;
        match mode {
            VisualDiffMode::Albedo => geometry.albedo.try_reserve_exact(admission.triangles)?,
            VisualDiffMode::Normals => geometry.normals.try_reserve_exact(admission.triangles)?,
            VisualDiffMode::Clay => {}
        }
        let mut builder = Builder {
            input,
            space,
            mode,
            evaluated: EvaluatedPrimitive::default(),
            morphed_normals: Vec::new(),
            appearance: if mode == VisualDiffMode::Albedo {
                AppearanceSamples::new(input)?
            } else {
                AppearanceSamples::default()
            },
        };
        let [_, hidden] = input
            .visit_all_meshes(|source, visible| {
                for placement in 0..source.placement_count() {
                    check_cancelled(input.cancellation)?;
                    for primitive in source.primitives(placement) {
                        check_cancelled(input.cancellation)?;
                        builder.append(&mut geometry, &primitive, visible)?;
                    }
                }
                Ok(())
            })
            .map_err(super::preview_error)?;
        geometry.coverage.hidden_instances = hidden;
        geometry.coverage.rendered_triangles = geometry.triangles.len() as u64;
        Ok(geometry)
    }
}

pub(super) fn is_surface(topology: TopologyKind) -> bool {
    matches!(
        topology,
        TopologyKind::Triangles
            | TopologyKind::TriangleStrip
            | TopologyKind::TriangleFan
            | TopologyKind::Polygons
    )
}

struct Builder<'a, 'scene> {
    input: &'a SceneInput<'scene>,
    space: &'a CanonicalSpace,
    mode: VisualDiffMode,
    evaluated: EvaluatedPrimitive,
    morphed_normals: Vec<[f32; 3]>,
    appearance: AppearanceSamples,
}

impl<'scene> Builder<'_, 'scene> {
    fn append(
        &mut self,
        geometry: &mut Geometry<'scene>,
        placed: &PrimitivePlacement<'scene>,
        visible: bool,
    ) -> Result<(), EvalError> {
        let primitive = placed.primitive;
        let cancellation = self.input.cancellation;
        let sampled = placed.sampled_placement(self.input)?;
        if let Some((placement, morphs)) = &sampled {
            deform_wide_positions(primitive, placement, *morphs, &mut self.evaluated)?;
        }
        let has_candidates = visible
            && is_surface(primitive.topology)
            && crate::preview::budget::candidate_triangles(primitive, cancellation)
                .map_err(super::preview_error)?
                != 0;
        let base = geometry.vertices.len();
        for index in 0..primitive.positions.len() {
            checkpoint(cancellation, index)?;
            let world = if sampled.is_some() {
                self.evaluated.positions_f64()[index]
            } else {
                primitive.positions.get_f64(index)
            };
            let point = self.space.position(world)?;
            include(&mut geometry.coverage.full_bounds_m, point);
            if has_candidates {
                geometry.vertices.push(point);
            }
        }
        if !visible {
            return Ok(());
        }
        match primitive.topology {
            TopologyKind::Points => {
                geometry.coverage.skipped_point_primitives += 1;
                return Ok(());
            }
            TopologyKind::Lines | TopologyKind::LineStrip | TopologyKind::LineLoop => {
                geometry.coverage.skipped_line_primitives += 1;
                return Ok(());
            }
            _ => {}
        }
        let empty_polygon = primitive.topology == TopologyKind::Polygons
            && primitive.corner_count() == 0
            && primitive
                .polygon_face_sizes
                .as_ref()
                .is_some_and(Vec::is_empty);
        if empty_polygon || (primitive.topology != TopologyKind::Polygons && !has_candidates) {
            geometry.coverage.skipped_empty_surface_primitives += 1;
            return Ok(());
        }
        let mut normals = primitive
            .normals
            .as_ref()
            .filter(|_| self.mode == VisualDiffMode::Normals && has_candidates)
            .map(|attribute| (attribute.domain, attribute.values.as_slice()));
        if let Some((AttributeDomain::Vertex, values)) = normals
            && let Some((_, morphs)) = &sampled
        {
            morphs.copy_normals(values, primitive.positions.len(), &mut self.morphed_normals)?;
            normals = Some((AttributeDomain::Vertex, &self.morphed_normals));
        }
        let first_triangle = geometry.triangles.len();
        let mut faces = Faces {
            geometry,
            base,
            placed,
            space: self.space,
            evaluated: &self.evaluated,
            placement: sampled.as_ref().map(|(placement, _)| placement),
            mode: self.mode,
            normals,
            appearance: (self.mode == VisualDiffMode::Albedo && has_candidates)
                .then(|| self.appearance.sampler(self.input, primitive)),
        };
        if primitive.topology == TopologyKind::Polygons {
            visit_polygon_faces(primitive, cancellation, |face, corners| {
                let rendered = match corners {
                    Some(corners) => faces.polygon(face, corners, cancellation)?,
                    None => false,
                };
                faces.geometry.coverage.skipped_polygon_faces += u64::from(!rendered);
                Ok(())
            })
            .map_err(super::preview_error)?;
        } else {
            for face in 0..primitive.face_count() {
                checkpoint(cancellation, face)?;
                let corners = primitive
                    .triangle_corners(face)
                    .ok_or(EvalError::InvalidData("invalid comparison triangle"))?;
                let mut status = FaceStatus::default();
                faces.triangle(face, corners, &mut status)?;
                faces.record(face, status);
            }
        }
        if geometry.triangles.len() == first_triangle {
            geometry.vertices.truncate(base);
        }
        Ok(())
    }
}

struct Faces<'a, 'scene> {
    geometry: &'a mut Geometry<'scene>,
    base: usize,
    placed: &'a PrimitivePlacement<'scene>,
    space: &'a CanonicalSpace,
    evaluated: &'a EvaluatedPrimitive,
    placement: Option<&'a PlacedPrimitive<'scene>>,
    mode: VisualDiffMode,
    normals: Option<(AttributeDomain, &'a [[f32; 3]])>,
    appearance: Option<Appearance<'scene>>,
}

#[derive(Default)]
struct FaceStatus {
    rendered: bool,
    missing_texture: bool,
}

impl Faces<'_, '_> {
    fn polygon(
        &mut self,
        face: usize,
        corners: Range<usize>,
        cancellation: Option<&baozi_core::CancellationToken>,
    ) -> Result<bool, EvalError> {
        let primitive = self.placed.primitive;
        for (index, corner) in corners.clone().enumerate() {
            checkpoint(cancellation, index)?;
            if primitive.try_vertex_index(corner).is_none() {
                return Ok(false);
            }
        }
        let point = |corner| self.geometry.vertices[self.base + primitive.vertex_index(corner)];
        if !convex_planar(
            corners.clone(),
            cancellation,
            |corners| geometric_normal(corners.map(point)),
            |plane, anchor, corner| {
                let offset = subtract(point(corner), point(anchor));
                let scale = max_abs(offset);
                let offset = if scale != 0.0 {
                    offset.map(|value| value / scale)
                } else {
                    offset
                };
                dot(offset, plane.to_array()).abs()
                    > 1e-5 * offset[0].hypot(offset[1]).hypot(offset[2])
            },
        )? {
            return Ok(false);
        }
        let mut status = FaceStatus::default();
        for corner in corners.start + 2..corners.end {
            checkpoint(cancellation, corner)?;
            self.triangle(face, [corners.start, corner - 1, corner], &mut status)?;
        }
        let rendered = status.rendered;
        self.record(face, status);
        Ok(rendered)
    }

    fn triangle(
        &mut self,
        face: usize,
        mut corners: [usize; 3],
        status: &mut FaceStatus,
    ) -> Result<(), EvalError> {
        let primitive = self.placed.primitive;
        let reflected = self.placed.is_face_reflected(self.evaluated, face);
        if reflected ^ self.space.reverse_winding() {
            corners.swap(1, 2);
        }
        let mut vertices = [0; 3];
        for (vertex, corner) in vertices.iter_mut().zip(corners) {
            *vertex = primitive
                .try_vertex_index(corner)
                .ok_or(EvalError::InvalidData(
                    "comparison triangle references an unknown vertex",
                ))?;
        }
        let indices = vertices.map(|vertex| self.base + vertex);
        let points = indices.map(|index| self.geometry.vertices[index]);
        let Some(normal) = geometric_normal(points) else {
            self.geometry.coverage.skipped_degenerate_triangles += 1;
            return Ok(());
        };
        for point in points {
            include(&mut self.geometry.coverage.visible_bounds_m, point);
        }
        self.geometry.triangles.push(Triangle { indices, normal });
        if let Some(appearance) = &self.appearance {
            let (albedo, missing) = appearance.sampler.sample_triangle(face, corners, vertices);
            self.geometry.albedo.push(albedo);
            status.missing_texture |= missing;
        }
        if self.mode == VisualDiffMode::Normals {
            let mut directions = [normal; 3];
            if let Some((domain, values)) = self.normals {
                for (lane, direction) in directions.iter_mut().enumerate() {
                    let vertex = vertices[lane];
                    let index = attribute_index(domain, face, corners[lane], vertex).ok_or(
                        EvalError::InvalidData("unsupported comparison normal domain"),
                    )?;
                    let authored = *values
                        .get(index)
                        .ok_or(EvalError::InvalidData("invalid comparison normal stream"))?;
                    let world = if let Some(placement) = self.placement {
                        placement.normal_at(vertex, authored)?
                    } else {
                        if !authored.into_iter().all(f32::is_finite) {
                            return Err(EvalError::NonFinite("authored normal"));
                        }
                        authored
                    };
                    *direction = self.space.direction(world);
                }
            }
            self.geometry.normals.push(directions);
        }
        status.rendered = true;
        Ok(())
    }

    fn record(&mut self, face: usize, status: FaceStatus) {
        if !status.rendered {
            return;
        }
        let coverage = &mut self.geometry.coverage;
        coverage.rendered_faces += 1;
        coverage.reflected_faces += u64::from(self.placed.is_face_reflected(self.evaluated, face));
        if let Some(appearance) = &self.appearance {
            coverage.missing_material_faces += u64::from(appearance.missing_material);
            coverage.blend_faces += u64::from(appearance.blend);
            coverage.missing_texture_faces += u64::from(status.missing_texture);
            coverage.uncomparable_appearance_faces += u64::from(
                appearance.blend || appearance.missing_material || status.missing_texture,
            );
        }
    }
}

fn max_abs(point: [f64; 3]) -> f64 {
    point.into_iter().map(f64::abs).fold(0.0, f64::max)
}

fn subtract(left: [f64; 3], right: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| left[axis] - right[axis])
}

fn geometric_normal(points: [[f64; 3]; 3]) -> Option<Vec3> {
    let edges = |[a, b, c]: [[f64; 3]; 3]| [subtract(b, a), subtract(c, a)];
    let mut sides = edges(points);
    if !sides.into_iter().flatten().all(f64::is_finite) {
        sides = edges(points.map(|point| point.map(|v| v * 0.5)));
    }
    let [[abx, aby, abz], [acx, acy, acz]] = sides.map(|edge| {
        let scale = max_abs(edge);
        if scale > 0.0 {
            edge.map(|value| value / scale)
        } else {
            edge
        }
    });
    let normal = [
        aby * acz - abz * acy,
        abz * acx - abx * acz,
        abx * acy - aby * acx,
    ];
    let scale = max_abs(normal);
    (scale > 0.0).then(|| Vec3::from_array(normal.map(|v| (v / scale) as f32)).normalize_or_zero())
}
