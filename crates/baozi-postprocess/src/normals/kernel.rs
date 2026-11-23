//! Allocation-free TriangleList normals. This sidecar is not a Scene operation.

use baozi_core::{AttributeData, AttributeDomain, AttributeRef};

use crate::GeometryNumericIssue;
use crate::precision::{self, AreaAccumulator3, Estimate3, ExactF32Area, Pow2Scale};

#[path = "direct.rs"]
pub(super) mod direct;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Flat,
    /// Smooth by vertex identity and Face group, weighted by triangle area.
    Smooth,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum VertexIds<'a> {
    Indexed(&'a [u32]),
    /// Every position is a distinct corner/vertex, even at coincident coordinates.
    NonIndexed,
}

/// Closed normal-work vocabulary. Numeric loops admit bounded chunks, never individual scalars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    PositionMagnitude {
        sparse: bool,
    },
    StoredPositionMagnitude,
    PrimitiveScale,
    FaceEvaluate {
        sparse: bool,
        wide: bool,
        emit: bool,
    },
    SharedFaceEvaluate {
        sparse: bool,
        wide: bool,
    },
    SharedVertexBounds,
    SharedVertexMembership,
    SharedFaceKey,
    SharedCornerScan,
    SharedComponentScan {
        root_steps: u8,
    },
    SharedComponentRoot {
        root_steps: u8,
    },
    DirectFaceAccumulate {
        sparse: bool,
        wide: bool,
    },
    DirectVertexFinish,
    ExactSmoothRead,
    ExactSmoothFace,
    ExactSmoothFinish,
    VertexExpand,
    BucketStart,
    SharedBucketStart,
    SmoothCandidate,
    SharedSmoothCandidate,
    BucketFinish,
    OutputElement,
    SharedOutputElement,
    OrientElement,
    ScratchChunk,
    UniformGroupChunk,
    CursorResetChunk,
    HistogramChunk,
    PrefixChunk,
    ScatterChunk,
    OrderInitChunk,
    BucketOrderScan,
    BucketInsertChunk,
    HeapStep,
    SharedHeapStep,
    HeapExtract,
}

impl Action {
    pub(crate) const fn control_cost(self) -> u16 {
        self.element_cost() * self.chunk_len() as u16
    }

    /// Every chunk stays within the existing fixed-cost cancellation frontier.
    pub(crate) const fn chunk_len(self) -> usize {
        match self {
            Self::PositionMagnitude { .. }
            | Self::StoredPositionMagnitude
            | Self::FaceEvaluate { .. }
            | Self::DirectFaceAccumulate { .. }
            | Self::SharedFaceEvaluate { .. }
            | Self::SharedVertexBounds
            | Self::SharedVertexMembership
            | Self::SharedFaceKey
            | Self::SharedCornerScan
            | Self::SharedComponentScan { .. }
            | Self::DirectVertexFinish
            | Self::VertexExpand
            | Self::BucketOrderScan
            | Self::BucketInsertChunk
            | Self::SmoothCandidate
            | Self::SharedSmoothCandidate
            | Self::OutputElement
            | Self::SharedOutputElement
            | Self::OrientElement => {
                let count = baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS
                    / self.element_cost() as usize;
                if count < 64 { count } else { 64 }
            }
            _ => 1,
        }
    }

    const fn element_cost(self) -> u16 {
        // Face: IDs1 + three fixed compare-swaps + tuples3 + cross1; sparse adds3*33,
        // wide adds9 scales and1 unit check; narrow emission adds1 unit.
        // Every face stores one cross for grouping or publishes one Face row.
        // Candidate: membership1 + stored face-cross1 + one three-axis accumulation.
        // Copy scans reserve their literal32-row maximum even on a shorter tail.
        match self {
            Self::PositionMagnitude { sparse } => {
                if sparse {
                    35
                } else {
                    2
                }
            }
            Self::StoredPositionMagnitude => 4,
            Self::FaceEvaluate { sparse, wide, emit } => {
                8 + if sparse { 99 } else { 0 }
                    + if wide { 9 } else { 0 }
                    + if wide || emit { 1 } else { 0 }
                    + 1
            }
            Self::SharedFaceEvaluate { sparse, wide } => {
                Self::FaceEvaluate {
                    sparse,
                    wide,
                    emit: false,
                }
                .element_cost()
                    + 16
            }
            Self::SharedVertexBounds => 4,
            // Source ID, range checks, bit address, and one byte update or test.
            Self::SharedVertexMembership => 10,
            Self::SharedFaceKey | Self::SharedCornerScan => 12,
            Self::SharedComponentScan { root_steps } => {
                Self::SharedCornerScan.element_cost() + 2 * root_steps as u16 + 12
            }
            Self::SharedComponentRoot { root_steps } => root_steps as u16 + 4,
            Self::DirectFaceAccumulate { sparse, wide } => {
                9 + if sparse { 99 } else { 0 } + if wide { 10 } else { 0 } + 18
            }
            Self::DirectVertexFinish => 5,
            // A replay read can visit three sparse rows with at most 33 comparisons each.
            Self::ExactSmoothRead => 103,
            // Each of the 18 products can update up to ten limbs.
            Self::ExactSmoothFace => 198,
            // Three axes can each negate, locate and round a ten-limb magnitude.
            Self::ExactSmoothFinish => 96,
            Self::VertexExpand => 3,
            Self::SmoothCandidate => 3,
            Self::SharedBucketStart => 8,
            Self::SharedSmoothCandidate => 7,
            Self::SharedOutputElement => 9,
            Self::ScratchChunk
            | Self::UniformGroupChunk
            | Self::CursorResetChunk
            | Self::HistogramChunk
            | Self::PrefixChunk
            | Self::ScatterChunk
            | Self::OrderInitChunk => 32,
            // Visit the vertex end and compare adjacent corners by their full smoothing keys.
            Self::BucketOrderScan => 16,
            // Compare adjacent smoothing keys and swap the corners when inserting the tail.
            Self::BucketInsertChunk => 20,
            Self::HeapStep => 3,
            Self::SharedHeapStep => 16,
            Self::PrimitiveScale
            | Self::BucketStart
            | Self::BucketFinish
            | Self::OutputElement
            | Self::OrientElement
            | Self::HeapExtract => 1,
        }
    }
}

