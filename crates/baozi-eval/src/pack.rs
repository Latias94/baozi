//! Packs mesh attributes and indices into GPU-friendly buffers.

use baozi_core::{InfluenceRows, Positions, Primitive, TexcoordValues, TopologyKind};

use crate::EvalError;

/// One field in an interleaved vertex record. Channel and influence set indices are zero-based.
///
/// Each joint or weight set has four lanes. Set `n` starts at lane `4 * n` of the vertex's
/// influence row and follows the stored order. Missing lanes, empty rows, and absent influence
/// streams supply zero joints and zero weights. Each field selects only its own four lanes.
/// Each weight keeps its authored scale when encoded as `f32`.
///
/// UNORM fields clamp each finite component to `[0, 1]`, multiply by 255, and round to the
/// nearest integer, with exact half steps rounded upward.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VertexAttributeSpec {
    /// Mesh-local position as `f32x3`. Double-precision positions are narrowed to `f32`.
    PositionF32,
    /// Mesh-local normal as `f32x3`.
    NormalF32,
    /// Mesh-local tangent as `f32x4`, including the stored `w` component.
    TangentF32,
    /// Texture coordinates as `f32x2`. The selected channel must have two components.
    TexcoordF32(u32),
    /// Authored RGBA as `f32x4`, in the channel's stored color space.
    ColorF32(u32),
    /// Authored RGBA as `unorm8x4`, in the channel's stored color space.
    ColorUnorm8(u32),
    /// Four joint palette indices as `u16x4`, each at most 65,535.
    JointsU16(u32),
    /// Four joint palette indices as `u8x4`, each at most 255.
    JointsU8(u32),
    /// Four finite, nonnegative weights as `f32x4`.
    WeightsF32(u32),
    /// Four finite, nonnegative weights as `unorm8x4`.
    WeightsUnorm8(u32),
}

impl VertexAttributeSpec {
    /// Returns the field size in bytes.
    pub const fn byte_size(self) -> usize {
        match self {
            Self::PositionF32 | Self::NormalF32 => 12,
            Self::TangentF32 | Self::ColorF32(_) | Self::WeightsF32(_) => 16,
            Self::TexcoordF32(_) | Self::JointsU16(_) => 8,
            Self::ColorUnorm8(_) | Self::JointsU8(_) | Self::WeightsUnorm8(_) => 4,
        }
    }
}

/// An ordered, nonempty list of fields. Each field starts immediately after the previous one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VertexLayout {
    /// Fields in byte order within each vertex record.
    pub attributes: Vec<VertexAttributeSpec>,
}

impl VertexLayout {
    /// Creates a layout with the given field order. Packing checks its validity.
    pub fn new(attributes: impl Into<Vec<VertexAttributeSpec>>) -> Self {
        Self {
            attributes: attributes.into(),
        }
    }

    /// Returns the vertex stride in bytes. Empty or overflowing layouts return an error.
    pub fn stride(&self) -> Result<usize, EvalError> {
        if self.attributes.is_empty() {
            return Err(EvalError::InvalidData("vertex layout has no attributes"));
        }
        self.attributes
            .iter()
            .try_fold(0usize, |stride, attribute| {
                stride
                    .checked_add(attribute.byte_size())
                    .ok_or(EvalError::InvalidData("vertex stride overflows usize"))
            })
    }
}

/// Interleaved vertex records and their index stream.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PackedMesh {
    /// Tightly interleaved bytes in vertex order, with each scalar encoded little-endian.
    pub vertices: Vec<u8>,
    /// Indices in the primitive's corner order.
    pub indices: PackedIndices,
    /// Number of bytes per vertex record.
    pub stride: usize,
    /// Number of vertex records, including unreferenced vertices.
    pub vertex_count: usize,
}

