use std::mem::size_of;

use baozi_core::{AttributeDomain, CancellationToken, Primitive, TopologyKind};

use crate::deform::{ABSOLUTE_MORPH_ROW_BYTES, Morphs};
use crate::occurrence::LabelBudget;
use crate::{EvalError, WidePose, check_cancelled, checkpoint};

use super::albedo::AlbedoTriangle;
use super::camera::{Projected, Viewports};
use super::contact::ContactPaint;
use super::geometry::{Triangle, Vertex};
use super::inspection::Inspection;
use super::part_id::PartIds;
use super::raster::Transparency;
use super::scene::SceneInput;
use super::section::Sections;
use super::shaded::{self, FrameMorphs, MaterialSamples, PrimitiveShaded, ShadedTriangle};
use super::ssao;
use super::topology::{Section, visit_polygon_faces};
use super::{CoverageReport, PreviewConfig, PreviewError, PreviewLayout, PreviewMode};

const BYTES_PER_PIXEL: usize = size_of::<[u8; 4]>() + size_of::<f32>();

pub(super) fn image_pixels(config: &PreviewConfig) -> Result<usize, PreviewError> {
    let min = if let PreviewLayout::Single(view) = config.layout {
        view.validate()?;
        1
    } else {
        2
    };
    if config.width < min || config.height < min {
        return Err(PreviewError::InvalidConfig(format!(
            "width and height must each be at least {min} for this layout"
        )));
    }
    let budget = &config.budget;
    within(
        "width",
        Some(config.width as usize),
        budget.max_width as usize,
    )?;
    within(
        "height",
        Some(config.height as usize),
        budget.max_height as usize,
    )?;
    let bytes = within(
        "memory_bytes",
        (config.width as usize)
            .checked_mul(config.height as usize)
            .and_then(|pixels| pixels.checked_mul(BYTES_PER_PIXEL)),
        budget.max_memory_bytes,
    )?;
    Ok(bytes / BYTES_PER_PIXEL)
}

pub(super) fn reserve<T>(buffer: &mut Vec<T>, count: usize) -> Result<(), PreviewError> {
    buffer.try_reserve_exact(count).map_err(EvalError::from)?;
    Ok(())
}

#[derive(Default)]
pub(super) struct Admission {
    pub(super) vertices: usize,
    pub(super) triangles: usize,
    pub(super) translucent: usize,
    pub(super) memory_bytes: usize,
    pub(super) coverage: CoverageReport,
    pub(super) material_samples: MaterialSamples,
    pub(super) part_labels: LabelBudget,
    pub(super) focus: Vec<bool>,
    pub(super) section_triangles: usize,
    pub(super) section_placements: usize,
}

