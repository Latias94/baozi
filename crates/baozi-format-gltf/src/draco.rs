use std::collections::BTreeMap;

use baozi_core::TopologyKind;
use baozi_import::{ByteReservation, ImportError};
use serde::Deserialize;

use crate::accessor::{Accessor, Component, Shape};
use crate::integer::{self, Integer};

pub(crate) const EXTENSION: &str = "KHR_draco_mesh_compression";

/// A Draco decoder configured for the glTF importer.
///
/// This crate does not select a decoder. The `baozi` facade installs its optional
/// Draco implementation when built with its `draco` feature.
pub trait DracoDecoder: Send + Sync {
    /// Returns whether this decoder accepts overlapping calls for independent primitives.
    ///
    /// The default preserves serial callback order even on a host pool. Opted-in
    /// decoders must not rely on call order or change the import's shared cancellation
    /// token. A synchronous call already in progress is not interrupted by an earlier
    /// failure or cancellation.
    fn supports_parallel_decode(&self) -> bool {
        false
    }

    /// Upper bound on temporary bytes charged by one call to [`Self::decode_with_budget`].
    ///
    /// Parallel admission uses this bound in addition to the returned accessor payload.
    /// The default keeps existing decoders responsible for their own temporary allocations.
    fn working_memory_limit(&self) -> u64 {
        0
    }

    /// Number of calls that can start together at their full per-call work allowance.
    ///
    /// A decoder with an operation-wide work quota can return zero when the next call
    /// must use only the remaining work serially. Decoders without a shared quota need
    /// not override this method.
    fn parallel_work_capacity(&self) -> usize {
        usize::MAX
    }

    /// Decodes one primitive and writes only the requested attributes and indices.
    ///
    /// The bitstream is untrusted. Before allocating output, the decoder must check
    /// its sizes against the requested counts and [`DracoDecodeRequest::max_output_bytes`].
    /// It must also bound its own working memory.
    ///
    /// The decoder must preserve the primitive's vertex and index order so that
    /// uncompressed attributes and morph targets still refer to the same vertices.
    /// The importer applies any sparse accessor overrides after decoding.
    ///
    /// With the `parallel` feature, a caller-provided pool, and
    /// [`Self::supports_parallel_decode`], requests for independent primitives can overlap.
    fn decode(&self, request: DracoDecodeRequest<'_>)
    -> Result<DracoDecodedPrimitive, ImportError>;

    /// Decodes with an initially empty temporary reservation on the import's byte ledger.
    ///
    /// The accessor payload is already charged. Temporary bytes must not be committed
    /// or exceed [`Self::working_memory_limit`]. The default reserves the whole declared
    /// working allowance for the duration of [`Self::decode`].
    fn decode_with_budget(
        &self,
        request: DracoDecodeRequest<'_>,
        mut temporary: ByteReservation,
    ) -> Result<DracoDecodedPrimitive, ImportError> {
        let working = self.working_memory_limit();
        if working != 0 {
            temporary.reserve_more("Draco working bytes", working)?;
        }
        self.decode(request)
    }
}

/// A glTF accessor's scalar encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DracoComponentType {
    /// Signed 8-bit integer (`BYTE`, component type `5120`).
    I8,
    /// Unsigned 8-bit integer (`UNSIGNED_BYTE`, component type `5121`).
    U8,
    /// Signed 16-bit integer (`SHORT`, component type `5122`).
    I16,
    /// Unsigned 16-bit integer (`UNSIGNED_SHORT`, component type `5123`).
    U16,
    /// Unsigned 32-bit integer (`UNSIGNED_INT`, component type `5125`).
    U32,
    /// IEEE 754 single-precision float (`FLOAT`, component type `5126`).
    F32,
}

/// A glTF accessor's element shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DracoAccessorShape {
    /// One component (`SCALAR`).
    Scalar,
    /// Two-component vector (`VEC2`).
    Vec2,
    /// Three-component vector (`VEC3`).
    Vec3,
    /// Four-component vector (`VEC4`).
    Vec4,
    /// Column-major 2×2 matrix (`MAT2`).
    Mat2,
    /// Column-major 3×3 matrix (`MAT3`).
    Mat3,
    /// Column-major 4×4 matrix (`MAT4`).
    Mat4,
}

/// The exact encoding expected for one expanded Draco accessor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DracoAccessorFormat {
    /// The scalar encoding used for each component.
    pub component_type: DracoComponentType,
    /// The shape of each element.
    pub shape: DracoAccessorShape,
    /// Whether the importer will normalize the returned integer components.
    pub normalized: bool,
}

/// The encoding and size expected for a decoded accessor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DracoAccessorRequest {
    /// The glTF accessor encoding the decoder must emit.
    pub format: DracoAccessorFormat,
    /// The exact number of elements to emit.
    pub count: usize,
    /// The exact byte length, including any matrix column padding.
    pub byte_len: usize,
}

/// A vertex attribute to retrieve from the decoded Draco geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DracoAttributeRequest<'a> {
    /// The primitive's glTF attribute semantic, such as `POSITION` or `TEXCOORD_0`.
    pub semantic: &'a str,
    /// The attribute's unique ID in the Draco bitstream, not its glTF accessor index.
    pub id: u32,
    /// The glTF accessor layout and size to emit for this semantic.
    pub accessor: DracoAccessorRequest,
}