impl PackedMesh {
    /// Wraps already packed vertex and index buffers without copying or validation.
    ///
    /// For a valid mesh, `vertices` must contain `vertex_count` records of `stride` bytes each.
    pub const fn new(
        vertices: Vec<u8>,
        indices: PackedIndices,
        stride: usize,
        vertex_count: usize,
    ) -> Self {
        Self {
            vertices,
            indices,
            stride,
            vertex_count,
        }
    }
}

/// Indices stored as typed integers.
///
/// Use [`Self::from_primitive`] to choose the index width automatically and
/// [`Self::to_le_bytes`] for the canonical byte encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PackedIndices {
    /// 16-bit unsigned indices.
    U16(Vec<u16>),
    /// 32-bit unsigned indices.
    U32(Vec<u32>),
}

impl PackedIndices {
    /// Packs the corner stream at the smallest width that fits every index.
    ///
    /// Explicit indices must reference existing vertices. An unindexed primitive generates
    /// consecutive indices from zero through its last vertex. An explicit empty list yields an
    /// empty `U16` buffer. Line and triangle strips reserve the all-ones index for primitive
    /// restart, so a strip referencing vertex 65,535 uses `U32`.
    pub fn from_primitive(primitive: &Primitive) -> Result<Self, EvalError> {
        let (mut narrow, mut wide) = (Vec::new(), Vec::new());
        Ok(
            match pack_indices_into(primitive, &mut narrow, &mut wide)? {
                PackedIndexSlice::U16(_) => Self::U16(narrow),
                PackedIndexSlice::U32(_) => Self::U32(wide),
            },
        )
    }

    /// Returns the number of indices.
    pub fn len(&self) -> usize {
        match self {
            Self::U16(indices) => indices.len(),
            Self::U32(indices) => indices.len(),
        }
    }

    /// Returns whether the index buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Copies indices into little-endian bytes, with no padding between or after the indices.
    pub fn to_le_bytes(&self) -> Result<Vec<u8>, EvalError> {
        let index_size = match self {
            Self::U16(_) => size_of::<u16>(),
            Self::U32(_) => size_of::<u32>(),
        };
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(buffer_size(self.len(), index_size)?)?;
        match self {
            Self::U16(indices) => {
                bytes.extend(indices.iter().flat_map(|index| index.to_le_bytes()))
            }
            Self::U32(indices) => {
                bytes.extend(indices.iter().flat_map(|index| index.to_le_bytes()))
            }
        }
        Ok(bytes)
    }
}

/// The selected index width and the corresponding packed slice in a caller-owned buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PackedIndexSlice<'a> {
    /// 16-bit unsigned indices.
    U16(&'a [u16]),
    /// 32-bit unsigned indices.
    U32(&'a [u32]),
}

/// Packs indices using the same width and validation rules as [`PackedIndices::from_primitive`].
///
/// Replaces only the selected vector and returns its contents. The other vector is not touched.
/// Keep both vectors to reuse their capacity across calls that select different index widths.
/// If the selected vector has sufficient capacity, this operation does not allocate.
///
/// # Errors
///
/// Invalid indices, unrepresentable index streams, and reservation failures leave both vectors
/// unchanged.
pub fn pack_indices_into<'out>(
    primitive: &Primitive,
    narrow: &'out mut Vec<u16>,
    wide: &'out mut Vec<u32>,
) -> Result<PackedIndexSlice<'out>, EvalError> {
    let vertex_count = primitive.positions.len();
    let explicit = primitive.indices.as_deref();
    let max = if let Some(indices) = explicit {
        let max = indices.iter().copied().max();
        if max
            .is_some_and(|index| usize::try_from(index).map_or(true, |index| index >= vertex_count))
        {
            return Err(EvalError::InvalidData("index exceeds the vertex count"));
        }
        max.unwrap_or(0)
    } else {
        u32::try_from(vertex_count.saturating_sub(1))
            .map_err(|_| EvalError::Unsupported("implicit index does not fit u32"))?
    };
    let strip = matches!(
        primitive.topology,
        TopologyKind::LineStrip | TopologyKind::TriangleStrip
    );
    if strip && max == u32::MAX {
        return Err(EvalError::Unsupported("strip uses the u32 restart index"));
    }
    let indices = (0..primitive.corner_count()).map(|corner| match explicit {
        Some(values) => values[corner],
        None => corner as u32,
    });
    if max <= u32::from(u16::MAX) - u32::from(strip) {
        replace_indices(narrow, indices.map(|index| index as u16)).map(PackedIndexSlice::U16)
    } else {
        replace_indices(wide, indices).map(PackedIndexSlice::U32)
    }
}

