use baozi_core::{CancellationToken, Primitive, TopologyKind, Vec3};

use crate::meshlets::{MeshletConfig, build_meshlets};
use crate::{EvaluatedPrimitive, SceneEvaluator, check_cancelled, checkpoint};

use super::albedo::AlbedoTriangle;
use super::budget::{Admission, reserve};
use super::scene::{PrimitivePlacement, Recenter, SceneInput};
use super::topology::{assemble, geometric_normal};
use super::{CoverageReport, PreviewError, PreviewMode};

#[derive(Clone, Copy)]
pub(super) struct Vertex {
    pub(super) position: Vec3,
    pub(super) normal: Vec3,
}

#[derive(Clone, Copy)]
pub(super) struct Triangle {
    pub(super) indices: [usize; 3],
    pub(super) normal: Vec3,
    pub(super) color: [u8; 3],
}

#[derive(Default)]
pub(super) struct Geometry<'a> {
    pub(super) vertices: Vec<Vertex>,
    pub(super) triangles: Vec<Triangle>,
    pub(super) albedo: Option<Vec<AlbedoTriangle<'a>>>,
}

impl<'scene> Geometry<'scene> {
    pub(super) fn build(
        input: &SceneInput<'scene>,
        center: &Recenter,
        admission: &mut Admission,
        flip_winding: bool,
        mode: PreviewMode,
        evaluator: &SceneEvaluator,
        scratch: &mut EvaluatedPrimitive,
    ) -> Result<Self, PreviewError> {
        let mut geometry = Self::default();
        reserve(&mut geometry.vertices, admission.vertices)?;
        reserve(&mut geometry.triangles, admission.triangles)?;
        if mode == PreviewMode::Albedo {
            let albedo = geometry.albedo.insert(Vec::new());
            reserve(albedo, admission.triangles)?;
        }
        let coverage = &mut admission.coverage;
        let mut builder = Builder {
            input,
            center,
            evaluator,
            scratch,
            flip_winding,
            mode,
            next_color: 0,
        };
        input.visit_meshes(|source| {
            for placement in 0..source.placement_count() {
                checkpoint(input.cancellation, placement)?;
                let first_triangle = geometry.triangles.len();
                for primitive in source.primitives(placement) {
                    check_cancelled(input.cancellation)?;
                    builder.append(&mut geometry, &primitive, coverage)?;
                }
                if geometry.triangles.len() > first_triangle {
                    if source.is_unplaced() {
                        coverage.unplaced_meshes_rendered += 1;
                    } else {
                        coverage.rendered_instances += 1;
                    }
                }
            }
            Ok(())
        })?;
        coverage.rendered_triangles = geometry.triangles.len();
        Ok(geometry)
    }
}

struct Builder<'a, 'scene> {
    input: &'a SceneInput<'scene>,
    center: &'a Recenter,
    evaluator: &'a SceneEvaluator,
    scratch: &'a mut EvaluatedPrimitive,
    flip_winding: bool,
    mode: PreviewMode,
    next_color: usize,
}

impl<'scene> Builder<'_, 'scene> {
    fn append(
        &mut self,
        geometry: &mut Geometry<'scene>,
        placed: &PrimitivePlacement<'scene>,
        coverage: &mut CoverageReport,
    ) -> Result<(), PreviewError> {
        let primitive = placed.primitive;
        if primitive.topology == TopologyKind::Polygons
            || (matches!(
                primitive.topology,
                TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan
            ) && primitive.face_count() != 0)
        {
            self.surface(geometry, placed, coverage)?;
        }
        Ok(())
    }

    fn surface(
        &mut self,
        geometry: &mut Geometry<'scene>,
        placed: &PrimitivePlacement<'scene>,
        coverage: &mut CoverageReport,
    ) -> Result<(), PreviewError> {
        let vertex_start = geometry.vertices.len();
        let triangle_start = geometry.triangles.len();
        let cancellation = self.input.cancellation;
        for (index, point) in placed
            .positions(self.input, self.evaluator, self.scratch)?
            .enumerate()
        {
            checkpoint(cancellation, index)?;
            geometry.vertices.push(Vertex {
                position: self.center.position(point),
                normal: Vec3::ZERO,
            });
        }
        assemble(
            placed.primitive,
            vertex_start,
            geometry,
            coverage,
            self.flip_winding,
            |face| placed.is_face_reflected(self.scratch, face),
            self.input,
        )?;
        let triangles = &mut geometry.triangles[triangle_start..];
        if triangles.is_empty() {
            geometry.vertices.truncate(vertex_start);
            return Ok(());
        }
        let vertices = &mut geometry.vertices[vertex_start..];
        if self.mode != PreviewMode::Wireframe
            && let Some(normals) = placed.normals(self.input, self.scratch)?
        {
            for (index, (vertex, normal)) in vertices.iter_mut().zip(normals).enumerate() {
                checkpoint(cancellation, index)?;
                vertex.normal = Vec3::from_array(*normal).normalize_or_zero();
            }
        }
        if self.mode == PreviewMode::Meshlets {
            self.color_meshlets(vertices, triangles, vertex_start, cancellation)?;
        }
        Ok(())
    }

    fn color_meshlets(
        &mut self,
        vertices: &[Vertex],
        triangles: &mut [Triangle],
        base: usize,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), PreviewError> {
        if u32::try_from(vertices.len()).is_ok() {
            let mut positions = Vec::new();
            reserve(&mut positions, vertices.len())?;
            for (index, vertex) in vertices.iter().enumerate() {
                checkpoint(cancellation, index)?;
                positions.push(vertex.position.to_array());
            }
            let mut indices = Vec::new();
            reserve(&mut indices, triangles.len() * 3)?;
            for (index, triangle) in triangles.iter().enumerate() {
                checkpoint(cancellation, index)?;
                indices.extend(triangle.indices.map(|index| (index - base) as u32));
            }
            let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
            primitive.indices = Some(indices);
            check_cancelled(cancellation)?;
            let mesh = build_meshlets(&primitive, MeshletConfig::default());
            check_cancelled(cancellation)?;
            if let Ok(mesh) = mesh {
                let mut out = triangles.iter_mut();
                for meshlet in &mesh.meshlets {
                    check_cancelled(cancellation)?;
                    let color = self.next_color();
                    let vertex_offset = meshlet.vertex_offset as usize;
                    let start = meshlet.triangle_offset as usize;
                    let end = start + meshlet.triangle_count as usize;
                    for corners in &mesh.triangles[start..end] {
                        let local = corners.map(|corner| {
                            mesh.vertices[vertex_offset + usize::from(corner)] as usize
                        });
                        let normal = geometric_normal(local.map(|index| vertices[index].position))
                            .expect("the partition contains only admitted nondegenerate triangles");
                        *out.next().expect("a partition emits each triangle once") = Triangle {
                            indices: local.map(|index| index + base),
                            normal,
                            color,
                        };
                    }
                }
                return Ok(());
            }
        }
        let color = self.next_color();
        for (index, triangle) in triangles.iter_mut().enumerate() {
            checkpoint(cancellation, index)?;
            triangle.color = color;
        }
        Ok(())
    }

    fn next_color(&mut self) -> [u8; 3] {
        let hue = (0.07 + self.next_color as f64 * 0.618_033_988_749_895).fract();
        self.next_color += 1;
        let saturation = 0.57;
        let value = 0.96;
        [5.0, 3.0, 1.0].map(|offset| {
            let channel = (hue * 6.0 + offset) % 6.0;
            (255.0 * value * (1.0 - saturation * channel.min(4.0 - channel).clamp(0.0, 1.0)))
                .round() as u8
        })
    }
}