/// Borrowed input and output requirements for decoding one glTF primitive.
#[derive(Clone, Copy)]
pub struct DracoDecodeRequest<'a> {
    /// The bytes of the Draco extension's `bufferView`.
    pub compressed: &'a [u8],
    /// The primitive's declared topology, either triangles or a triangle strip.
    pub topology: TopologyKind,
    /// The vertex count declared by the primitive's position accessor.
    pub vertex_count: usize,
    /// Compressed attributes to emit, sorted by glTF semantic. Different semantics
    /// can reference the same Draco attribute ID, but each needs its own output.
    pub attributes: &'a [DracoAttributeRequest<'a>],
    /// The index layout to emit. When absent, emit vertices in draw order and no indices.
    pub indices: Option<DracoAccessorRequest>,
    /// Maximum total bytes of returned accessor data, precharged to the import budget.
    pub max_output_bytes: usize,
}

/// The decoded data for one requested accessor.
#[derive(Debug)]
pub struct DracoDecodedAccessor {
    /// The actual format of the returned bytes, which must match the request.
    pub format: DracoAccessorFormat,
    /// Tightly packed, little-endian elements. Do not normalize integers before
    /// writing them. Matrices are stored column-major with each column padded to
    /// a multiple of four bytes. No interleaving, extra rows or other padding is
    /// permitted.
    pub bytes: Vec<u8>,
}

/// The complete result of decoding the requested portion of a glTF primitive.
#[derive(Debug, Default)]
pub struct DracoDecodedPrimitive {
    /// Exactly one decoded accessor per requested glTF semantic.
    pub attributes: BTreeMap<String, DracoDecodedAccessor>,
    /// The decoded indices, present exactly when they were requested.
    pub indices: Option<DracoDecodedAccessor>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Compression {
    #[serde(deserialize_with = "integer::deserialize")]
    pub(crate) buffer_view: usize,
    pub(crate) attributes: BTreeMap<String, Integer<u32>>,
}

pub(crate) fn missing_decoder() -> ImportError {
    ImportError::invalid_data(
        "cannot decode KHR_draco_mesh_compression without a DracoDecoder \
         (configure GltfOptions::with_draco_decoder)",
    )
}

impl DracoAccessorRequest {
    pub(crate) fn from_accessor(accessor: &Accessor, index: usize) -> Result<Self, ImportError> {
        let (shape, component, normalized) = accessor.encoding();
        Ok(Self {
            format: DracoAccessorFormat {
                component_type: match component {
                    Component::I8 => DracoComponentType::I8,
                    Component::U8 => DracoComponentType::U8,
                    Component::I16 => DracoComponentType::I16,
                    Component::U16 => DracoComponentType::U16,
                    Component::U32 => DracoComponentType::U32,
                    Component::F32 => DracoComponentType::F32,
                },
                shape: match shape {
                    Shape::Scalar => DracoAccessorShape::Scalar,
                    Shape::Vec2 => DracoAccessorShape::Vec2,
                    Shape::Vec3 => DracoAccessorShape::Vec3,
                    Shape::Vec4 => DracoAccessorShape::Vec4,
                    Shape::Mat2 => DracoAccessorShape::Mat2,
                    Shape::Mat3 => DracoAccessorShape::Mat3,
                    Shape::Mat4 => DracoAccessorShape::Mat4,
                },
                normalized,
            },
            count: accessor.count(),
            byte_len: accessor.packed_byte_len(index)?,
        })
    }
}

pub(crate) fn output_byte_len(
    attributes: &[DracoAttributeRequest<'_>],
    indices: Option<DracoAccessorRequest>,
) -> Result<usize, ImportError> {
    let indices = indices.map_or(0, |accessor| accessor.byte_len);
    attributes
        .iter()
        .try_fold(indices, |total, attribute| {
            total.checked_add(attribute.accessor.byte_len)
        })
        .ok_or_else(|| ImportError::invalid_data("Draco output byte count overflow"))
}

impl DracoDecodedPrimitive {
    pub(crate) fn validate(&self, request: DracoDecodeRequest<'_>) -> Result<(), ImportError> {
        if self.attributes.len() != request.attributes.len() {
            return Err(ImportError::invalid_data(
                "Draco decoder returned the wrong number of attributes",
            ));
        }
        for attribute in request.attributes {
            let data = self.attributes.get(attribute.semantic).ok_or_else(|| {
                ImportError::invalid_data(format!(
                    "Draco decoder did not return attribute {}",
                    attribute.semantic
                ))
            })?;
            data.validate(attribute.accessor, attribute.semantic)?;
        }
        match (&self.indices, request.indices) {
            (Some(data), Some(accessor)) => data.validate(accessor, "indices"),
            (None, None) => Ok(()),
            _ => Err(ImportError::invalid_data(
                "Draco decoder returned unexpected or missing indices",
            )),
        }
    }
}

impl DracoDecodedAccessor {
    fn validate(&self, request: DracoAccessorRequest, name: &str) -> Result<(), ImportError> {
        if self.format != request.format {
            return Err(ImportError::invalid_data(format!(
                "Draco decoder returned the wrong encoding for {name}"
            )));
        }
        if self.bytes.len() != request.byte_len {
            return Err(ImportError::invalid_data(format!(
                "Draco decoder returned {} bytes for {name}, expected length {}",
                self.bytes.len(),
                request.byte_len
            )));
        }
        Ok(())
    }
}