fn replace_indices<T>(
    out: &mut Vec<T>,
    indices: impl ExactSizeIterator<Item = T>,
) -> Result<&[T], EvalError> {
    out.try_reserve_exact(indices.len().saturating_sub(out.len()))?;
    out.clear();
    out.extend(indices);
    Ok(out)
}

/// Packs the selected attributes in vertex and layout order.
///
/// All domain-tagged attributes must be in the `Vertex` domain. Run `UnifyAndJoinVertices` first
/// for corner- or face-domain input. Requested geometry streams must exist and have one value per
/// vertex.
/// Position narrowing uses the standard `f64` to `f32` cast, allowing rounding and underflow to
/// zero. Non-finite values, including positions that overflow to infinity, return an error.
/// Selecting joint or weight fields validates the influence offsets and weights if a stream is
/// present. Joint width is checked for emitted lanes. Palette bounds depend on the mesh instance
/// and require scene validation. See [`PackedIndices::from_primitive`] for index packing.
pub fn pack_primitive(
    primitive: &Primitive,
    layout: &VertexLayout,
) -> Result<PackedMesh, EvalError> {
    let packing = VertexPacking::new(primitive, layout)?;
    let indices = PackedIndices::from_primitive(primitive)?;
    let mut vertices = Vec::new();
    packing.write(&mut vertices)?;
    Ok(PackedMesh::new(
        vertices,
        indices,
        packing.stride,
        primitive.positions.len(),
    ))
}

/// Replaces `out` with the vertex bytes that [`pack_primitive`] would produce.
///
/// This operation does not read or validate indices. Use [`pack_indices_into`] separately if
/// needed. With a prebuilt layout and enough output capacity, packing does not allocate.
///
/// # Errors
///
/// Returns the same vertex data errors as [`pack_primitive`], or a reservation error if the
/// buffer cannot grow. On any error `out` is empty and keeps its capacity, which may have grown.
pub fn pack_primitive_into(
    primitive: &Primitive,
    layout: &VertexLayout,
    out: &mut Vec<u8>,
) -> Result<(), EvalError> {
    let result = VertexPacking::new(primitive, layout).and_then(|packing| packing.write(out));
    if result.is_err() {
        out.clear();
    }
    result
}

/// Packs evaluated world-frame positions and directions with the source's unchanged attributes.
///
/// Reverses each triangle's indices for reflected placements. A reflected triangle strip,
/// fan, or polygon must first be triangulated.
pub fn pack_evaluated_primitive(
    source: &Primitive,
    evaluated: &crate::EvaluatedPrimitive,
    layout: &VertexLayout,
) -> Result<PackedMesh, EvalError> {
    let packing = VertexPacking::evaluated(source, evaluated, layout)?;
    let mut indices = PackedIndices::from_primitive(source)?;
    if evaluated.reflected_placement {
        match source.topology {
            TopologyKind::Triangles => match &mut indices {
                PackedIndices::U16(rows) => reverse_triangles(rows)?,
                PackedIndices::U32(rows) => reverse_triangles(rows)?,
            },
            TopologyKind::TriangleStrip | TopologyKind::TriangleFan | TopologyKind::Polygons => {
                return Err(EvalError::Unsupported(
                    "triangulate reflected surfaces before packing",
                ));
            }
            _ => {}
        }
    }
    let mut vertices = Vec::new();
    packing.write(&mut vertices)?;
    Ok(PackedMesh::new(
        vertices,
        indices,
        packing.stride,
        evaluated.positions.len(),
    ))
}