/// One bounded semantic operation, with a separate conservative control-cost bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkEvent {
    Begin(Action),
    Complete,
    Checkpoint,
}

pub(super) fn run_action<E, T>(
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
    kind: Action,
    action: impl FnOnce() -> Result<T, Error<E>>,
) -> Result<T, Error<E>> {
    control(WorkEvent::Begin(kind)).map_err(Error::Control)?;
    let result = action();
    // One normally returned invocation completed, including a semantic error, never on unwind.
    control(WorkEvent::Complete).map_err(Error::Control)?;
    result
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Input<'a, P = &'a [[f32; 3]]> {
    pub positions: P,
    pub vertex_ids: VertexIds<'a>,
    /// One value per face. None smooths all shared identities; zero is hard per face.
    pub smoothing_groups: Option<&'a [u32]>,
}

impl<P: PositionSource> Input<'_, P> {
    pub(crate) fn needs_grouping(self, mode: Mode) -> bool {
        mode == Mode::Smooth
            && matches!(self.vertex_ids, VertexIds::Indexed(_))
            && self.corner_count() > 3
    }

    /// Bounds optional vertex scratch by the existing corner-order workspace.
    pub(crate) fn vertex_cursor_count(self, mode: Mode) -> usize {
        let corners = self.corner_count();
        let vertices = self.positions.len();
        if self.needs_grouping(mode) && corners != 0 && vertices <= corners {
            vertices
        } else {
            0
        }
    }

    fn corner_count(self) -> usize {
        match self.vertex_ids {
            VertexIds::Indexed(ids) => ids.len(),
            VertexIds::NonIndexed => self.positions.len(),
        }
    }

    pub(super) fn vertex(self, corner: usize) -> usize {
        match self.vertex_ids {
            VertexIds::Indexed(ids) => ids[corner] as usize,
            VertexIds::NonIndexed => corner,
        }
    }

    fn face_vertices(self, face: usize) -> [usize; 3] {
        let first = 3 * face;
        [
            self.vertex(first),
            self.vertex(first + 1),
            self.vertex(first + 2),
        ]
    }
}

/// A fixed, structurally valid three-lane logical Position domain of finite scalars.
///
/// Every row in `0..len()`, including unused rows and implicit sparse defaults, must be finite.
/// Tuple storage and sparse indices/defaults must match that logical domain. Width and layout
/// queries must describe the backing storage so the admitted chunk costs remain valid.
/// Length, width, sparse layout and values stay fixed throughout generation. When `is_f64()`
/// is false, `read()` must return exact F32-to-F64 widenings; arbitrary finite F64 values do
/// not satisfy the narrow determinant contract. Reads are pure with respect to the source,
/// bounded by the validated u32 sparse domain, and never emit work events.
///
/// Production bindings borrow immutable Scene payloads retaining Core's FiniteScalarPool
/// qualification for dense, sparse explicit and default scalars.
/// Private test slices and instrumented wrappers must obey the same finite and width contract.
pub(crate) trait PositionSource: Copy {
    fn len(&self) -> usize;
    fn is_f64(&self) -> bool;
    fn is_sparse(&self) -> bool;
    fn read<E>(&self, vertex: usize) -> Result<[f64; 3], Error<E>>;

    /// Collects the full logical-domain absolute maximum, starting at zero.
    /// The source admits its own bounded chunks outside any caller action.
    fn maximum_magnitude<E>(
        self,
        control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
    ) -> Result<f64, Error<E>> {
        logical_maximum_magnitude(self, control)
    }
}

impl PositionSource for &[[f32; 3]] {
    fn len(&self) -> usize {
        <[[f32; 3]]>::len(self)
    }
    fn is_f64(&self) -> bool {
        false
    }
    fn is_sparse(&self) -> bool {
        false
    }
    fn read<E>(&self, vertex: usize) -> Result<[f64; 3], Error<E>> {
        self.get(vertex)
            .copied()
            .map(|value| value.map(f64::from))
            .ok_or(Error::InvalidPositionStorage { vertex })
    }
}

#[cfg(test)]
impl PositionSource for &[[f64; 3]] {
    fn len(&self) -> usize {
        <[[f64; 3]]>::len(self)
    }
    fn is_f64(&self) -> bool {
        true
    }
    fn is_sparse(&self) -> bool {
        false
    }
    fn read<E>(&self, vertex: usize) -> Result<[f64; 3], Error<E>> {
        self.get(vertex)
            .copied()
            .ok_or(Error::InvalidPositionStorage { vertex })
    }
}

