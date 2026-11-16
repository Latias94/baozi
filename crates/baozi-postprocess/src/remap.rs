use std::{fmt, ops::Range};

use baozi_core::PrimitiveId;
use thiserror::Error;

/// A generation- and mesh-qualified source vertex endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrimitiveVertex {
    pub primitive: PrimitiveId,
    pub index: u32,
}

/// A generation- and mesh-qualified corner endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrimitiveCorner {
    pub primitive: PrimitiveId,
    pub index: u32,
}

/// A generation- and mesh-qualified face endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrimitiveFace {
    pub primitive: PrimitiveId,
    pub index: u32,
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum TriangulationRemapError {
    #[error("the remap endpoint belongs to a different primitive or generation")]
    ForeignOwner,
    #[error("the remap endpoint index is outside its domain")]
    OutOfRange,
}

/// A lowered target's complete input-to-final Corner/Face relation.
///
/// The owning geometry report retains the origins independently of either Scene. This borrowed
/// view never invents an intermediate generation and can accompany other actual field effects.
#[derive(Clone, Copy)]
pub struct TriangulationRemap<'a> {
    target: crate::PreparedPrimitiveReport<'a>,
}

impl<'a> TriangulationRemap<'a> {
    pub(crate) const fn new(target: crate::PreparedPrimitiveReport<'a>) -> Self {
        Self { target }
    }

    pub fn input_target(&self) -> PrimitiveId {
        self.target.input_target()
    }
    pub fn output_target(&self) -> PrimitiveId {
        self.target.output_target()
    }

    /// Returns one source corner ordinal for every output corner, in triangle order.
    pub fn source_corner_origins(&self) -> &'a [u32] {
        self.target
            .source_corner_origins()
            .expect("published origins")
    }

    /// Returns source-face output-triangle prefix offsets, including both endpoints.
    pub fn source_face_triangle_offsets(&self) -> &'a [u32] {
        self.target
            .source_face_triangle_offsets()
            .expect("published offsets")
    }

    pub fn source_corner_count(&self) -> u32 {
        self.target.source_corner_count()
    }
    pub fn vertex_count(&self) -> u32 {
        self.target.vertex_count()
    }

    /// Triangulation preserves all vertex values and their order; no vertex is added or removed.
    pub const fn preserves_vertex_identity(&self) -> bool {
        true
    }

    /// Whether existing source fields survive through their domain origins.
    /// Adding a previously absent field does not replace or remove an authored value.
    pub fn preserves_source_fields(&self) -> bool {
        !self.target.replaced_authored_normals()
            && !self.target.replaced_authored_tangents()
            && !self.target.removed_tangents()
    }

    /// Bounds are affected; this declaration does not assert that a bounds cache exists.
    pub const fn invalidates_bounds(&self) -> bool {
        true
    }

    pub fn corner_origin(
        &self,
        endpoint: PrimitiveCorner,
    ) -> Result<PrimitiveCorner, TriangulationRemapError> {
        if endpoint.primitive != self.output_target() {
            return Err(TriangulationRemapError::ForeignOwner);
        }
        let index = *self
            .source_corner_origins()
            .get(endpoint.index as usize)
            .ok_or(TriangulationRemapError::OutOfRange)?;
        Ok(PrimitiveCorner {
            primitive: self.input_target(),
            index,
        })
    }

    /// Enumerates every occurrence of one source corner; repeated appearances remain explicit.
    pub fn corner_images(
        &self,
        endpoint: PrimitiveCorner,
    ) -> Result<impl Iterator<Item = PrimitiveCorner> + '_, TriangulationRemapError> {
        if endpoint.primitive != self.input_target() {
            return Err(TriangulationRemapError::ForeignOwner);
        }
        if endpoint.index >= self.source_corner_count() {
            return Err(TriangulationRemapError::OutOfRange);
        }
        Ok(self
            .source_corner_origins()
            .iter()
            .enumerate()
            .filter(move |(_, source)| **source == endpoint.index)
            .map(move |(index, _)| PrimitiveCorner {
                primitive: self.output_target(),
                index: index as u32,
            }))
    }

    /// Returns a contiguous output-face range; its endpoints belong to `output_target()`.
    pub fn face_range(
        &self,
        endpoint: PrimitiveFace,
    ) -> Result<Range<u32>, TriangulationRemapError> {
        if endpoint.primitive != self.input_target() {
            return Err(TriangulationRemapError::ForeignOwner);
        }
        let offsets = self.source_face_triangle_offsets();
        let index = endpoint.index as usize;
        let pair = offsets
            .get(index..)
            .and_then(|tail| tail.get(..2))
            .ok_or(TriangulationRemapError::OutOfRange)?;
        Ok(pair[0]..pair[1])
    }

    pub fn face_origin(
        &self,
        endpoint: PrimitiveFace,
    ) -> Result<PrimitiveFace, TriangulationRemapError> {
        if endpoint.primitive != self.output_target() {
            return Err(TriangulationRemapError::ForeignOwner);
        }
        let offsets = self.source_face_triangle_offsets();
        if offsets.last().is_none_or(|&end| endpoint.index >= end) {
            return Err(TriangulationRemapError::OutOfRange);
        }
        let index = offsets.partition_point(|&start| start <= endpoint.index) - 1;
        Ok(PrimitiveFace {
            primitive: self.input_target(),
            index: index as u32,
        })
    }
}

impl fmt::Debug for TriangulationRemap<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TriangulationRemap")
            .field("input", &self.input_target())
            .field("output", &self.output_target())
            .field("source_corners", &self.source_corner_count())
            .field("output_corners", &self.source_corner_origins().len())
            .finish_non_exhaustive()
    }
}