/// Replaces `out` with packed evaluated vertex bytes while retaining its capacity.
///
/// Index buffers are independent of vertex packing. See [`pack_evaluated_primitive`] for
/// reflected winding. The output is empty on error.
pub fn pack_evaluated_primitive_into(
    source: &Primitive,
    evaluated: &crate::EvaluatedPrimitive,
    layout: &VertexLayout,
    out: &mut Vec<u8>,
) -> Result<(), EvalError> {
    let result =
        VertexPacking::evaluated(source, evaluated, layout).and_then(|packing| packing.write(out));
    if result.is_err() {
        out.clear();
    }
    result
}

fn reverse_triangles<T>(indices: &mut [T]) -> Result<(), EvalError> {
    let (triangles, remainder) = indices.as_chunks_mut::<3>();
    if !remainder.is_empty() {
        return Err(EvalError::InvalidData("incomplete triangle index list"));
    }
    for triangle in triangles {
        triangle.swap(1, 2);
    }
    Ok(())
}

struct VertexPacking<'a> {
    primitive: &'a Primitive,
    evaluated: Option<&'a crate::EvaluatedPrimitive>,
    layout: &'a VertexLayout,
    influences: Option<&'a InfluenceRows>,
    stride: usize,
    byte_count: usize,
}

impl<'a> VertexPacking<'a> {
    fn new(primitive: &'a Primitive, layout: &'a VertexLayout) -> Result<Self, EvalError> {
        Self::prepare(primitive, None, layout)
    }

    fn evaluated(
        primitive: &'a Primitive,
        evaluated: &'a crate::EvaluatedPrimitive,
        layout: &'a VertexLayout,
    ) -> Result<Self, EvalError> {
        if primitive.positions.len() != evaluated.positions.len() {
            return Err(EvalError::InvalidData(
                "evaluated position count does not match the primitive",
            ));
        }
        Self::prepare(primitive, Some(evaluated), layout)
    }

    fn prepare(
        primitive: &'a Primitive,
        evaluated: Option<&'a crate::EvaluatedPrimitive>,
        layout: &'a VertexLayout,
    ) -> Result<Self, EvalError> {
        if !primitive.is_vertex_domain() {
            return Err(EvalError::Unsupported(
                "run UnifyAndJoinVertices before packing corner- or face-domain attributes",
            ));
        }

        let vertex_count = primitive.positions.len();
        let stride = layout.stride()?;
        let byte_count = buffer_size(vertex_count, stride)?;
        let mut skinning = false;
        for &spec in &layout.attributes {
            skinning |= Attribute::resolve(spec, primitive, evaluated)?.is_skinning();
        }
        let influences = primitive.influences.as_ref().filter(|_| skinning);
        if let Some(rows) = influences {
            validate_influences(rows, vertex_count)?;
        }
        Ok(Self {
            primitive,
            evaluated,
            layout,
            influences,
            stride,
            byte_count,
        })
    }

    fn write(&self, out: &mut Vec<u8>) -> Result<(), EvalError> {
        out.try_reserve_exact(self.byte_count.saturating_sub(out.len()))?;
        out.resize(self.byte_count, 0);

        let mut offset = 0;
        for &spec in &self.layout.attributes {
            let attribute = Attribute::resolve(spec, self.primitive, self.evaluated)?;
            let influences = self.influences.filter(|_| attribute.is_skinning());
            let end = offset + spec.byte_size();
            for (vertex, record) in out.chunks_exact_mut(self.stride).enumerate() {
                let row = match influences {
                    Some(rows) => rows
                        .row(vertex)
                        .ok_or(EvalError::InvalidData("invalid skin influence row"))?,
                    None => Default::default(),
                };
                attribute.write(vertex, row, &mut record[offset..end])?;
            }
            offset = end;
        }
        Ok(())
    }
}