/// One borrowed payload binding for the complete numerical loop.
#[derive(Clone, Copy)]
pub(crate) struct BoundPositions<'scene> {
    count: usize,
    data: AttributeData<'scene>,
}

impl<'scene> BoundPositions<'scene> {
    /// Binds a three-lane floating Position attribute from an immutable validated Scene.
    pub(crate) fn new(attribute: AttributeRef<'scene>) -> Self {
        Self {
            count: attribute.len(),
            data: attribute.data(),
        }
    }

    pub(crate) fn dense_f32_rows(self) -> Option<&'scene [[f32; 3]]> {
        let AttributeData::DenseF32 { lanes: 3, values } = self.data else {
            return None;
        };
        let (rows, remainder) = values.as_chunks::<3>();
        (remainder.is_empty() && rows.len() == self.count).then_some(rows)
    }
}

impl PositionSource for BoundPositions<'_> {
    fn len(&self) -> usize {
        self.count
    }
    fn is_f64(&self) -> bool {
        matches!(
            self.data,
            AttributeData::DenseF64 { .. } | AttributeData::SparseF64 { .. }
        )
    }
    fn is_sparse(&self) -> bool {
        matches!(
            self.data,
            AttributeData::SparseF32 { .. } | AttributeData::SparseF64 { .. }
        )
    }
    fn read<E>(&self, vertex: usize) -> Result<[f64; 3], Error<E>> {
        read_position_data(self.data, vertex)
    }

    fn maximum_magnitude<E>(
        self,
        control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
    ) -> Result<f64, Error<E>> {
        match self.data {
            AttributeData::SparseF64 {
                lanes: 3,
                indices,
                values,
                default,
                ..
            } => sparse_maximum_magnitude(self.count, indices, values, default, control),
            _ => logical_maximum_magnitude(self, control),
        }
    }
}

fn read_position_data<E>(data: AttributeData<'_>, vertex: usize) -> Result<[f64; 3], Error<E>> {
    let index = match data {
        AttributeData::SparseF32 { indices, .. } | AttributeData::SparseF64 { indices, .. } => {
            sparse_index(indices, vertex)?
        }
        _ => Some(vertex),
    };
    match (data, index) {
        (AttributeData::DenseF32 { lanes: 3, values }, Some(index))
        | (
            AttributeData::SparseF32 {
                lanes: 3, values, ..
            },
            Some(index),
        ) => position_tuple(values, index, vertex),
        (AttributeData::DenseF64 { lanes: 3, values }, Some(index))
        | (
            AttributeData::SparseF64 {
                lanes: 3, values, ..
            },
            Some(index),
        ) => position_tuple(values, index, vertex),
        (
            AttributeData::SparseF32 {
                lanes: 3, default, ..
            },
            None,
        ) => position_tuple(default, 0, vertex),
        (
            AttributeData::SparseF64 {
                lanes: 3, default, ..
            },
            None,
        ) => position_tuple(default, 0, vertex),
        _ => Err(Error::InvalidPositionStorage { vertex }),
    }
}

fn position_tuple<T: Copy + Into<f64>, E>(
    values: &[T],
    index: usize,
    vertex: usize,
) -> Result<[f64; 3], Error<E>> {
    let tuple = index
        .checked_mul(3)
        .and_then(|start| values.get(start..))
        .and_then(|tail| tail.get(..3))
        .ok_or(Error::InvalidPositionStorage { vertex })?;
    Ok([tuple[0].into(), tuple[1].into(), tuple[2].into()])
}

fn sparse_index<E>(indices: &[u32], vertex: usize) -> Result<Option<usize>, Error<E>> {
    let logical = u32::try_from(vertex).map_err(|_| Error::InvalidPositionStorage { vertex })?;
    let (mut low, mut high) = (0, indices.len());
    // Central validation proves unique u32-domain indices. Retain a literal bound even on errors.
    for _ in 0..33 {
        if low == high {
            return Ok(None);
        }
        let middle = low + (high - low) / 2;
        match indices[middle].cmp(&logical) {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
            std::cmp::Ordering::Equal => return Ok(Some(middle)),
        }
    }
    if low == high {
        Ok(None)
    } else {
        Err(Error::InvalidPositionStorage { vertex })
    }
}

