use baozi_core::{CancellationToken, Primitive, TopologyKind, Vec3};

use crate::meshlets::{MeshletConfig, build_meshlets};
use crate::{EvaluatedPrimitive, SceneEvaluator, WidePose, check_cancelled, checkpoint};

use super::albedo::{AlbedoTriangle, PrimitiveAlbedo};
use super::budget::{Admission, reserve};
use super::clip::ClipPlane;
use super::contact::{ContactPaint, ContactPaints, PlacementContact};
use super::part_id::PartIds;
use super::scene::{PrimitivePlacement, Recenter, SceneInput};
use super::section::Sections;
use super::shaded::{FrameScratch, MaterialSamples, PrimitiveShaded, ShadedTriangle};
use super::topology::{FaceAppearance, FaceInput, Section, assemble, geometric_normal};
use super::{CoverageReport, PreviewError, PreviewMode, ShadingStyle};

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
    pub(super) ghost: bool,
}

#[derive(Default)]
pub(super) struct Geometry<'a> {
    pub(super) vertices: Vec<Vertex>,
    pub(super) triangles: Vec<Triangle>,
    pub(super) albedo: Option<Vec<AlbedoTriangle<'a>>>,
    pub(super) shaded: Option<Vec<ShadedTriangle<'a>>>,
    pub(super) contact: Option<Vec<ContactPaint>>,
    pub(super) ghost_alpha: Option<f32>,
    pub(super) caps: Option<Sections>,
}

pub(super) struct BuildInput<'a, 'scene> {
    pub(super) scene: &'a SceneInput<'scene>,
    pub(super) center: &'a Recenter,
    pub(super) flip_winding: bool,
    pub(super) mode: PreviewMode,
    pub(super) shading_style: ShadingStyle,
    pub(super) wide: Option<&'a WidePose<'scene>>,
    pub(super) contact: Option<&'a ContactPaints<'a>>,
    pub(super) parts: Option<&'a PartIds<'scene>>,
    pub(super) evaluator: &'a SceneEvaluator,
    pub(super) clip_plane: Option<ClipPlane>,
    pub(super) ghost_alpha: Option<f32>,
}