impl Admission {
    pub(super) fn scan(
        input: &SceneInput<'_>,
        config: &PreviewConfig,
        pixels: usize,
        inspection: &Inspection<'_>,
    ) -> Result<Self, PreviewError> {
        let budget = config.budget;
        let max_instances = if config.mode == PreviewMode::PartId {
            budget.max_instances.min(PartIds::MAX_COLORS)
        } else {
            budget.max_instances
        };
        let focus = inspection.resolve_focus(input, max_instances, budget.max_memory_bytes)?;
        let ghost_alpha = inspection.ghost_alpha(config.mode);
        let clipping = inspection.clip_plane.is_some();
        let caps = inspection
            .clip_plane
            .is_some_and(super::clip::ClipPlane::has_caps);
        let mut admission = Self {
            coverage: CoverageReport {
                is_empty_scene: true,
                total_pixel_count: pixels,
                ..CoverageReport::default()
            },
            focus,
            ..Self::default()
        };
        let wide = inspection.uses_wide_pose(config)
            || input.pose.is_some_and(|pose| pose.has_joint_motion());
        let wide_bytes = if wide {
            match WidePose::bytes(input.scene, input.cancellation) {
                Ok(bytes) => within("memory_bytes", Some(bytes), budget.max_memory_bytes)?,
                Err(EvalError::LimitExceeded(_)) => {
                    return Err(PreviewError::BudgetExceeded {
                        resource: "memory_bytes",
                        requested: usize::MAX,
                        limit: budget.max_memory_bytes,
                    });
                }
                Err(error) => return Err(error.into()),
            }
        } else {
            0
        };
        let shaded = config.mode == PreviewMode::Shaded;
        if shaded {
            admission.material_samples = MaterialSamples::new(input, budget.max_memory_bytes)?;
        }
        let (mut placements, mut input_vertices) = (0, 0);
        let mut scratch = Scratch::default();
        let [visible, hidden] = input.visit_meshes(|source| {
            let count = source.placement_count();
            if count == 0 {
                return Ok(());
            }
            let weights = if wide {
                source.morph_weights(input)?
            } else {
                &[]
            };
            let first_placement = placements;
            placements = add("instances", placements, count, 1, max_instances)?;
            let mut ghost_count = 0;
            if ghost_alpha.is_some() {
                for (index, &focused) in admission.focus[first_placement..placements]
                    .iter()
                    .enumerate()
                {
                    checkpoint(input.cancellation, index)?;
                    ghost_count += usize::from(!focused);
                }
            }
            if config.mode == PreviewMode::PartId {
                admission
                    .part_labels
                    .add(input.scene, source.placements, input.cancellation)
                    .map_err(|error| match error {
                        EvalError::LimitExceeded(_) => PreviewError::BudgetExceeded {
                            resource: "memory_bytes",
                            requested: usize::MAX,
                            limit: budget.max_memory_bytes,
                        },
                        error => error.into(),
                    })?;
                within(
                    "memory_bytes",
                    PartIds::bytes(admission.part_labels),
                    budget.max_memory_bytes,
                )?;
            }
            admission.coverage.is_empty_scene &= source.mesh.primitives.is_empty();
            for (index, primitive) in source.mesh.primitives.iter().enumerate() {
                checkpoint(input.cancellation, index)?;
                let vertices = primitive.positions.len();
                let candidates = candidate_triangles(primitive, input.cancellation)?;
                if caps {
                    admission.section_triangles = add(
                        "triangles",
                        admission.section_triangles,
                        count,
                        candidates,
                        budget.max_triangles,
                    )?;
                    admission.section_placements = placements;
                }
                let surface = candidates != 0 || primitive.topology == TopologyKind::Polygons;
                let triangles = if clipping {
                    within(
                        "triangles",
                        candidates.checked_mul(Section::MAX_TRIANGLES_PER_CANDIDATE),
                        budget.max_triangles,
                    )?
                } else {
                    candidates
                };
                // Section clipping emits three independent vertices for each output triangle.
                let output_vertices = if clipping {
                    within("vertices", triangles.checked_mul(3), budget.max_vertices)?
                } else {
                    vertices
                };
                input_vertices = add(
                    "vertices",
                    input_vertices,
                    count,
                    vertices,
                    budget.max_vertices,
                )?;
                admission.triangles = add(
                    "triangles",
                    admission.triangles,
                    count,
                    triangles,
                    budget.max_triangles,
                )?;
                if surface {
                    admission.vertices = add(
                        "vertices",
                        admission.vertices,
                        count,
                        output_vertices,
                        budget.max_vertices,
                    )?;
                }
                let mut frames = FrameMorphs::default();
                if !source.is_unplaced() {
                    if wide {
                        scratch.wide = scratch.wide.max(vertices);
                        scratch.account_winding(primitive, 2);
                        if surface && config.mode.samples_vertex_normals() {
                            frames = scratch.account_vertex_frames(primitive);
                        }
                    } else {
                        scratch.account_evaluation(
                            primitive,
                            triangles != 0 && config.mode.samples_vertex_normals(),
                        );
                    }
                }
                let sample = admission.material_samples.get(primitive.material);
                if !weights.is_empty() && !primitive.morph_deltas.is_empty() {
                    let active = if shaded && surface {
                        let material =
                            PrimitiveShaded::new(input, primitive, sample, config.shading_style);
                        material.frame_streams(primitive).active_morphs(
                            primitive,
                            weights,
                            input.cancellation,
                        )?
                    } else {
                        frames
                    };
                    if Morphs::new(
                        primitive,
                        &source.mesh.morph_targets,
                        weights,
                        input.cancellation,
                    )?
                    .has_absolute_targets(|delta| {
                        delta.positions.is_some()
                            || (active.normals && delta.normals.is_some())
                            || (active.tangents && delta.tangents.is_some())
                    })? {
                        scratch.morph_blends = scratch.morph_blends.max(vertices);
                    }
                    scratch.account_frames(vertices, &active);
                }
                let material_translucent = shaded
                    && surface
                    && primitive
                        .material
                        .and_then(|id| input.scene.material(id))
                        .is_some_and(|material| shaded::is_translucent(material, sample));
                let focused_translucent = if material_translucent {
                    count - ghost_count
                } else {
                    0
                };
                let translucent = focused_translucent
                    + if ghost_alpha.is_some_and(|alpha| alpha > 0.0) {
                        ghost_count
                    } else {
                        0
                    };
                if translucent != 0 {
                    admission.translucent = add(
                        "triangles",
                        admission.translucent,
                        translucent,
                        triangles,
                        budget.max_triangles,
                    )?;
                }
                if config.mode == PreviewMode::Meshlets && triangles != 0 {
                    scratch.meshlets = scratch
                        .meshlets
                        .max(meshlet_bytes(output_vertices, triangles));
                }
                within(
                    "memory_bytes",
                    working_bytes(
                        input.scene,
                        pixels,
                        &admission,
                        &scratch,
                        config,
                        wide_bytes,
                    ),
                    budget.max_memory_bytes,
                )?;
                count_unrendered(primitive, count, &mut admission.coverage)?;
            }
            Ok(())
        })?;
        admission.memory_bytes = within(
            "memory_bytes",
            working_bytes(
                input.scene,
                pixels,
                &admission,
                &scratch,
                config,
                wide_bytes,
            ),
            budget.max_memory_bytes,
        )?;
        check_cancelled(input.cancellation)?;
        admission.coverage.visible_mesh_instances = visible;
        admission.coverage.hidden_instances = hidden;
        Ok(admission)
    }
}

