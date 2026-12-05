use std::mem::size_of;

use baozi_core::{AuthoredTransform, CancellationToken, Mat4, NodeId, Scene};

use crate::preview::PreviewLayout;
use crate::preview::budget::{Scratch, candidate_triangles};
use crate::preview::camera::Viewports;
use crate::preview::scene::SceneInput;
use crate::{EvalError, WidePose, check_cancelled, checkpoint};

use super::appearance::AppearanceSamples;
use super::geometry::{Geometry, is_surface};
use super::{VisualDiffConfig, VisualDiffMode, preview_error};

const FRAME_BYTES_PER_PIXEL: usize = size_of::<[u8; 4]>() + size_of::<f32>() + size_of::<u8>();
const HEATMAP_BYTES_PER_PIXEL: usize = 3 * size_of::<[u8; 4]>();
const MEMORY_LIMIT: EvalError = EvalError::LimitExceeded("visual comparison memory_bytes");

pub(super) struct Layout {
    pub(super) viewports: Viewports,
    panel_pixels: usize,
    pixels: usize,
    largest_panel: usize,
    widest_panel: usize,
}

impl Layout {
    pub(super) fn new(config: &VisualDiffConfig) -> Result<Self, EvalError> {
        let (width, height) = (config.width, config.height);
        let min = if config.layout == PreviewLayout::Quad {
            2
        } else {
            1
        };
        if width < min || height < min {
            return Err(EvalError::InvalidData(
                "visual comparison dimensions are too small for the layout",
            ));
        }
        if width > config.budget.max_width || height > config.budget.max_height {
            return Err(EvalError::LimitExceeded("visual comparison dimensions"));
        }
        if config.heatmap
            && width
                .checked_mul(3)
                .is_none_or(|width| width > config.budget.max_width)
        {
            return Err(EvalError::LimitExceeded("visual heatmap width"));
        }
        let pixels = (width as usize)
            .checked_mul(height as usize)
            .ok_or(MEMORY_LIMIT)?;
        let viewports = Viewports::new(width as usize, height as usize, config.layout);
        let panels = || {
            viewports
                .panels
                .iter()
                .flatten()
                .map(|(_, rect)| rect.width * rect.height)
        };
        Ok(Self {
            panel_pixels: panels().sum(),
            largest_panel: panels().max().unwrap_or(0),
            widest_panel: viewports
                .panels
                .iter()
                .flatten()
                .map(|(_, rect)| rect.width)
                .max()
                .unwrap_or(0),
            pixels,
            viewports,
        })
    }

    pub(super) fn admit_captures(&self, config: &VisualDiffConfig) -> Result<(), EvalError> {
        remaining_memory(self.comparison_bytes(config.heatmap), config).map(|_| ())
    }

    fn comparison_bytes(&self, heatmap: bool) -> Option<usize> {
        let images = if heatmap {
            self.pixels.checked_mul(HEATMAP_BYTES_PER_PIXEL)?
        } else {
            0
        };
        self.panel_pixels
            .checked_mul(2 * FRAME_BYTES_PER_PIXEL)?
            .checked_add(self.largest_panel.checked_mul(
                super::metrics::SCRATCH_BYTES_PER_PIXEL.max(super::raster::SCRATCH_BYTES_PER_PIXEL),
            )?)?
            .checked_add(
                self.widest_panel
                    .checked_mul(super::metrics::PATCH_BYTES_PER_COLUMN)?,
            )?
            .checked_add(images)
    }

    fn capture_bytes(&self) -> Option<usize> {
        self.panel_pixels
            .checked_mul(FRAME_BYTES_PER_PIXEL)?
            .checked_add(
                self.largest_panel
                    .checked_mul(super::raster::SCRATCH_BYTES_PER_PIXEL)?,
            )
    }
}

#[derive(Default)]
pub(super) struct SceneAdmission {
    placements: usize,
    vertices: usize,
    pub(super) surface_vertices: usize,
    pub(super) triangles: usize,
    work: usize,
}

impl SceneAdmission {
    pub(super) fn scan(
        input: &SceneInput<'_>,
        config: &VisualDiffConfig,
    ) -> Result<Self, EvalError> {
        let mut counts = Self::default();
        let mut scratch = Scratch::default();
        let normals = config.mode == VisualDiffMode::Normals;
        input
            .visit_all_meshes(|source, visible| {
                let count = source.placement_count();
                if count == 0 {
                    return Ok(());
                }
                counts.placements = add(
                    counts.placements,
                    1,
                    count,
                    config.budget.max_instances,
                    "visual comparison instances",
                )?;
                for (index, primitive) in source.mesh.primitives.iter().enumerate() {
                    checkpoint(input.cancellation, index)?;
                    let vertices = primitive.positions.len();
                    counts.vertices = add(
                        counts.vertices,
                        vertices,
                        count,
                        config.budget.max_vertices,
                        "visual comparison vertices",
                    )?;
                    if !source.is_unplaced() {
                        scratch.account_evaluation(primitive, visible && normals);
                    }
                    if visible && is_surface(primitive.topology) {
                        let triangles = candidate_triangles(primitive, input.cancellation)?;
                        counts.triangles = add(
                            counts.triangles,
                            triangles,
                            count,
                            config.budget.max_triangles,
                            "visual comparison triangles",
                        )?;
                        if triangles != 0 {
                            counts.surface_vertices = add(
                                counts.surface_vertices,
                                vertices,
                                count,
                                config.budget.max_vertices,
                                "visual comparison surface vertices",
                            )?;
                        }
                    }
                }
                Ok(())
            })
            .map_err(preview_error)?;
        counts.work = counts.bytes(input, config.mode, &scratch)?;
        check_cancelled(input.cancellation)?;
        Ok(counts)
    }

