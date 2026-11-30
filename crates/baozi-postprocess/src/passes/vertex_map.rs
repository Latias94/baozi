use std::ops::Range;

use baozi_core::{
    AttributeDomain, InfluenceRows, MorphDelta, MorphTargetDeltas, Positions, Primitive,
    TopologyKind,
};

use super::attribute_remap::{extend_row, gather, invalid_row, rebuild_attributes};
use super::topology::{checkpoint, face_layout, face_width, list_topology, validate_topology};
use crate::{PassContext, PostProcessError};

pub(super) fn reserved<T>(count: usize) -> Result<Vec<T>, PostProcessError> {
    let mut values = Vec::new();
    values.try_reserve_exact(count)?;
    Ok(values)
}

pub(super) fn filled<T: Copy>(count: usize, value: T) -> Result<Vec<T>, PostProcessError> {
    let mut values = reserved(count)?;
    values.resize(count, value);
    Ok(values)
}

/// Source rows in each attribute domain for one unified output vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexSource {
    /// Index into the source position stream and vertex attributes.
    pub vertex: usize,
    /// Index into the source corner stream and corner attributes.
    pub corner: usize,
    /// Index into the source face stream and face attributes.
    pub face: usize,
}

impl VertexSource {
    /// Selects the row for the requested attribute domain.
    pub fn at(self, domain: AttributeDomain) -> usize {
        match domain {
            AttributeDomain::Vertex => self.vertex,
            AttributeDomain::Corner => self.corner,
            AttributeDomain::Face => self.face,
            _ => usize::MAX,
        }
    }
}

