use std::collections::HashSet;

use baozi_core::{ImageData, Scene};

use crate::{ImportError, ImportErrorKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportLimits {
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_files: usize,
    pub max_vertices: usize,
    pub max_indices: usize,
    pub max_meshes: usize,
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_image_bytes: u64,
    pub max_diagnostics: usize,
}

impl Default for ImportLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: 512 * 1024 * 1024,
            max_total_bytes: 1024 * 1024 * 1024,
            max_files: 4096,
            max_vertices: 16_000_000,
            max_indices: 48_000_000,
            max_meshes: 65_536,
            max_nodes: 65_536,
            max_depth: 256,
            max_image_bytes: 512 * 1024 * 1024,
            max_diagnostics: 1024,
        }
    }
}

impl ImportLimits {
    /// Checks a format's declared count before allocating or decoding its payload.
    pub fn check_count(
        resource: &'static str,
        actual: usize,
        maximum: usize,
    ) -> Result<(), ImportError> {
        check_limit(resource, actual as u64, maximum as u64)
    }

    pub fn check_image_bytes(&self, bytes: u64) -> Result<(), ImportError> {
        check_limit("image bytes", bytes, self.max_image_bytes)
    }

    /// Validates arena structure and applies the import limits to an assembled scene.
    pub fn validate_scene(&self, scene: &Scene) -> Result<(), ImportError> {
        self.check_scene(scene)?;
        scene.validate()?;
        self.check_depth(scene)
    }

    fn check_scene(&self, scene: &Scene) -> Result<(), ImportError> {
        Self::check_count("nodes", scene.nodes.len(), self.max_nodes)?;
        Self::check_count("meshes", scene.meshes.len(), self.max_meshes)?;
        let mut vertices = 0usize;
        let mut indices = 0usize;
        for p in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            vertices = vertices.saturating_add(p.positions.len());
            indices = indices.saturating_add(p.indices.as_ref().map_or(0, Vec::len));
        }
        Self::check_count("vertices", vertices, self.max_vertices)?;
        Self::check_count("indices", indices, self.max_indices)?;
        let mut identities = HashSet::new();
        let mut total = 0u64;
        for image in &scene.images {
            let (ImageData::Encoded { bytes, .. } | ImageData::Pixels { bytes, .. }) = &image.data
            else {
                continue;
            };
            let identity = (bytes.as_ptr() as usize, bytes.len());
            if identities.contains(&identity) {
                continue;
            }
            total = total
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| ImportError::invalid_data("image byte count overflow"))?;
            self.check_image_bytes(total)?;
            identities
                .try_reserve(1)
                .map_err(|_| ImportErrorKind::Allocation {
                    resource: "image byte identities",
                    additional: 1,
                })?;
            identities.insert(identity);
        }
        Ok(())
    }

    /// Walks a structurally valid scene's hierarchy.
    fn check_depth(&self, scene: &Scene) -> Result<(), ImportError> {
        let mut pending: Vec<_> = scene.roots.iter().map(|&id| (id, 1usize)).collect();
        while let Some((id, depth)) = pending.pop() {
            Self::check_count("node depth", depth, self.max_depth)?;
            pending.extend(
                scene[id]
                    .children
                    .iter()
                    .map(|&id| (id, depth.saturating_add(1))),
            );
        }
        Ok(())
    }
}

pub fn try_reserve<T>(
    values: &mut Vec<T>,
    additional: usize,
    resource: &'static str,
) -> Result<(), ImportError> {
    values.try_reserve(additional).map_err(|_| {
        ImportErrorKind::Allocation {
            resource,
            additional,
        }
        .into()
    })
}

pub(crate) fn check_limit(
    resource: &'static str,
    actual: u64,
    maximum: u64,
) -> Result<(), ImportError> {
    if actual <= maximum {
        Ok(())
    } else {
        Err(ImportErrorKind::LimitExceeded {
            resource,
            actual,
            maximum,
        }
        .into())
    }
}
