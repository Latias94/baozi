use std::fmt;
use std::sync::Arc;

use crate::draco::DracoDecoder;

/// glTF import options.
#[derive(Default, Clone)]
pub struct GltfOptions {
    /// Selects which glTF scene to import.
    pub scene_selection: GltfSceneSelection,
    /// Optional Draco decoder. No decoder is built into the importer.
    pub draco_decoder: Option<Arc<dyn DracoDecoder>>,
}

impl baozi_import::ImportOption for GltfOptions {}

impl GltfOptions {
    /// Configures a decoder for `KHR_draco_mesh_compression`.
    #[must_use]
    pub fn with_draco_decoder(mut self, decoder: Arc<dyn DracoDecoder>) -> Self {
        self.draco_decoder = Some(decoder);
        self
    }

    /// Returns whether Draco decoding is configured.
    pub fn has_draco_decoder(&self) -> bool {
        self.draco_decoder.is_some()
    }
}

impl fmt::Debug for GltfOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GltfOptions")
            .field("scene_selection", &self.scene_selection)
            .field("has_draco_decoder", &self.has_draco_decoder())
            .finish()
    }
}

/// Source scene selection for glTF import.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum GltfSceneSelection {
    /// Selects the document's default scene, or the first scene when permitted by the import mode.
    #[default]
    Default,
    /// Selects a zero-based index in the document's scene list.
    Index(usize),
}
