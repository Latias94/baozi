use std::fmt;
use std::sync::Arc;

use crate::draco::DracoDecoder;
use crate::extensions::GltfImportExtension;

/// glTF import options.
#[derive(Default, Clone)]
#[non_exhaustive]
pub struct GltfOptions {
    /// Selects which glTF scene to import.
    pub scene_selection: GltfSceneSelection,
    /// Controls how a primitive's tangents are handled when it has no `NORMAL` attribute.
    pub tangents_without_normals: GltfTangentsWithoutNormals,
    /// Optional Draco decoder. No decoder is built into the importer.
    pub draco_decoder: Option<Arc<dyn DracoDecoder>>,
    /// Additional extension handlers, with one handler per extension name.
    pub extensions: Vec<Arc<dyn GltfImportExtension>>,
}

impl baozi_import::ImportOption for GltfOptions {}

impl GltfOptions {
    /// Sets the source scene selection.
    #[must_use]
    pub fn with_scene_selection(mut self, selection: GltfSceneSelection) -> Self {
        self.scene_selection = selection;
        self
    }

    /// Sets the import policy for tangent attributes without normals.
    #[must_use]
    pub fn with_tangents_without_normals(mut self, policy: GltfTangentsWithoutNormals) -> Self {
        self.tangents_without_normals = policy;
        self
    }

    /// Registers an additional extension handler. Invalid names, duplicate handlers, and
    /// attempts to replace built-in extensions are rejected when importing.
    #[must_use]
    pub fn with_extension(mut self, extension: impl GltfImportExtension + 'static) -> Self {
        self.extensions.push(Arc::new(extension));
        self
    }

    /// Configures a decoder for `KHR_draco_mesh_compression`.
    #[must_use]
    pub fn with_draco_decoder(mut self, decoder: impl DracoDecoder + 'static) -> Self {
        self.draco_decoder = Some(Arc::new(decoder));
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
            .field("tangents_without_normals", &self.tangents_without_normals)
            .field("has_draco_decoder", &self.has_draco_decoder())
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

/// Source scene selection for glTF import.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfSceneSelection {
    /// Selects the document's default scene, or the first scene when permitted by the import mode.
    #[default]
    Default,
    /// Selects a zero-based index in the document's scene list.
    Index(usize),
}

/// Import policy for tangents on a primitive without normals.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfTangentsWithoutNormals {
    /// Reject the primitive in Strict mode. Lenient mode warns and retains the tangents.
    #[default]
    RejectInStrict,
    /// Discard the tangents and their morph deltas so the consumer can generate flat normals.
    /// All other validation follows the configured import mode.
    Ignore,
}