pub(super) fn candidate_triangles(
    primitive: &Primitive,
    cancellation: Option<&CancellationToken>,
) -> Result<usize, PreviewError> {
    use baozi_core::TopologyKind::{Polygons, TriangleFan, TriangleStrip, Triangles};
    match primitive.topology {
        Triangles | TriangleStrip | TriangleFan => Ok(primitive.face_count()),
        Polygons => {
            let mut triangles = 0;
            visit_polygon_faces(primitive, cancellation, |_, corners| {
                triangles += corners.map_or(0, |range| range.len() - 2);
                Ok(())
            })?;
            Ok(triangles)
        }
        _ => Ok(0),
    }
}

fn count_unrendered(
    primitive: &Primitive,
    placements: usize,
    coverage: &mut CoverageReport,
) -> Result<(), EvalError> {
    let (primitives, elements) = match primitive.topology {
        TopologyKind::Points => (
            &mut coverage.unrendered_point_primitives,
            &mut coverage.unrendered_points,
        ),
        TopologyKind::Lines | TopologyKind::LineLoop | TopologyKind::LineStrip => (
            &mut coverage.unrendered_line_primitives,
            &mut coverage.unrendered_line_segments,
        ),
        _ => return Ok(()),
    };
    *primitives = primitives
        .checked_add(placements)
        .ok_or(EvalError::LimitExceeded("unrendered preview element count"))?;
    *elements = primitive
        .face_count()
        .checked_mul(placements)
        .and_then(|count| elements.checked_add(count))
        .ok_or(EvalError::LimitExceeded("unrendered preview element count"))?;
    Ok(())
}

#[derive(Default)]
pub(super) struct Scratch {
    wide: usize,
    narrow: usize,
    normals: usize,
    tangents: usize,
    skin_vertices: usize,
    skin_faces: usize,
    morph_blends: usize,
    meshlets: usize,
}

impl Scratch {
    pub(super) fn account_evaluation(&mut self, primitive: &Primitive, sample_normals: bool) {
        let vertices = primitive.positions.len();
        self.wide = self.wide.max(vertices);
        if primitive.positions.as_f32().is_some() {
            self.narrow = self.narrow.max(vertices);
        }
        if sample_normals {
            self.account_vertex_frames(primitive);
        }
        self.account_winding(primitive, 1);
        if !primitive.morph_deltas.is_empty() {
            self.morph_blends = self.morph_blends.max(vertices);
        }
    }

    fn account_winding(&mut self, primitive: &Primitive, growth: usize) {
        if primitive
            .influences
            .as_ref()
            .is_some_and(|rows| !rows.weights.is_empty())
        {
            self.skin_vertices = self
                .skin_vertices
                .max(primitive.positions.len().saturating_mul(growth));
            self.skin_faces = self
                .skin_faces
                .max(primitive.face_count().saturating_mul(growth));
        }
    }

    fn account_vertex_frames(&mut self, primitive: &Primitive) -> FrameMorphs {
        let vertices = primitive.positions.len();
        let normals = primitive.normals.as_ref().is_some_and(|normals| {
            normals.domain == AttributeDomain::Vertex && normals.values.len() == vertices
        });
        let frames = FrameMorphs {
            normals,
            tangents: normals && primitive.tangents.is_some(),
        };
        self.account_frames(vertices, &frames);
        frames
    }

    fn account_frames(&mut self, vertices: usize, active: &FrameMorphs) {
        if active.normals {
            self.normals = self.normals.max(vertices);
        }
        if active.tangents {
            self.tangents = self.tangents.max(vertices);
        }
    }