    fn bytes(
        &self,
        input: &SceneInput<'_>,
        mode: VisualDiffMode,
        scratch: &Scratch,
    ) -> Result<usize, EvalError> {
        let scene = input.scene;
        let pose = pose_bytes(scene, input.cancellation)?;
        let mut bytes = Geometry::bytes(self.surface_vertices, self.triangles, mode)
            .and_then(|geometry| geometry.checked_add(scratch.evaluation_bytes()?))
            .and_then(|work| work.checked_add(pose))
            .ok_or(MEMORY_LIMIT)?;
        if mode == VisualDiffMode::Albedo {
            for (index, texture) in input.textures.images.values().enumerate() {
                checkpoint(input.cancellation, index)?;
                bytes = bytes
                    .checked_add(texture.rgba.capacity())
                    .ok_or(MEMORY_LIMIT)?;
            }
            if input.pose.and_then(|pose| pose.clip_sample()).is_some() {
                bytes = AppearanceSamples::bytes(scene)
                    .and_then(|appearance| bytes.checked_add(appearance))
                    .ok_or(MEMORY_LIMIT)?;
            }
        }
        Ok(bytes)
    }

    pub(super) fn admit_single(
        &self,
        layout: &Layout,
        config: &VisualDiffConfig,
    ) -> Result<(), EvalError> {
        remaining_memory(
            layout
                .capture_bytes()
                .and_then(|bytes| bytes.checked_add(self.work)),
            config,
        )
        .map(|_| ())
    }

    pub(super) fn admit_pair(
        &self,
        right: &Self,
        layout: &Layout,
        config: &VisualDiffConfig,
    ) -> Result<usize, EvalError> {
        let budget = config.budget;
        add(
            self.placements,
            right.placements,
            1,
            budget.max_instances,
            "visual comparison instances",
        )?;
        add(
            self.vertices,
            right.vertices,
            1,
            budget.max_vertices,
            "visual comparison vertices",
        )?;
        add(
            self.triangles,
            right.triangles,
            1,
            budget.max_triangles,
            "visual comparison triangles",
        )?;
        let total = self
            .work
            .checked_add(right.work)
            .and_then(|work| work.checked_add(layout.comparison_bytes(config.heatmap)?));
        remaining_memory(total, config)
    }
}

pub(super) fn preflight(
    scenes: [&Scene; 2],
    config: &VisualDiffConfig,
    cancel: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    check_cancelled(cancel)?;
    let mut remaining = remaining_memory(
        Layout::new(config)?.comparison_bytes(config.heatmap),
        config,
    )?;
    for scene in scenes {
        remaining = remaining
            .checked_sub(pose_bytes(scene, cancel)?)
            .ok_or(MEMORY_LIMIT)?;
    }
    check_cancelled(cancel)
}

fn pose_bytes(scene: &Scene, cancel: Option<&CancellationToken>) -> Result<usize, EvalError> {
    let node_bytes = size_of::<AuthoredTransform>()
        + size_of::<Mat4>()
        + 2 * size_of::<bool>()
        + 2 * size_of::<(NodeId, Option<NodeId>)>();
    #[cfg(feature = "vrm")]
    let node_bytes = node_bytes
        + if scene.vrm.as_ref().is_some_and(|vrm| {
            vrm.node_constraints.iter().any(|binding| {
                matches!(
                    binding.constraint.kind,
                    baozi_core::vrm::VrmConstraintKind::Aim(_)
                )
            })
        }) {
            size_of::<Mat4>()
        } else {
            0
        };
    let mut bytes = [
        (scene.nodes.len(), node_bytes),
        (scene.mesh_instances.len(), size_of::<Vec<f32>>()),
        (scene.skins.len(), size_of::<Vec<Mat4>>()),
    ]
    .into_iter()
    .try_fold(0_usize, |bytes, (count, size)| {
        bytes.checked_add(count.checked_mul(size)?)
    })
    .ok_or(MEMORY_LIMIT)?;
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        checkpoint(cancel, index)?;
        if let Some(mesh) = scene.mesh(instance.mesh) {
            bytes = mesh
                .morph_targets
                .len()
                .checked_mul(size_of::<f32>())
                .and_then(|weights| bytes.checked_add(weights))
                .ok_or(MEMORY_LIMIT)?;
        }
    }
    for (index, skin) in scene.skins.iter().enumerate() {
        checkpoint(cancel, index)?;
        bytes = skin
            .joints
            .len()
            .checked_mul(size_of::<Mat4>())
            .and_then(|palette| bytes.checked_add(palette))
            .ok_or(MEMORY_LIMIT)?;
    }
    if !scene.mesh_instances.is_empty() {
        bytes = bytes
            .checked_add(WidePose::bytes(scene, cancel)?)
            .ok_or(MEMORY_LIMIT)?;
    }
    check_cancelled(cancel)?;
    Ok(bytes)
}

fn add(
    previous: usize,
    rows: usize,
    count: usize,
    limit: usize,
    label: &'static str,
) -> Result<usize, EvalError> {
    rows.checked_mul(count)
        .and_then(|added| previous.checked_add(added))
        .filter(|&amount| amount <= limit)
        .ok_or(EvalError::LimitExceeded(label))
}

fn remaining_memory(bytes: Option<usize>, config: &VisualDiffConfig) -> Result<usize, EvalError> {
    bytes
        .and_then(|bytes| config.budget.max_memory_bytes.checked_sub(bytes))
        .ok_or(MEMORY_LIMIT)
}