/// A borrowed selection of source rows in output order. Rows may be repeated.
#[derive(Debug, Clone, Copy)]
pub enum Rows<'a> {
    /// Selects `start..end` with an exclusive upper bound. Remapping rejects reversed ranges.
    Contiguous(usize, usize),
    /// Selects source rows in the order of their explicit indices.
    Mapped(&'a [usize]),
    /// Selects the three consecutive corners of each listed triangle-list face.
    TriangleCorners(&'a [usize]),
    /// Selects rows for one domain from unified vertex sources.
    Unified(&'a [VertexSource], AttributeDomain),
}

impl<'a> Rows<'a> {
    /// Selects a contiguous range of source rows.
    pub fn range(range: Range<usize>) -> Self {
        Self::Contiguous(range.start, range.end)
    }

    /// Returns the number of selected rows. A reversed range selects zero rows.
    pub fn len(self) -> usize {
        match self {
            Self::Contiguous(start, end) => end.saturating_sub(start),
            Self::Mapped(rows) => rows.len(),
            Self::TriangleCorners(faces) => faces.len().saturating_mul(3),
            Self::Unified(sources, _) => sources.len(),
        }
    }

    /// Returns whether the selection yields zero rows.
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Iterates over the raw source indices. A triangle corner that exceeds `usize` yields
    /// `usize::MAX`. The remapping helpers check indices against the corresponding source length.
    pub fn iter(self) -> impl ExactSizeIterator<Item = usize> + 'a {
        (0..self.len()).map(move |row| match self {
            Self::Contiguous(start, _) => start + row,
            Self::Mapped(rows) => rows[row],
            Self::TriangleCorners(faces) => {
                faces[row / 3].saturating_mul(3).saturating_add(row % 3)
            }
            Self::Unified(sources, domain) => sources[row].at(domain),
        })
    }

    pub(super) fn checked_len(self) -> Result<usize, PostProcessError> {
        match self {
            Self::Contiguous(start, end) => end.checked_sub(start).ok_or_else(invalid_row),
            Self::TriangleCorners(faces) => faces.len().checked_mul(3).ok_or_else(invalid_row),
            _ => Ok(self.len()),
        }
    }

    pub(super) fn check(
        self,
        source_len: usize,
        ctx: Option<&PassContext<'_>>,
    ) -> Result<bool, PostProcessError> {
        let mut identity = self.checked_len()? == source_len;
        if let Self::Contiguous(_, end) = self {
            checkpoint(ctx, 0)?;
            return if end <= source_len {
                Ok(identity)
            } else {
                Err(invalid_row())
            };
        }
        for (index, row) in self.iter().enumerate() {
            checkpoint(ctx, index)?;
            if row >= source_len {
                return Err(invalid_row());
            }
            identity &= row == index;
        }
        Ok(identity)
    }
}

/// Describes how to rebuild vertex and corner attributes from an existing primitive.
#[derive(Debug, Clone, Copy)]
pub enum VertexMap<'a> {
    /// Retains the original attribute domains using independent row selections.
    Separate {
        /// One source vertex for every output vertex.
        vertices: &'a [usize],
        /// One source corner for every output corner.
        corners: Rows<'a>,
    },
    /// Promotes corner and face attributes to the vertex domain using a source for each new vertex.
    Unified(&'a [VertexSource]),
}

impl<'a> VertexMap<'a> {
    /// Builds a primitive with the source topology, including all attributes, skin rows, and
    /// morph deltas. Use `faces` to select one source face per output face, and `indices` to
    /// index the new vertices. `None` uses the new vertices in order.
    ///
    /// Returns an error for out-of-bounds selections, malformed attribute rows, or an invalid
    /// output layout. Scene-level references are copied. Clear or regenerate cached bounds when
    /// the remapped geometry changes its extent.
    pub fn remap(
        &self,
        source: &Primitive,
        faces: Rows<'a>,
        indices: Option<Vec<u32>>,
    ) -> Result<Primitive, PostProcessError> {
        self.remap_with_context(source, faces, indices, None)
    }

    /// Builds the same primitive as [`Self::remap`] while polling an optional context for
    /// cancellation during row validation and copying. The source is borrowed throughout.
    pub fn remap_with_context(
        &self,
        source: &Primitive,
        faces: Rows<'a>,
        indices: Option<Vec<u32>>,
        ctx: Option<&PassContext<'_>>,
    ) -> Result<Primitive, PostProcessError> {
        validate_topology(source, ctx)?;
        let rows = |domain| match (self, domain) {
            (
                Self::Unified(sources),
                AttributeDomain::Vertex | AttributeDomain::Corner | AttributeDomain::Face,
            ) => Ok(Rows::Unified(sources, domain)),
            (Self::Separate { vertices, .. }, AttributeDomain::Vertex) => {
                Ok(Rows::Mapped(vertices))
            }
            (Self::Separate { corners, .. }, AttributeDomain::Corner) => Ok(*corners),
            (Self::Separate { .. }, AttributeDomain::Face) => Ok(faces),
            _ => Err(PostProcessError::invalid("unsupported attribute domain")),
        };
        let vertices = rows(AttributeDomain::Vertex)?;
        let source_vertices = source.positions.len();
        vertices.check(source_vertices, ctx)?;
        faces.check(source.face_count(), ctx)?;
        rows(AttributeDomain::Corner)?.check(source.corner_count(), ctx)?;
        if matches!(self, Self::Unified(_)) {
            rows(AttributeDomain::Face)?.check(source.face_count(), ctx)?;
        }
        let output_vertices = vertices.len();
        let output_corners = indices.as_ref().map_or(output_vertices, Vec::len);
        if let Self::Separate { corners, .. } = self
            && corners.len() != output_corners
        {
            return Err(PostProcessError::invalid(
                "corner remap length does not match the output corner count",
            ));
        }
        if let Some(indices) = &indices {
            for (corner, &index) in indices.iter().enumerate() {
                checkpoint(ctx, corner)?;
                if index as usize >= output_vertices {
                    return Err(PostProcessError::invalid(
                        "output vertex index is out of bounds",
                    ));
                }
            }
        }

        let polygon_face_sizes = source
            .polygon_face_sizes
            .as_ref()
            .map(|values| gather(values, faces, ctx))
            .transpose()?;
        if face_layout(
            source.topology,
            polygon_face_sizes.as_deref(),
            output_corners,
            ctx,
        )? != faces.len()
        {
            return Err(PostProcessError::invalid(
                "face remap length does not match the output topology",
            ));
        }

        let mut material_variants = reserved(source.material_variants.len())?;
        material_variants.extend_from_slice(&source.material_variants);
        let mut result =
            rebuild_attributes(source, rows, faces, matches!(self, Self::Unified(_)), ctx)?;
        result.topology = source.topology;
        result.material = source.material;
        result.material_variants = material_variants;
        result.indices = indices;
        result.polygon_face_sizes = polygon_face_sizes;
        result.positions = match &source.positions {
            Positions::F32(values) => Positions::F32(gather(values, vertices, ctx)?),
            Positions::F64(values) => Positions::F64(gather(values, vertices, ctx)?),
            _ => return Err(PostProcessError::invalid("unsupported position encoding")),
        };
        result.influences = source
            .influences
            .as_ref()
            .map(|skin| remap_influences(skin, source_vertices, vertices, ctx))
            .transpose()?;
        result.bounds = source.bounds.filter(|_| !vertices.is_empty());
        result.metadata = source.metadata.clone();
        result
            .morph_deltas
            .try_reserve_exact(source.morph_deltas.len())?;
        let morph = |delta: &Option<MorphDelta>| {
            delta
                .as_ref()
                .map(|delta| remap_morph(delta, source_vertices, vertices, ctx))
                .transpose()
        };
        for (index, input) in source.morph_deltas.iter().enumerate() {
            checkpoint(ctx, index)?;
            result.morph_deltas.push(
                MorphTargetDeltas::default()
                    .with_positions(morph(&input.positions)?)
                    .with_normals(morph(&input.normals)?)
                    .with_tangents(morph(&input.tangents)?),
            );
        }
        checkpoint(ctx, 0)?;
        Ok(result)
    }
}

fn remap_influences(
    skin: &InfluenceRows,
    source_vertices: usize,
    vertices: Rows<'_>,
    ctx: Option<&PassContext<'_>>,
) -> Result<InfluenceRows, PostProcessError> {
    if skin.offsets.len().checked_sub(1) != Some(source_vertices)
        || skin.offsets.first() != Some(&0)
        || skin.offsets.last().map(|&offset| offset as usize) != Some(skin.joints.len())
        || skin.joints.len() != skin.weights.len()
    {
        return Err(invalid_row());
    }
    for (index, offsets) in skin.offsets.windows(2).enumerate() {
        checkpoint(ctx, index)?;
        if offsets[0] > offsets[1] {
            return Err(invalid_row());
        }
    }
    let mut output = InfluenceRows {
        offsets: reserved(vertices.len().checked_add(1).ok_or_else(invalid_row)?)?,
        joints: Vec::new(),
        weights: Vec::new(),
    };
    output.offsets.push(0);
    for (index, vertex) in vertices.iter().enumerate() {
        checkpoint(ctx, index)?;
        let (joints, weights) = skin.row(vertex).ok_or_else(invalid_row)?;
        let total = output
            .joints
            .len()
            .checked_add(joints.len())
            .ok_or_else(invalid_row)?;
        let offset = u32::try_from(total)
            .map_err(|_| PostProcessError::invalid("remapped skin influence count exceeds u32"))?;
        output.joints.try_reserve(joints.len())?;
        output.weights.try_reserve(weights.len())?;
        extend_row(&mut output.joints, joints, ctx)?;
        extend_row(&mut output.weights, weights, ctx)?;
        output.offsets.push(offset);
    }
    Ok(output)
}

pub(super) fn sparse_row(indices: &[u32], vertex: usize) -> Option<usize> {
    indices.binary_search(&u32::try_from(vertex).ok()?).ok()
}

fn remap_morph(
    delta: &MorphDelta,
    source_vertices: usize,
    vertices: Rows<'_>,
    ctx: Option<&PassContext<'_>>,
) -> Result<MorphDelta, PostProcessError> {
    match delta {
        MorphDelta::Dense(values) if values.len() == source_vertices => {
            Ok(MorphDelta::Dense(gather(values, vertices, ctx)?))
        }
        MorphDelta::Dense(_) => Err(invalid_row()),
        MorphDelta::Sparse { indices, values } => {
            if indices.len() != values.len()
                || indices
                    .last()
                    .is_some_and(|&index| index as usize >= source_vertices)
            {
                return Err(invalid_row());
            }
            for (index, pair) in indices.windows(2).enumerate() {
                checkpoint(ctx, index)?;
                if pair[0] >= pair[1] {
                    return Err(invalid_row());
                }
            }
            let mut new_indices = Vec::new();
            let mut new_values = Vec::new();
            if !indices.is_empty() {
                // Walking the images keeps sparse indices sorted even for seams and permutations.
                for (new_index, source) in vertices.iter().enumerate() {
                    checkpoint(ctx, new_index)?;
                    if let Some(row) = sparse_row(indices, source) {
                        new_indices.try_reserve(1)?;
                        new_values.try_reserve(1)?;
                        new_indices.push(index32(new_index)?);
                        new_values.push(*values.get(row).ok_or_else(invalid_row)?);
                    }
                }
            }
            Ok(MorphDelta::Sparse {
                indices: new_indices,
                values: new_values,
            })
        }
        _ => Err(PostProcessError::invalid(
            "unsupported morph delta encoding",
        )),
    }
}

pub(super) fn index32(index: usize) -> Result<u32, PostProcessError> {
    u32::try_from(index).map_err(|_| PostProcessError::invalid("remapped vertex index exceeds u32"))
}

/// Reusable old-to-new vertex lookup in insertion order.
#[derive(Debug)]
pub struct VertexOrder {
    slots: Vec<usize>,
    vertices: Vec<usize>,
}

impl VertexOrder {
    /// Creates an empty lookup for source indices in `0..vertices`.
    pub fn new(vertices: usize) -> Result<Self, PostProcessError> {
        Ok(Self {
            slots: filled(vertices, usize::MAX)?,
            vertices: Vec::new(),
        })
    }

    /// Returns source vertex indices in output order.
    pub fn vertices(&self) -> &[usize] {
        &self.vertices
    }

    /// Looks up or assigns an output index. Returns an error for an invalid source index or
    /// when the output index exceeds `u32`.
    pub fn index(&mut self, source: usize) -> Result<u32, PostProcessError> {
        let slot = self.slots.get_mut(source).ok_or_else(invalid_row)?;
        if *slot == usize::MAX {
            let index = index32(self.vertices.len())?;
            self.vertices.try_reserve(1)?;
            *slot = self.vertices.len();
            self.vertices.push(source);
            return Ok(index);
        }
        index32(*slot)
    }

    /// Releases assignments beyond `count`, reusing the lookup's storage. Counts at or above
    /// the current length preserve all assignments.
    pub fn truncate(&mut self, count: usize) {
        let count = count.min(self.vertices.len());
        for source in self.vertices.drain(count..) {
            self.slots[source] = usize::MAX;
        }
    }
}

pub(super) fn is_strip(topology: TopologyKind) -> bool {
    list_topology(topology) != topology
}

pub(super) fn face_sizes<'a>(
    primitive: &'a Primitive,
    context: &PassContext<'_>,
) -> Result<impl ExactSizeIterator<Item = usize> + 'a, PostProcessError> {
    let invalid =
        || PostProcessError::invalid("inconsistent face sizes or unsupported list topology");
    let polygons = primitive.polygon_face_sizes.as_deref();
    let width = match (primitive.topology, polygons) {
        (TopologyKind::Polygons, _) => {
            validate_topology(primitive, Some(context))?;
            0
        }
        (topology, None) if !is_strip(topology) => face_width(topology),
        _ => return Err(invalid()),
    };
    if width != 0 && !primitive.corner_count().is_multiple_of(width) {
        return Err(invalid());
    }
    Ok((0..primitive.face_count())
        .map(move |face| polygons.map_or(width, |sizes| sizes[face] as usize)))
}
