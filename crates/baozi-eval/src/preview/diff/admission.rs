use std::mem::size_of;

use baozi_core::{AuthoredTransform, CancellationToken, Mat4, NodeId, Scene};

use crate::preview::PreviewLayout;
use crate::preview::budget::{Scratch, candidate_triangles};
use crate::preview::camera::Viewports;
use crate::preview::scene::SceneInput;
use crate::{EvalError, check_cancelled, checkpoint};

use super::appearance::AppearanceSamples;
use super::geometry::{Geometry, is_surface};
use super::{VisualDiffConfig, VisualDiffMode, preview_error};

const FRAME_BYTES_PER_PIXEL: usize = size_of::<[u8; 4]>() + size_of::<f32>() + size_of::<u8>();
const HEATMAP_BYTES_PER_PIXEL: usize = 3 * size_of::<[u8; 4]>();
const MEMORY_LIMIT: &str = "visual comparison memory_bytes";

pub(super) struct Layout {
    pub(super) viewports: Viewports,
    panel_pixels: usize,
    pixels: usize,
    largest_panel: usize,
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
        if config.heatmap && width.checked_mul(3).is_none() {
            return Err(EvalError::LimitExceeded("visual heatmap width"));
        }
        let pixels = (width as usize)
            .checked_mul(height as usize)
            .ok_or(EvalError::LimitExceeded(MEMORY_LIMIT))?;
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
            pixels,
            viewports,
        })
    }

    pub(super) fn admit_captures(&self, config: &VisualDiffConfig) -> Result<(), EvalError> {
        admit_memory(self.comparison_bytes(config.heatmap), config)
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
    work: Option<usize>,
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
        counts.work = counts.bytes(input, config.mode, &scratch);
        check_cancelled(input.cancellation)?;
        Ok(counts)
    }

    fn bytes(
        &self,
        input: &SceneInput<'_>,
        mode: VisualDiffMode,
        scratch: &Scratch,
    ) -> Option<usize> {
        let scene = input.scene;
        let mut bytes = Geometry::bytes(self.surface_vertices, self.triangles, mode)?
            .checked_add(scratch.evaluation_bytes()?)?
            .checked_add(pose_bytes(scene, input.cancellation)?)?;
        if mode == VisualDiffMode::Albedo {
            for (index, texture) in input.textures.images.values().enumerate() {
                checkpoint(input.cancellation, index).ok()?;
                bytes = bytes.checked_add(texture.rgba.capacity())?;
            }
            if input.pose.is_some() {
                bytes = bytes.checked_add(AppearanceSamples::bytes(scene)?)?;
            }
        }
        Some(bytes)
    }

    pub(super) fn admit_single(
        &self,
        layout: &Layout,
        config: &VisualDiffConfig,
    ) -> Result<(), EvalError> {
        admit_memory(
            self.work
                .and_then(|work| work.checked_add(layout.capture_bytes()?)),
            config,
        )
    }

    pub(super) fn admit_pair(
        &self,
        right: &Self,
        layout: &Layout,
        config: &VisualDiffConfig,
    ) -> Result<(), EvalError> {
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
        let total = self.work.and_then(|left| {
            left.checked_add(right.work?)?
                .checked_add(layout.comparison_bytes(config.heatmap)?)
        });
        admit_memory(total, config)
    }
}

fn pose_bytes(scene: &Scene, cancel: Option<&CancellationToken>) -> Option<usize> {
    let node_bytes = size_of::<AuthoredTransform>()
        + size_of::<Mat4>()
        + 2 * size_of::<bool>()
        + 2 * size_of::<(NodeId, Option<NodeId>)>();
    let mut bytes = scene.nodes.len().checked_mul(node_bytes)?;
    bytes = bytes.checked_add(
        scene
            .mesh_instances
            .len()
            .checked_mul(size_of::<Vec<f32>>())?,
    )?;
    bytes = bytes.checked_add(scene.skins.len().checked_mul(size_of::<Vec<Mat4>>())?)?;
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        checkpoint(cancel, index).ok()?;
        if let Some(mesh) = scene.mesh(instance.mesh) {
            bytes = bytes.checked_add(mesh.morph_targets.len().checked_mul(size_of::<f32>())?)?;
        }
    }
    for (index, skin) in scene.skins.iter().enumerate() {
        checkpoint(cancel, index).ok()?;
        bytes = bytes.checked_add(skin.joints.len().checked_mul(size_of::<Mat4>())?)?;
    }
    Some(bytes)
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

fn admit_memory(bytes: Option<usize>, config: &VisualDiffConfig) -> Result<(), EvalError> {
    if bytes.is_none_or(|bytes| bytes > config.budget.max_memory_bytes) {
        return Err(EvalError::LimitExceeded(MEMORY_LIMIT));
    }
    Ok(())
}