enum Attribute<'a> {
    Position(&'a Positions),
    EvaluatedPosition(&'a [[f32; 3]]),
    Normal(&'a [[f32; 3]]),
    Tangent(&'a [[f32; 4]]),
    Texcoord(&'a [[f32; 2]]),
    Color(&'a [[f32; 4]]),
    ColorUnorm8(&'a [[f32; 4]]),
    JointsU16(u32),
    JointsU8(u32),
    WeightsF32(u32),
    WeightsUnorm8(u32),
}

impl<'a> Attribute<'a> {
    fn resolve(
        spec: VertexAttributeSpec,
        primitive: &'a Primitive,
        evaluated: Option<&'a crate::EvaluatedPrimitive>,
    ) -> Result<Self, EvalError> {
        let count = primitive.positions.len();
        Ok(match spec {
            VertexAttributeSpec::PositionF32 => evaluated
                .map_or(Self::Position(&primitive.positions), |mesh| {
                    Self::EvaluatedPosition(&mesh.positions)
                }),
            VertexAttributeSpec::NormalF32 => Self::Normal(vertex_values(
                evaluated.map_or_else(
                    || {
                        primitive
                            .normals
                            .as_ref()
                            .map(|normal| normal.values.as_slice())
                    },
                    crate::EvaluatedPrimitive::normals,
                ),
                count,
                "missing or mis-sized vertex normals",
            )?),
            VertexAttributeSpec::TangentF32 => Self::Tangent(vertex_values(
                evaluated.map_or_else(
                    || {
                        primitive
                            .tangents
                            .as_ref()
                            .map(|tangent| tangent.values.as_slice())
                    },
                    crate::EvaluatedPrimitive::tangents,
                ),
                count,
                "missing or mis-sized vertex tangents",
            )?),
            VertexAttributeSpec::TexcoordF32(set) => {
                let channel = primitive
                    .texcoord(set)
                    .ok_or(EvalError::InvalidData("missing texture coordinate set"))?;
                let TexcoordValues::Vec2(values) = &channel.values else {
                    return Err(EvalError::Unsupported(
                        "TexcoordF32 requires two-component texture coordinates",
                    ));
                };
                Self::Texcoord(vertex_values(
                    Some(values),
                    count,
                    "mis-sized vertex texture coordinates",
                )?)
            }
            VertexAttributeSpec::ColorF32(set) | VertexAttributeSpec::ColorUnorm8(set) => {
                let values = vertex_values(
                    primitive
                        .colors
                        .get(set as usize)
                        .map(|color| color.values.as_slice()),
                    count,
                    "missing or mis-sized vertex color set",
                )?;
                if matches!(spec, VertexAttributeSpec::ColorF32(_)) {
                    Self::Color(values)
                } else {
                    Self::ColorUnorm8(values)
                }
            }
            VertexAttributeSpec::JointsU16(set) => Self::JointsU16(set),
            VertexAttributeSpec::JointsU8(set) => Self::JointsU8(set),
            VertexAttributeSpec::WeightsF32(set) => Self::WeightsF32(set),
            VertexAttributeSpec::WeightsUnorm8(set) => Self::WeightsUnorm8(set),
        })
    }

    fn is_skinning(&self) -> bool {
        matches!(
            self,
            Self::JointsU16(_) | Self::JointsU8(_) | Self::WeightsF32(_) | Self::WeightsUnorm8(_)
        )
    }

    fn write(
        &self,
        vertex: usize,
        (joints, weights): (&[u32], &[f32]),
        out: &mut [u8],
    ) -> Result<(), EvalError> {
        match *self {
            Self::Position(positions) => write_f32(out, &positions.get_f32(vertex), "position"),
            Self::EvaluatedPosition(positions) => write_f32(out, &positions[vertex], "position"),
            Self::Normal(values) => write_f32(out, &values[vertex], "normal"),
            Self::Tangent(values) => write_f32(out, &values[vertex], "tangent"),
            Self::Texcoord(values) => write_f32(out, &values[vertex], "texture coordinate"),
            Self::Color(values) => write_f32(out, &values[vertex], "color"),
            Self::ColorUnorm8(values) => write_unorm8(out, values[vertex], "color"),
            Self::JointsU16(set) => {
                for (lane, joint) in out
                    .as_chunks_mut::<{ size_of::<u16>() }>()
                    .0
                    .iter_mut()
                    .zip(influence_set(joints, set))
                {
                    let joint = u16::try_from(joint)
                        .map_err(|_| EvalError::InvalidData("joint index does not fit u16"))?;
                    lane.copy_from_slice(&joint.to_le_bytes());
                }
                Ok(())
            }
            Self::JointsU8(set) => {
                for (lane, joint) in out.iter_mut().zip(influence_set(joints, set)) {
                    *lane = u8::try_from(joint)
                        .map_err(|_| EvalError::InvalidData("joint index does not fit u8"))?;
                }
                Ok(())
            }
            Self::WeightsF32(set) => write_f32(out, &influence_set(weights, set), "skin weight"),
            Self::WeightsUnorm8(set) => {
                write_unorm8(out, influence_set(weights, set), "skin weight")
            }
        }
    }
}

fn buffer_size(count: usize, stride: usize) -> Result<usize, EvalError> {
    count
        .checked_mul(stride)
        .ok_or(EvalError::InvalidData("packed buffer size overflows usize"))
}

fn vertex_values<'a, T>(
    values: Option<&'a [T]>,
    count: usize,
    message: &'static str,
) -> Result<&'a [T], EvalError> {
    values
        .filter(|values| values.len() == count)
        .ok_or(EvalError::InvalidData(message))
}

fn validate_influences(rows: &InfluenceRows, vertex_count: usize) -> Result<(), EvalError> {
    if vertex_count.checked_add(1) != Some(rows.offsets.len())
        || rows.offsets.first() != Some(&0)
        || rows
            .offsets
            .last()
            .and_then(|&end| usize::try_from(end).ok())
            != Some(rows.joints.len())
        || rows.joints.len() != rows.weights.len()
        || rows.offsets.windows(2).any(|pair| pair[0] > pair[1])
    {
        return Err(EvalError::InvalidData("invalid skin influence rows"));
    }
    for &weight in &rows.weights {
        if !weight.is_finite() {
            return Err(EvalError::NonFinite("skin weight"));
        }
        if weight < 0.0 {
            return Err(EvalError::InvalidData("negative skin weight"));
        }
    }
    Ok(())
}

fn influence_set<T: Copy + Default>(row: &[T], set: u32) -> [T; 4] {
    let mut lanes = [T::default(); 4];
    let values = usize::try_from(set)
        .ok()
        .and_then(|set| row.chunks(4).nth(set))
        .unwrap_or_default();
    lanes[..values.len()].copy_from_slice(values);
    lanes
}

fn write_f32(out: &mut [u8], values: &[f32], name: &'static str) -> Result<(), EvalError> {
    for (lane, value) in out
        .as_chunks_mut::<{ size_of::<f32>() }>()
        .0
        .iter_mut()
        .zip(values)
    {
        if !value.is_finite() {
            return Err(EvalError::NonFinite(name));
        }
        lane.copy_from_slice(&value.to_le_bytes());
    }
    Ok(())
}

fn write_unorm8(out: &mut [u8], values: [f32; 4], name: &'static str) -> Result<(), EvalError> {
    for (lane, value) in out.iter_mut().zip(values) {
        if !value.is_finite() {
            return Err(EvalError::NonFinite(name));
        }
        let scaled = f64::from(value.clamp(0.0, 1.0)) * 255.0;
        *lane = scaled.round() as u8;
    }
    Ok(())
}