pub(crate) enum Output<'a> {
    F32(&'a mut [[f32; 3]]),
    F64(&'a mut [[f64; 3]]),
}

impl Output<'_> {
    fn len(&self) -> usize {
        match self {
            Self::F32(values) => values.len(),
            Self::F64(values) => values.len(),
        }
    }

    /// Writes the normalizer's result at the selected width. Core qualifies the completed
    /// buffer before retaining it as a Scene field.
    pub(super) fn write_rows(&mut self, rows: impl IntoIterator<Item = usize>, normal: [f64; 3]) {
        match self {
            Self::F32(values) => {
                let normal = normal.map(|value| {
                    let value = value as f32;
                    if value == 0.0 { 0.0 } else { value }
                });
                for row in rows {
                    values[row] = normal;
                }
            }
            Self::F64(values) => {
                let normal = normal.map(|value| if value == 0.0 { 0.0 } else { value });
                for row in rows {
                    values[row] = normal;
                }
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Workspace<'a> {
    /// Exactly C entries when smoothing needs grouping; otherwise empty.
    pub corner_order: &'a mut [u32],
    /// Optional V count/cursor entries only for grouped Smooth with 0 < C and V <= C.
    /// Scatter leaves one exclusive corner end per vertex. Without this scratch, ordering
    /// uses the general key sort.
    pub vertex_cursors: Option<&'a mut [u32]>,
    /// Exactly C / 3 face crosses and their error bounds when smoothing needs grouping.
    /// Initial contents are ignored.
    pub face_crosses: &'a mut [Estimate3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Buffer {
    Output,
    CornerOrder,
    FaceCrosses,
    VertexCursors,
    VertexAccumulators,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error<E> {
    Control(E),
    CornerCount {
        actual: usize,
    },
    GroupCount {
        expected: usize,
        actual: usize,
    },
    BufferLength {
        buffer: Buffer,
        expected: usize,
        actual: usize,
    },
    InvalidPositionStorage {
        vertex: usize,
    },
    VertexOutOfBounds {
        corner: usize,
        vertex: usize,
        vertex_count: usize,
    },
    DegenerateFace {
        face: usize,
    },
    InvalidFaceCross {
        face: usize,
    },
    InvalidSmoothSum {
        vertex: usize,
        /// None distinguishes absent groups from an explicit group.
        group: Option<u32>,
        /// Lowest original corner index in the failing smoothing bucket.
        corner: usize,
    },
    PositionNumerical {
        vertex: usize,
        component: usize,
        issue: GeometryNumericIssue,
    },
    Numerical {
        face: usize,
        issue: GeometryNumericIssue,
    },
    SmoothNumerical {
        vertex: usize,
        group: Option<u32>,
        corner: usize,
        issue: GeometryNumericIssue,
    },
}

/// Writes finite unit normals into F Face rows or C grouped Smooth Corner rows.
///
/// PositionSource supplies structurally valid, finite, width-faithful logical rows, including
/// unused indexed vertices. No coordinate welding or UV inspection occurs. Only vertex identity
/// and optional Face groups determine smoothing. The input slices are never modified.
/// Output and workspace are provisional on any error. Nonindexed inputs and a single indexed
/// face have no shared smoothing contributions, so they emit one normal per output face.
/// Shared indexed inputs use the grouping workspace; the separate direct adapter handles eligible
/// fully referenced Vertex output. The caller supplies exactly F output slots without grouping,
/// otherwise C output slots.
///
/// Dense F32 work is O(C) for independent faces or vertex buckets with at most one out-of-order
/// tail corner. Other unordered buckets are sorted individually with cursor scratch. Without
/// cursor scratch, grouped Smooth sorts all C corners.
/// F64 collects full-domain magnitudes for a single primitive scale: O(V) for dense positions,
/// O(K + 1) for K explicit sparse rows and one default only when the logical domain uses it.
/// Sparse lookup has at most 33 comparisons per tuple. Grouped Smooth uses C caller-owned u32
/// entries, optional V u32 cursor entries bounded by C, and C / 3 face crosses.
/// Uncertain narrow buckets replay their own corner range with one exact accumulator.
/// Independent faces need only constant stack space beyond the output.
/// Every input-sized loop exposes semantic chunks: <=64 numeric rows or <=32 Copy rows,
/// tightened for sparse reads and face arithmetic to the fixed cancellation frontier.
/// Begin carries a conservative control cost, independently of one ledger action. Complete follows
/// normal return, including semantic error. No action encloses another action or checkpoint;
/// Checkpoint requests a full poll at entry, phase boundaries and successful completion.
/// A callback error stops immediately and is returned unchanged, ahead of an action error
/// if its Complete callback fails. Panics do not emit Complete during unwinding.
#[cfg(test)]
pub(crate) fn generate<E>(
    input: Input<'_>,
    mode: Mode,
    output: &mut [[f32; 3]],
    workspace: Workspace<'_>,
    control: impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<(), Error<E>> {
    generate_into(input, mode, Output::F32(output), workspace, control).map(|_| ())
}

/// Generates from qualified logical positions; source width chooses determinant arithmetic.
pub(crate) fn generate_into<E, P: PositionSource>(
    input: Input<'_, P>,
    mode: Mode,
    mut output: Output<'_>,
    mut workspace: Workspace<'_>,
    mut control: impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<AttributeDomain, Error<E>> {
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    let faces = check_input(input)?;
    let corners = input.corner_count();
    let grouping = input.needs_grouping(mode);
    check_length(
        Buffer::Output,
        if grouping { corners } else { faces },
        output.len(),
    )?;
    check_length(
        Buffer::CornerOrder,
        if grouping { corners } else { 0 },
        workspace.corner_order.len(),
    )?;
    check_length(
        Buffer::FaceCrosses,
        if grouping { faces } else { 0 },
        workspace.face_crosses.len(),
    )?;
    if let Some(cursors) = workspace.vertex_cursors.as_deref() {
        check_length(
            Buffer::VertexCursors,
            input.vertex_cursor_count(mode),
            cursors.len(),
        )?;
    }

    let wide = input.positions.is_f64();
    let scale = primitive_scale(input.positions, &mut control)?;

    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    let face_action = Action::FaceEvaluate {
        sparse: input.positions.is_sparse(),
        wide,
        emit: !grouping,
    };
    for start in (0..faces).step_by(face_action.chunk_len()) {
        run_action(&mut control, face_action, || {
            let end = (faces - start).min(face_action.chunk_len()) + start;
            #[allow(
                clippy::needless_range_loop,
                reason = "Flat evaluates every face without cross slots to iterate"
            )]
            for face in start..end {
                let cross = read_face_cross(input, face, scale, grouping, std::convert::identity)?;
                let face_normal = finish_face(cross, face, wide, !grouping)?;
                if grouping {
                    workspace.face_crosses[face] = cross;
                }
                if let Some(normal) = face_normal {
                    output.write_rows([face], normal);
                }
            }
            Ok(())
        })?;
    }

    if grouping {
        control(WorkEvent::Checkpoint).map_err(Error::Control)?;
        let corner_index = |corner: u32| corner as usize;
        let less = |left, right| {
            let left = corner_index(left);
            let right = corner_index(right);
            (smoothing_key(input, left), left) < (smoothing_key(input, right), right)
        };
        if let Some(cursors) = workspace.vertex_cursors.as_deref_mut()
            && !cursors.is_empty()
        {
            let uniform = uniform_smoothing_groups(input.smoothing_groups, &mut control)?;
            stable_vertex_order(input, workspace.corner_order, cursors, &mut control)?;
            if !uniform {
                sort_vertex_buckets(workspace.corner_order, cursors, less, &mut control)?;
            }
        } else {
            for (chunk_index, chunk) in workspace.corner_order.chunks_mut(32).enumerate() {
                run_action(&mut control, Action::OrderInitChunk, || {
                    for (offset, slot) in chunk.iter_mut().enumerate() {
                        *slot = (chunk_index * 32 + offset) as u32;
                    }
                    Ok(())
                })?;
            }
            heapsort(workspace.corner_order, Action::HeapStep, less, &mut control)?;
        }
        control(WorkEvent::Checkpoint).map_err(Error::Control)?;
        finish_smooth_buckets(
            workspace.corner_order,
            corner_index,
            &mut output,
            |_| wide,
            BucketOutput::Corner,
            |corner| smoothing_key(input, corner),
            |corner| {
                Some((
                    input.vertex(corner),
                    input.smoothing_groups.map(|groups| groups[corner / 3]),
                    corner,
                ))
            },
            |corner| workspace.face_crosses[corner / 3],
            |_, corner| {
                read_unscaled_face(input.positions, input.face_vertices(corner / 3)).map(Some)
            },
            |output, rows, normal| {
                output.write_rows(rows.iter().copied().map(corner_index), normal)
            },
            |_, cause| Err(cause),
            &mut control,
        )?;
    }
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    Ok(if grouping {
        AttributeDomain::Corner
    } else {
        AttributeDomain::Face
    })
}

#[derive(Clone, Copy)]
pub(super) enum BucketOutput {
    Corner,
    Shared,
}

/// Finishes buckets ordered by smoothing identity and then by their original corner order.
/// An absent location skips the bucket. A handled bucket failure can stop the scan early.
#[allow(clippy::too_many_arguments)]
pub(super) fn finish_smooth_buckets<E, K: Eq, T: ?Sized, Row: Copy>(
    order: &[Row],
    corner_index: impl Fn(Row) -> usize,
    context: &mut T,
    wide_at: impl Fn(usize) -> bool,
    output: BucketOutput,
    key_at: impl Fn(usize) -> K,
    location: impl Fn(usize) -> Option<(usize, Option<u32>, usize)>,
    cross_at: impl Fn(usize) -> Estimate3,
    replay_at: impl Fn(&T, usize) -> Result<Option<[[f64; 3]; 3]>, Error<E>>,
    mut write: impl FnMut(&mut T, &[Row], [f64; 3]),
    mut reject: impl FnMut(usize, Error<E>) -> Result<bool, Error<E>>,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<(), Error<E>> {
    let (start_action, candidate_action, output_action) = if matches!(output, BucketOutput::Shared)
    {
        (
            Action::SharedBucketStart,
            Action::SharedSmoothCandidate,
            Action::SharedOutputElement,
        )
    } else {
        (
            Action::BucketStart,
            Action::SmoothCandidate,
            Action::OutputElement,
        )
    };
    let mut start = 0;
    while start < order.len() {
        let (first, key, location, wide) = run_action(control, start_action, || {
            let first = corner_index(order[start]);
            Ok((first, key_at(first), location(first), wide_at(first)))
        })?;
        let mut reject_bucket = |cause| match cause {
            Error::Control(_) => Err(cause),
            _ => reject(first, cause),
        };
        let numeric_error = |issue| {
            let (vertex, group, corner) = location.expect("active bucket has a location");
            Error::SmoothNumerical {
                vertex,
                group,
                corner,
                issue,
            }
        };
        let mut active = location.is_some();
        let mut end = start;
        let mut area = AreaAccumulator3::default();
        while end < order.len() {
            match run_action(control, candidate_action, || {
                let limit = end + (order.len() - end).min(candidate_action.chunk_len());
                while end < limit {
                    let corner = corner_index(order[end]);
                    if key_at(corner) != key {
                        return Ok(false);
                    }
                    end += 1;
                    if !active {
                        continue;
                    }
                    let cross = cross_at(corner);
                    if wide {
                        precision::area_add(&mut area, cross).map_err(numeric_error)?;
                    } else {
                        precision::area_add_f32(&mut area, cross);
                    }
                }
                Ok(true)
            }) {
                Ok(true) => {}
                Ok(false) => break,
                Err(cause) => {
                    if !reject_bucket(cause)? {
                        return Ok(());
                    }
                    active = false;
                }
            }
        }
        if active && let Some((vertex, group, corner)) = location {
            let result = (|| {
                let normal = run_action(control, Action::BucketFinish, || {
                    finish_area(&area, wide, vertex, group, corner)
                })?;
                let normal = if let Some(normal) = normal {
                    normal
                } else {
                    replay_smooth_normal(
                        order[start..end].iter().copied().map(&corner_index),
                        vertex,
                        group,
                        corner,
                        |corner| replay_at(context, corner),
                        control,
                    )?
                };
                for chunk in order[start..end].chunks(output_action.chunk_len()) {
                    run_action(control, output_action, || {
                        write(context, chunk, normal);
                        Ok(())
                    })?;
                }
                Ok(())
            })();
            if let Err(cause) = result
                && !reject_bucket(cause)?
            {
                return Ok(());
            }
        }
        start = end;
    }
    Ok(())
}

fn replay_smooth_normal<E>(
    corners: impl Iterator<Item = usize>,
    vertex: usize,
    group: Option<u32>,
    first_corner: usize,
    read_face: impl Fn(usize) -> Result<Option<[[f64; 3]; 3]>, Error<E>>,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<[f64; 3], Error<E>> {
    let mut exact = ExactF32Area::default();
    for corner in corners {
        let positions = run_action(control, Action::ExactSmoothRead, || read_face(corner))?;
        if let Some(positions) = positions {
            run_action(control, Action::ExactSmoothFace, || {
                exact.add_face(positions);
                Ok(())
            })?;
        }
    }
    run_action(control, Action::ExactSmoothFinish, || {
        unit_exact_source(exact.finish()).ok_or(Error::InvalidSmoothSum {
            vertex,
            group,
            corner: first_corner,
        })
    })
}

pub(super) fn check_input<E>(input: Input<'_, impl PositionSource>) -> Result<usize, Error<E>> {
    let corners = input.corner_count();
    if !corners.is_multiple_of(3) || u32::try_from(corners).is_err() {
        return Err(Error::CornerCount { actual: corners });
    }
    let faces = corners / 3;
    if let Some(groups) = input.smoothing_groups
        && groups.len() != faces
    {
        return Err(Error::GroupCount {
            expected: faces,
            actual: groups.len(),
        });
    }
    Ok(faces)
}

fn primitive_scale<E>(
    positions: impl PositionSource,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<Option<Pow2Scale>, Error<E>> {
    if !positions.is_f64() {
        return Ok(None);
    }
    let maximum = positions.maximum_magnitude(control)?;
    Ok(Some(run_action(control, Action::PrimitiveScale, || {
        Ok(precision::common_scale(maximum))
    })?))
}

fn observe_position_magnitude<E>(
    maximum: &mut f64,
    vertex: usize,
    position: [f64; 3],
) -> Result<(), Error<E>> {
    for (component, value) in position.into_iter().enumerate() {
        precision::observe_magnitude(maximum, value).map_err(|issue| Error::PositionNumerical {
            vertex,
            component,
            issue,
        })?;
    }
    Ok(())
}

fn logical_maximum_magnitude<E>(
    positions: impl PositionSource,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<f64, Error<E>> {
    let mut maximum = 0.0_f64;
    let position_action = Action::PositionMagnitude {
        sparse: positions.is_sparse(),
    };
    for start in (0..positions.len()).step_by(position_action.chunk_len()) {
        run_action(control, position_action, || {
            let end = (positions.len() - start).min(position_action.chunk_len()) + start;
            for vertex in start..end {
                let position = positions.read(vertex)?;
                observe_position_magnitude(&mut maximum, vertex, position)?;
            }
            Ok(())
        })?;
    }
    Ok(maximum)
}

fn sparse_maximum_magnitude<E>(
    logical_count: usize,
    indices: &[u32],
    values: &[f64],
    default: &[f64],
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<f64, Error<E>> {
    let mut maximum = 0.0_f64;
    let mut first_default = 0;
    let stored_count = indices.len() + usize::from(indices.len() < logical_count);
    let action = Action::StoredPositionMagnitude;
    for start in (0..stored_count).step_by(action.chunk_len()) {
        run_action(control, action, || {
            let end = start + (stored_count - start).min(action.chunk_len());
            for row in start..end {
                let (vertex, position) = match indices.get(row) {
                    Some(&index) => {
                        let vertex = index as usize;
                        if vertex == first_default {
                            first_default += 1;
                        }
                        (vertex, position_tuple(values, row, vertex)?)
                    }
                    None => (first_default, position_tuple(default, 0, first_default)?),
                };
                observe_position_magnitude(&mut maximum, vertex, position)?;
            }
            Ok(())
        })?;
    }
    Ok(maximum)
}

/// Keeps the width-dependent numeric validation shared by every normal face evaluation.
pub(super) fn finish_face<E>(
    cross: Estimate3,
    face: usize,
    wide: bool,
    emit: bool,
) -> Result<Option<[f64; 3]>, Error<E>> {
    let wide_normal = if wide {
        Some(
            precision::unit_estimate(cross)
                .map_err(|issue| Error::Numerical { face, issue })?
                .value,
        )
    } else {
        None
    };
    if emit {
        let normal = match wide_normal {
            Some(normal) => normal,
            None => unit_exact_source(cross.value).ok_or(Error::InvalidFaceCross { face })?,
        };
        Ok(Some(normal))
    } else {
        Ok(None)
    }
}

fn check_length<E>(buffer: Buffer, expected: usize, actual: usize) -> Result<(), Error<E>> {
    if actual != expected {
        return Err(Error::BufferLength {
            buffer,
            expected,
            actual,
        });
    }
    Ok(())
}

#[cfg(test)]
fn face_cross<E>(input: Input<'_>, face: usize) -> Result<[f64; 3], Error<E>> {
    read_face_cross(input, face, None, false, std::convert::identity).map(|cross| cross.value)
}

/// Replays three validated narrow Position rows in their original face order.
pub(super) fn read_unscaled_face<E>(
    positions: impl PositionSource,
    [a, b, c]: [usize; 3],
) -> Result<[[f64; 3]; 3], Error<E>> {
    Ok([positions.read(a)?, positions.read(b)?, positions.read(c)?])
}

pub(super) fn read_face_cross<E, P: PositionSource, K: Ord>(
    input: Input<'_, P>,
    face: usize,
    scale: Option<Pow2Scale>,
    estimate_f32: bool,
    wide_key: impl Fn(usize) -> K,
) -> Result<Estimate3, Error<E>> {
    let mut vertices = input.face_vertices(face);
    for (offset, &vertex) in vertices.iter().enumerate() {
        if vertex >= input.positions.len() {
            return Err(Error::VertexOutOfBounds {
                corner: 3 * face + offset,
                vertex,
                vertex_count: input.positions.len(),
            });
        }
    }
    // Keep the wide path's identity order for exact scaling and bounded cross evaluation.
    let reversed = scale.is_some()
        && sort_triangle(&mut vertices, |&left, &right| {
            wide_key(left) > wide_key(right)
        });
    let mut positions = [[0.0; 3]; 3];
    for (row, vertex) in positions.iter_mut().zip(vertices) {
        *row = input.positions.read(vertex)?;
        if let Some(scale) = scale {
            for (component, value) in row.iter_mut().enumerate() {
                *value = precision::scale_exact(*value, scale).map_err(|issue| {
                    Error::PositionNumerical {
                        vertex,
                        component,
                        issue,
                    }
                })?;
            }
        }
    }
    let mut cross = if scale.is_some() {
        precision::face_cross_f64(positions).map_err(|issue| Error::Numerical { face, issue })?
    } else {
        let cross = if estimate_f32 {
            precision::face_cross_f32(positions)
        } else {
            let [a, b, c] = positions;
            Estimate3 {
                value: [
                    determinant(a, b, c, 1, 2),
                    determinant(a, b, c, 2, 0),
                    determinant(a, b, c, 0, 1),
                ],
                abs_error: [0.0; 3],
            }
        };
        if cross.value == [0.0; 3] {
            return Err(Error::DegenerateFace { face });
        }
        cross
    };
    if reversed {
        cross.value = cross.value.map(|value| -value);
    }
    Ok(cross)
}

fn sort_triangle<T>(rows: &mut [T; 3], out_of_order: impl Fn(&T, &T) -> bool) -> bool {
    let mut reversed = false;
    for (left, right) in [(0, 1), (1, 2), (0, 1)] {
        if out_of_order(&rows[left], &rows[right]) {
            rows.swap(left, right);
            reversed = !reversed;
        }
    }
    reversed
}

fn determinant(a: [f64; 3], b: [f64; 3], c: [f64; 3], i: usize, j: usize) -> f64 {
    precision::orient2_f32([a[i], b[i], c[i]], [a[j], b[j], c[j]])
}

#[cfg(test)]
fn unit(vector: [f64; 3]) -> Option<[f32; 3]> {
    unit_exact_source(vector).map(|normal| normal.map(|value| value as f32))
}

fn unit_exact_source(vector: [f64; 3]) -> Option<[f64; 3]> {
    if vector.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let scale = vector[0].abs().max(vector[1].abs()).max(vector[2].abs());
    if scale == 0.0 {
        return None;
    }
    let scaled = vector.map(|value| value / scale);
    let length = (scaled[0] * scaled[0] + scaled[1] * scaled[1] + scaled[2] * scaled[2]).sqrt();
    Some(scaled.map(|value| value / length))
}

fn narrow_needs_replay(estimate: Estimate3) -> bool {
    // Replay when the direction exceeds its binary64 budget or a component can cross zero.
    let direction_limit = precision::max_abs3(estimate.value) * (32.0 * f64::EPSILON);
    estimate
        .abs_error
        .into_iter()
        .zip(estimate.value)
        .any(|(error, value)| error != 0.0 && error >= direction_limit.min(value.abs()))
}

fn finish_area<E>(
    area: &AreaAccumulator3,
    wide: bool,
    vertex: usize,
    group: Option<u32>,
    corner: usize,
) -> Result<Option<[f64; 3]>, Error<E>> {
    let numeric_error = |issue| Error::SmoothNumerical {
        vertex,
        group,
        corner,
        issue,
    };
    let estimate = precision::area_finish(area).map_err(numeric_error)?;
    if wide {
        return precision::unit_estimate(estimate)
            .map(|unit| Some(unit.value))
            .map_err(|issue| match issue {
                GeometryNumericIssue::ZeroVector => {
                    numeric_error(GeometryNumericIssue::UncertainDirection)
                }
                _ => numeric_error(issue),
            });
    }
    if narrow_needs_replay(estimate) {
        return Ok(None);
    }
    unit_exact_source(estimate.value)
        .map(Some)
        .ok_or(Error::InvalidSmoothSum {
            vertex,
            group,
            corner,
        })
}

fn smoothing_key(input: Input<'_, impl PositionSource>, corner: usize) -> (usize, u32, usize) {
    let face = corner / 3;
    let group = input.smoothing_groups.map_or(1, |groups| groups[face]);
    (
        input.vertex(corner),
        group,
        if group == 0 { face } else { 0 },
    )
}

fn uniform_smoothing_groups<E>(
    groups: Option<&[u32]>,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<bool, Error<E>> {
    let Some(groups) = groups else {
        return Ok(true);
    };
    let mut first = None;
    for chunk in groups.chunks(32) {
        if !run_action(control, Action::UniformGroupChunk, || {
            for &group in chunk {
                if group == 0 || group != *first.get_or_insert(group) {
                    return Ok(false);
                }
            }
            Ok(true)
        })? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Groups corners in vertex order. Each cursor ends at its bucket's exclusive upper bound.
fn stable_vertex_order<E>(
    input: Input<'_, impl PositionSource>,
    order: &mut [u32],
    cursors: &mut [u32],
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<(), Error<E>> {
    for chunk in cursors.chunks_mut(32) {
        run_action(control, Action::CursorResetChunk, || {
            chunk.fill(0);
            Ok(())
        })?;
    }
    for start in (0..order.len()).step_by(32) {
        let count = (order.len() - start).min(32);
        run_action(control, Action::HistogramChunk, || {
            for corner in start..start + count {
                cursors[input.vertex(corner)] += 1;
            }
            Ok(())
        })?;
    }
    // The checked corner count bounds every histogram count and exclusive end.
    let mut next = 0_u32;
    for chunk in cursors.chunks_mut(32) {
        run_action(control, Action::PrefixChunk, || {
            for slot in chunk {
                let count = *slot;
                *slot = next;
                next += count;
            }
            Ok(())
        })?;
    }
    // All IDs were checked by face validation. Ascending scatter preserves the corner tie-break.
    for start in (0..order.len()).step_by(32) {
        let count = (order.len() - start).min(32);
        run_action(control, Action::ScatterChunk, || {
            for corner in start..start + count {
                let vertex = input.vertex(corner);
                let destination = cursors[vertex];
                order[destination as usize] = corner as u32;
                cursors[vertex] = destination + 1;
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn sort_vertex_buckets<E>(
    order: &mut [u32],
    vertex_ends: &[u32],
    less: impl Fn(u32, u32) -> bool,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<(), Error<E>> {
    let action = Action::BucketOrderScan;
    let mut start = 0;
    for vertex_end in vertex_ends {
        let mut next = start;
        loop {
            // Visit empty buckets under the same admission as occupied ones.
            let (end, limit, inversion) = run_action(control, action, || {
                let end = *vertex_end as usize;
                let limit = next + (end - next).min(action.chunk_len());
                let inversion =
                    (next.max(start + 1)..limit).find(|&row| less(order[row], order[row - 1]));
                Ok((end, limit, inversion))
            })?;
            if let Some(row) = inversion {
                let bucket = &mut order[start..end];
                if row == end - 1 && bucket.len() > action.chunk_len() {
                    // The first inversion is at the tail, so the prefix is already sorted.
                    insert_bucket_tail(bucket, &less, control)?;
                } else {
                    heapsort(bucket, Action::HeapStep, &less, control)?;
                }
            } else if limit < end {
                next = limit;
                continue;
            }
            start = end;
            break;
        }
    }
    Ok(())
}

fn insert_bucket_tail<E>(
    order: &mut [u32],
    less: &impl Fn(u32, u32) -> bool,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<(), Error<E>> {
    let action = Action::BucketInsertChunk;
    let mut tail = order.len() - 1;
    while tail > 0 {
        let start = tail.saturating_sub(action.chunk_len());
        let inserted = run_action(control, action, || {
            for previous in (start..tail).rev() {
                if !less(order[previous + 1], order[previous]) {
                    return Ok(true);
                }
                order.swap(previous, previous + 1);
            }
            Ok(false)
        })?;
        if inserted {
            break;
        }
        tail = start;
    }
    Ok(())
}

// Callers break ties by original corner order for deterministic accumulation.
pub(super) fn heapsort<E, T: Copy>(
    order: &mut [T],
    step_action: Action,
    less: impl Fn(T, T) -> bool,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<(), Error<E>> {
    for root in (0..order.len() / 2).rev() {
        sift_down(order, root, order.len(), step_action, &less, control)?;
    }
    for end in (1..order.len()).rev() {
        run_action(control, Action::HeapExtract, || {
            order.swap(0, end);
            Ok(())
        })?;
        sift_down(order, 0, end, step_action, &less, control)?;
    }
    Ok(())
}

fn sift_down<E, T: Copy>(
    order: &mut [T],
    mut root: usize,
    end: usize,
    step_action: Action,
    less: &impl Fn(T, T) -> bool,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<(), Error<E>> {
    // This bound also keeps 2 * root + 1 in range without overflowing.
    while root < end / 2 {
        let next = run_action(control, step_action, || {
            let mut child = 2 * root + 1;
            if child + 1 < end && less(order[child], order[child + 1]) {
                child += 1;
            }
            if !less(order[root], order[child]) {
                return Ok(None);
            }
            order.swap(root, child);
            Ok(Some(child))
        })?;
        let Some(next) = next else {
            break;
        };
        root = next;
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "diagnostics.rs"]
mod diagnostics;

#[cfg(test)]
#[path = "bucket_tests.rs"]
mod bucket_tests;