impl<'scene> Geometry<'scene> {
    pub(super) fn build(
        input: BuildInput<'_, 'scene>,
        admission: &mut Admission,
        scratch: &mut EvaluatedPrimitive,
    ) -> Result<Self, PreviewError> {
        let mut geometry = Self {
            ghost_alpha: input.ghost_alpha,
            caps: input
                .clip_plane
                .filter(|plane| plane.has_caps())
                .map(|plane| {
                    Sections::new(
                        plane,
                        admission.section_triangles,
                        admission.section_placements,
                    )
                })
                .transpose()?,
            ..Self::default()
        };
        reserve(&mut geometry.vertices, admission.vertices)?;
        reserve(&mut geometry.triangles, admission.triangles)?;
        match input.mode {
            PreviewMode::Albedo => {
                reserve(geometry.albedo.insert(Vec::new()), admission.triangles)?
            }
            PreviewMode::Shaded => {
                reserve(geometry.shaded.insert(Vec::new()), admission.triangles)?
            }
            PreviewMode::Contact => {
                reserve(geometry.contact.insert(Vec::new()), admission.triangles)?
            }
            _ => {}
        }
        let coverage = &mut admission.coverage;
        let scene = input.scene;
        let mut builder = Builder {
            input,
            scratch,
            frames: FrameScratch::default(),
            material_samples: std::mem::take(&mut admission.material_samples),
            next_color: 0,
        };
        let mut occurrence = 0;
        scene.visit_meshes(|source| {
            let contacts = builder.input.contact;
            let link_paint = if let Some(contacts) = contacts {
                contacts.link_paint(scene, source.placements)?
            } else {
                None
            };
            let weights =
                if builder.input.mode == PreviewMode::Shaded && source.placement_count() != 0 {
                    source.morph_weights(scene)?
                } else {
                    &[]
                };
            for placement in 0..source.placement_count() {
                checkpoint(scene.cancellation, placement)?;
                let first_triangle = geometry.triangles.len();
                let style = PlacementStyle {
                    occurrence,
                    ghost: geometry.ghost_alpha.is_some() && !admission.focus[occurrence],
                    contact: contacts.map(|contacts| {
                        contacts.placement(source.placements, placement, link_paint)
                    }),
                };
                for primitive in source.primitives(placement) {
                    check_cancelled(scene.cancellation)?;
                    builder.append(&mut geometry, &primitive, weights, coverage, style)?;
                }
                if let Some(caps) = &mut geometry.caps {
                    let color = builder.input.parts.map(|parts| parts.color(occurrence));
                    caps.finish_mesh(color, style.ghost, scene.cancellation)?;
                }
                occurrence += 1;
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
        if let Some(caps) = &mut geometry.caps {
            caps.finish();
        }
        coverage.rendered_triangles = geometry.triangles.len();
        Ok(geometry)
    }

    pub(super) fn fallback_tangent_triangles(
        &self,
        cancellation: Option<&CancellationToken>,
    ) -> Result<usize, PreviewError> {
        let mut count = 0;
        if let Some(triangles) = &self.shaded {
            for (index, triangle) in triangles.iter().enumerate() {
                checkpoint(cancellation, index)?;
                count += usize::from(triangle.used_tangent_fallback());
            }
        }
        Ok(count)
    }
}

struct Builder<'a, 'scene> {
    input: BuildInput<'a, 'scene>,
    scratch: &'a mut EvaluatedPrimitive,
    frames: FrameScratch,
    material_samples: MaterialSamples,
    next_color: usize,
}

#[derive(Clone, Copy)]
struct PlacementStyle<'a> {
    occurrence: usize,
    ghost: bool,
    contact: Option<PlacementContact<'a>>,
}

impl<'scene> Builder<'_, 'scene> {
    fn append(
        &mut self,
        geometry: &mut Geometry<'scene>,
        placed: &PrimitivePlacement<'scene>,
        weights: &[f32],
        coverage: &mut CoverageReport,
        style: PlacementStyle<'_>,
    ) -> Result<(), PreviewError> {
        let primitive = placed.primitive;
        if primitive.topology == TopologyKind::Polygons
            || (matches!(
                primitive.topology,
                TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan
            ) && primitive.face_count() != 0)
        {
            self.surface(geometry, placed, weights, coverage, style)?;
        }
        Ok(())
    }

    fn surface(
        &mut self,
        geometry: &mut Geometry<'scene>,
        placed: &PrimitivePlacement<'scene>,
        weights: &[f32],
        coverage: &mut CoverageReport,
        style: PlacementStyle<'_>,
    ) -> Result<(), PreviewError> {
        let vertex_start = geometry.vertices.len();
        let triangle_start = geometry.triangles.len();
        let input = self.input.scene;
        let cancellation = input.cancellation;
        let sample_normals = self.input.mode.samples_vertex_normals();
        let section = if let Some(plane) = self.input.clip_plane {
            let wide = self.input.wide.expect("section clipping uses a wide pose");
            placed.evaluate_section(wide, sample_normals, self.scratch)?;
            Some(Section {
                plane,
                center: self.input.center,
                normals: if sample_normals {
                    placed.section_normals(self.scratch)
                } else {
                    None
                },
            })
        } else {
            for (index, point) in placed
                .positions(input, self.input.evaluator, self.input.wide, self.scratch)?
                .enumerate()
            {
                checkpoint(cancellation, index)?;
                geometry.vertices.push(Vertex {
                    position: self.input.center.position(point),
                    normal: Vec3::ZERO,
                });
            }
            None
        };
        let albedo;
        let shaded;
        let sampled;
        let appearance = match self.input.mode {
            PreviewMode::Albedo => {
                albedo = PrimitiveAlbedo::new(input, placed.primitive);
                FaceAppearance::Albedo(&albedo)
            }
            PreviewMode::Shaded => {
                let sample = self.material_samples.get(placed.primitive.material);
                shaded =
                    PrimitiveShaded::new(input, placed.primitive, sample, self.input.shading_style);
                let streams = shaded.frame_streams(placed.primitive);
                let active = streams.active_morphs(placed.primitive, weights, cancellation)?;
                sampled = if streams.has_attributes() {
                    placed.sampled_placement_with_wide_worlds(input, self.input.wide)?
                } else {
                    None
                };
                let frames = self.frames.attributes(
                    streams,
                    sampled
                        .as_ref()
                        .map(|(placement, morphs)| (placement, *morphs)),
                    active,
                )?;
                FaceAppearance::Shaded(&shaded, frames)
            }
            PreviewMode::Contact => FaceAppearance::Contact(
                style
                    .contact
                    .expect("contact placement has contact evidence"),
            ),
            _ => FaceAppearance::Plain,
        };
        let polygon_scale = match self.input.mode {
            PreviewMode::Shaded => Some(1.0),
            PreviewMode::Contact => Some(input.scene.space.unit_scale_to_meters.unwrap_or(1.0)),
            _ if section.is_some() => Some(1.0),
            _ => None,
        };
        assemble(
            geometry,
            FaceInput {
                placed,
                base: vertex_start,
                coverage,
                flip_winding: self.input.flip_winding,
                evaluated: self.scratch,
                appearance,
                polygon_scale,
                cancellation,
                section,
                ghost: style.ghost,
            },
        )?;
        let triangles = &mut geometry.triangles[triangle_start..];
        if triangles.is_empty() {
            geometry.vertices.truncate(vertex_start);
            return Ok(());
        }
        let vertices = &mut geometry.vertices[vertex_start..];
        if self.input.clip_plane.is_none()
            && sample_normals
            && let Some(normals) = placed.normals(input, self.input.wide, self.scratch)?
        {
            for (index, (vertex, normal)) in vertices.iter_mut().zip(normals).enumerate() {
                checkpoint(cancellation, index)?;
                vertex.normal = Vec3::from_array(*normal).normalize_or_zero();
            }
        }
        if self.input.mode == PreviewMode::Meshlets {
            self.color_meshlets(vertices, triangles, vertex_start, cancellation)?;
        }
        if let Some(parts) = self.input.parts {
            let color = parts.color(style.occurrence);
            for (index, triangle) in triangles.iter_mut().enumerate() {
                checkpoint(cancellation, index)?;
                triangle.color = color;
            }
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
                        let triangle = out.next().expect("a partition emits each triangle once");
                        triangle.indices = local.map(|index| index + base);
                        triangle.normal = normal;
                        triangle.color = color;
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
