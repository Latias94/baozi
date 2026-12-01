use baozi_export::{ExportContext, ExportOption};

/// Buffer storage for `.gltf` output. `.glb` always uses a binary chunk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfBufferLayout {
    /// Write self-contained JSON, with the buffer embedded as a data URI.
    Embedded,
    /// Write JSON and a sibling `.bin` containing geometry and any embedded images.
    Separate,
    /// Use a sibling buffer with a sink or file, and a data URI with a writer.
    #[default]
    Auto,
}

impl ExportOption for GltfBufferLayout {}

/// Controls how encoded images are stored independently of the geometry buffer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfImageLayout {
    /// Store PNG, JPEG, WebP, and Basis KTX2 images in buffer views.
    #[default]
    EmbeddedInBuffer,
    /// Write PNG, JPEG, WebP, and Basis KTX2 as sibling images referenced by URI.
    /// Requires a destination with sidecar support when images are present.
    SeparateFiles,
}

impl ExportOption for GltfImageLayout {}

/// Geometry encoding for glTF and GLB output.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfCompression {
    /// Preserve attribute precision and store uncompressed buffers.
    #[default]
    None,
    /// Use normalized integer encodings for normals, tangents, colors, and exactly
    /// representable UV streams.
    Quantized,
    /// Use `EXT_meshopt_compression` for geometry and animation, with compact integer
    /// encodings for supported directions and rotations. Requires the `meshopt` feature.
    Meshopt,
}

impl ExportOption for GltfCompression {}

/// Buffer layout, image layout, and geometry compression for [`crate::GltfExporter`].
///
/// Supply this value with [`baozi_export::ExportOptions::with_option`]. An individually
/// supplied layout or compression option overrides its corresponding field.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GltfExportOptions {
    /// Buffer layout for JSON glTF output.
    pub buffer_layout: GltfBufferLayout,
    /// Storage for encoded images.
    pub image_layout: GltfImageLayout,
    /// Encoding for geometry and animation streams.
    pub compression: GltfCompression,
}

impl GltfExportOptions {
    /// Selects the buffer layout for JSON glTF output.
    #[must_use]
    pub const fn with_buffer_layout(mut self, layout: GltfBufferLayout) -> Self {
        self.buffer_layout = layout;
        self
    }

    /// Selects how encoded images are stored.
    #[must_use]
    pub const fn with_image_layout(mut self, layout: GltfImageLayout) -> Self {
        self.image_layout = layout;
        self
    }

    /// Selects geometry and animation compression.
    #[must_use]
    pub const fn with_compression(mut self, compression: GltfCompression) -> Self {
        self.compression = compression;
        self
    }

    pub(super) fn resolve(ctx: &ExportContext<'_>) -> Self {
        let options = ctx.option::<Self>().copied().unwrap_or_default();
        Self {
            buffer_layout: ctx.option().copied().unwrap_or(options.buffer_layout),
            image_layout: ctx.option().copied().unwrap_or(options.image_layout),
            compression: ctx.option().copied().unwrap_or(options.compression),
        }
    }
}

impl ExportOption for GltfExportOptions {}