    pub(super) fn evaluation_bytes(&self) -> Option<usize> {
        // Allow a replacement buffer to coexist with the previous one during growth.
        let streams = [
            (self.wide, 2 * size_of::<[f64; 3]>()),
            (self.narrow, 2 * size_of::<[f32; 3]>()),
            (self.normals, 2 * size_of::<[f32; 3]>()),
            (self.tangents, 2 * size_of::<[f32; 4]>()),
            (self.skin_vertices, size_of::<Option<bool>>()),
            (self.skin_faces, size_of::<bool>()),
            (self.morph_blends, ABSOLUTE_MORPH_ROW_BYTES),
            (self.meshlets, 1),
        ];
        streams
            .into_iter()
            .try_fold(0_usize, |total, (count, row)| {
                total.checked_add(count.checked_mul(row)?)
            })
    }
}

fn working_bytes(
    scene: &baozi_core::Scene,
    pixels: usize,
    admission: &Admission,
    scratch: &Scratch,
    config: &PreviewConfig,
    wide_bytes: usize,
) -> Option<usize> {
    let visibility_bytes = crate::occurrence::visibility_cache_bytes(scene)?;
    let material_bytes = admission.material_samples.bytes()?;
    let evaluation = scratch.evaluation_bytes()?.checked_add(material_bytes)?;
    let scan_bytes = visibility_bytes
        .checked_add(material_bytes)?
        .checked_add(admission.focus.len())?;
    let views = Viewports::new(config.width as usize, config.height as usize, config.layout);
    let unlit_bytes = usize::from(ssao::needs_unlit_mask(config, &views)) * size_of::<bool>();
    let raster = pixels
        .checked_mul(BYTES_PER_PIXEL + unlit_bytes)?
        .checked_add(admission.vertices.checked_mul(size_of::<Projected>())?)?
        .checked_add(Transparency::bytes(pixels, admission.translucent)?)?
        .checked_add(super::overlay::panel_label_bytes(config.layout))?;
    let panel_scratch =
        ssao::working_bytes(config, &views)?.max(super::overlay::working_bytes(config));
    let part_table = if config.mode == PreviewMode::PartId {
        let selection = if config.show_overlay {
            super::part_id::LEGEND_SELECTION_BYTES
        } else {
            0
        };
        PartIds::bytes(admission.part_labels)?.checked_add(selection)?
    } else {
        0
    };
    let triangle_bytes = size_of::<Triangle>()
        + match config.mode {
            PreviewMode::Albedo => size_of::<AlbedoTriangle<'_>>(),
            PreviewMode::Shaded => size_of::<ShadedTriangle<'_>>(),
            PreviewMode::Contact => size_of::<ContactPaint>(),
            _ => 0,
        };
    // Output geometry coexists with evaluation scratch, then with the frame and projection stream.
    let render_bytes = admission
        .vertices
        .checked_mul(size_of::<Vertex>())?
        .checked_add(admission.triangles.checked_mul(triangle_bytes)?)?
        .checked_add(
            evaluation
                .checked_add(wide_bytes)?
                .max(raster.checked_add(panel_scratch)?),
        )?
        .checked_add(part_table)?
        .checked_add(admission.focus.len())?
        .checked_add(if admission.section_triangles == 0 {
            0
        } else {
            admission
                .section_triangles
                .checked_mul(Sections::BYTES_PER_TRIANGLE)?
                .checked_add(
                    admission
                        .section_placements
                        .min(admission.section_triangles)
                        .checked_mul(Sections::BYTES_PER_MESH)?,
                )?
                .checked_add(pixels.checked_mul(size_of::<bool>())?)?
        })?;
    Some(render_bytes.max(scan_bytes))
}

fn meshlet_bytes(vertices: usize, triangles: usize) -> usize {
    // Bound a single meshlet build, including its temporary triangle primitive, face
    // adjacency, hash table, growing output streams, and per-cluster clipping planes.
    vertices
        .saturating_mul(96)
        .saturating_add(triangles.saturating_mul(336))
        .saturating_add(triangles.min(124).saturating_mul(128))
}

fn add(
    resource: &'static str,
    total: usize,
    count: usize,
    rows: usize,
    limit: usize,
) -> Result<usize, PreviewError> {
    within(
        resource,
        count
            .checked_mul(rows)
            .and_then(|amount| total.checked_add(amount)),
        limit,
    )
}

pub(super) fn within(
    resource: &'static str,
    requested: Option<usize>,
    limit: usize,
) -> Result<usize, PreviewError> {
    if let Some(amount) = requested.filter(|&amount| amount <= limit) {
        Ok(amount)
    } else {
        Err(PreviewError::BudgetExceeded {
            resource,
            requested: requested.unwrap_or(usize::MAX),
            limit,
        })
    }
}
