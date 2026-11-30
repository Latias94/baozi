use std::collections::HashSet;

use baozi_core::{ImageData, Scene};

use crate::{ImportError, util::alloc::try_reserve_set};

/// Resource, scene, and diagnostic limits for one import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportLimits {
    /// Maximum admitted length of a single file or embedded resource.
    pub max_file_bytes: u64,
    /// Maximum cumulative bytes admitted by an import and its decoders.
    pub max_total_bytes: u64,
    /// Maximum number of files admitted, including the primary asset.
    pub max_files: usize,
    /// Maximum path and row bytes retained for distinct asset observations.
    ///
    /// This separate metadata limit includes unresolved I/O attempts such as missing sidecars.
    /// Missing files do not consume the file or source-byte budgets.
    pub max_asset_observation_bytes: u64,
    /// Maximum number of vertices across all mesh primitives.
    pub max_vertices: usize,
    /// Maximum number of explicit indices across all mesh primitives.
    pub max_indices: usize,
    /// Maximum number of meshes in the scene.
    pub max_meshes: usize,
    /// Maximum number of nodes in the scene.
    pub max_nodes: usize,
    /// Maximum hierarchy depth, where each root has depth one.
    pub max_depth: usize,
    /// Maximum cumulative size of distinct image payloads in bytes.
    pub max_image_bytes: u64,
    /// Maximum number of selected DCC properties captured across the import.
    pub max_custom_properties: usize,
    /// Maximum storage charged for captured DCC property keys, values, and entry slots.
    pub max_custom_property_bytes: u64,
    /// Maximum diagnostics retained in the report.
    pub max_diagnostics: usize,
}

impl Default for ImportLimits {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportLimits {
    /// Creates the default import limits.
    pub const fn new() -> Self {
        Self {
            max_file_bytes: 512 * 1024 * 1024,
            max_total_bytes: 1024 * 1024 * 1024,
            max_files: 4096,
            max_asset_observation_bytes: 16 * 1024 * 1024,
            max_vertices: 16_000_000,
            max_indices: 48_000_000,
            max_meshes: 65_536,
            max_nodes: 65_536,
            max_depth: 256,
            max_image_bytes: 512 * 1024 * 1024,
            max_custom_properties: 16_384,
            max_custom_property_bytes: 4 * 1024 * 1024,
            max_diagnostics: 1024,
        }
    }
    /// Sets the `max_file_bytes` setting.
    #[must_use]
    pub const fn with_max_file_bytes(mut self, value: u64) -> Self {
        self.max_file_bytes = value;
        self
    }

    /// Sets the `max_total_bytes` setting.
    #[must_use]
    pub const fn with_max_total_bytes(mut self, value: u64) -> Self {
        self.max_total_bytes = value;
        self
    }

    /// Sets the `max_files` setting.
    #[must_use]
    pub const fn with_max_files(mut self, value: usize) -> Self {
        self.max_files = value;
        self
    }

    /// Sets the `max_asset_observation_bytes` setting.
    #[must_use]
    pub const fn with_max_asset_observation_bytes(mut self, value: u64) -> Self {
        self.max_asset_observation_bytes = value;
        self
    }

    /// Sets the `max_vertices` setting.
    #[must_use]
    pub const fn with_max_vertices(mut self, value: usize) -> Self {
        self.max_vertices = value;
        self
    }

    /// Sets the `max_indices` setting.
    #[must_use]
    pub const fn with_max_indices(mut self, value: usize) -> Self {
        self.max_indices = value;
        self
    }

    /// Sets the `max_meshes` setting.
    #[must_use]
    pub const fn with_max_meshes(mut self, value: usize) -> Self {
        self.max_meshes = value;
        self
    }

    /// Sets the `max_nodes` setting.
    #[must_use]
    pub const fn with_max_nodes(mut self, value: usize) -> Self {
        self.max_nodes = value;
        self
    }

    /// Sets the `max_depth` setting.
    #[must_use]
    pub const fn with_max_depth(mut self, value: usize) -> Self {
        self.max_depth = value;
        self
    }

    /// Sets the `max_image_bytes` setting.
    #[must_use]
    pub const fn with_max_image_bytes(mut self, value: u64) -> Self {
        self.max_image_bytes = value;
        self
    }

    /// Sets the `max_custom_properties` setting.
    #[must_use]
    pub const fn with_max_custom_properties(mut self, value: usize) -> Self {
        self.max_custom_properties = value;
        self
    }

    /// Sets the `max_custom_property_bytes` setting.
    #[must_use]
    pub const fn with_max_custom_property_bytes(mut self, value: u64) -> Self {
        self.max_custom_property_bytes = value;
        self
    }

    /// Sets the `max_diagnostics` setting.
    #[must_use]
    pub const fn with_max_diagnostics(mut self, value: usize) -> Self {
        self.max_diagnostics = value;
        self
    }

    /// Checks a format's declared count before allocating or decoding its payload.
    pub fn check_count(
        resource: &'static str,
        actual: usize,
        maximum: usize,
    ) -> Result<(), ImportError> {
        Self::check_bytes(resource, actual as u64, maximum as u64)
    }

    /// Checks a byte count against the supplied maximum before reading or allocating.
    pub fn check_bytes(
        resource: &'static str,
        actual: u64,
        maximum: u64,
    ) -> Result<(), ImportError> {
        if actual <= maximum {
            Ok(())
        } else {
            Err(ImportError::limit_exceeded(resource, actual, maximum))
        }
    }

    /// Checks the aggregate size of distinct image payloads against the image quota.
    pub fn check_image_bytes(&self, bytes: u64) -> Result<(), ImportError> {
        Self::check_bytes("image bytes", bytes, self.max_image_bytes)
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
            try_reserve_set(&mut identities, 1, "image byte identities")?;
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
