#![allow(
    clippy::result_large_err,
    reason = "bounded runtime failures stay inline so allocation and cancellation rejection need no new allocation"
)]

use baozi_core::__scene_integration::integration::SceneTriangleOrigins;
use baozi_core::{AttributeData, AttributeRef};

use crate::operation::runtime::{ActiveRuntime, ScratchVec, run_unit};
use crate::triangulation::{
    CornerScratch, PLANAR_TOLERANCE_F32, PLANAR_TOLERANCE_F64, TriangulationError, WorkEvent,
    triangulate_polygon,
};
use crate::{PostProcessCause, PostProcessDimension, SceneEditCompileError};

const MAX_SPARSE_COMPARISONS: u64 = 33;

pub(crate) struct PolygonInput<'a> {
    positions: AttributeRef<'a>,
    face_sizes: &'a [u32],
    indices: Option<&'a [u32]>,
    triangles: usize,
    max_corners: usize,
}

pub(crate) struct Origins {
    pub(crate) triangles: ScratchVec<[u32; 3]>,
    pub(crate) face_offsets: ScratchVec<u32>,
}

impl Origins {
    pub(crate) fn view(&self) -> SceneTriangleOrigins<'_> {
        SceneTriangleOrigins {
            triangles: self.triangles.values(),
            face_offsets: self.face_offsets.values(),
        }
    }
}

pub(crate) fn projected<'a>(
    positions: AttributeRef<'a>,
    face_sizes: &'a [u32],
    indices: Option<&'a [u32]>,
    operation: &mut ActiveRuntime<'_>,
) -> Result<PolygonInput<'a>, PostProcessCause> {
    let mut triangles = 0_usize;
    let mut max_corners = 0_usize;
    for &size in face_sizes {
        run_unit(operation, || {
            let size = size as usize;
            triangles = triangles
                .checked_add(size.checked_sub(2).ok_or(PostProcessCause::SizeOverflow)?)
                .ok_or(PostProcessCause::SizeOverflow)?;
            max_corners = max_corners.max(size);
            Ok::<_, PostProcessCause>(())
        })??;
    }
    Ok(PolygonInput {
        positions,
        face_sizes,
        indices,
        triangles,
        max_corners,
    })
}

pub(crate) fn build_origins(
    source: PolygonInput<'_>,
    operation: &mut ActiveRuntime<'_>,
) -> Result<Origins, PostProcessCause> {
    let mut triangles = ScratchVec::new(operation, source.triangles)?;
    let prefixes = source
        .face_sizes
        .len()
        .checked_add(1)
        .ok_or(PostProcessCause::SizeOverflow)?;
    let mut face_offsets = ScratchVec::new(operation, prefixes)?;
    let mut positions = ScratchVec::new(operation, source.max_corners)?;
    let mut corners = ScratchVec::new(operation, source.max_corners)?;
    let mut scratch = ScratchVec::new(operation, source.max_corners)?;
    let mut output = ScratchVec::new(operation, source.max_corners - 2)?;
    run_unit(operation, || face_offsets.values_mut().push(0))?;

    let tolerance = match source.positions.data() {
        AttributeData::DenseF32 { .. } | AttributeData::SparseF32 { .. } => PLANAR_TOLERANCE_F32,
        _ => PLANAR_TOLERANCE_F64,
    };
    let mut first_corner = 0_usize;
    for (face, &count) in source.face_sizes.iter().enumerate() {
        let count = count as usize;
        positions.values_mut().clear();
        corners.values_mut().clear();
        scratch.values_mut().clear();
        output.values_mut().clear();
        for local in 0..count {
            let (corner, vertex) = run_unit(operation, || {
                let corner = first_corner
                    .checked_add(local)
                    .ok_or(PostProcessCause::SizeOverflow)?;
                let vertex = match source.indices {
                    Some(indices) => {
                        *indices.get(corner).ok_or(PostProcessCause::Positions)? as usize
                    }
                    None => corner,
                };
                if vertex >= source.positions.len() {
                    return Err(PostProcessCause::Positions);
                }
                Ok::<_, PostProcessCause>((corner, vertex))
            })??;
            let value = read_position(source.positions, vertex, operation)?;
            run_unit(operation, || {
                positions.values_mut().push(value);
                corners.values_mut().push(corner);
                scratch.values_mut().push(CornerScratch::default());
                if local < count - 2 {
                    output.values_mut().push([0; 3]);
                }
                Ok::<_, PostProcessCause>(())
            })??;
        }
        let mut control = |event| match event {
            WorkEvent::Begin => operation.begin_action(1),
            WorkEvent::Complete => operation.complete_action(),
            WorkEvent::Checkpoint => operation.checkpoint(),
        };
        triangulate_polygon(
            positions.values(),
            corners.values(),
            tolerance,
            scratch.values_mut(),
            output.values_mut(),
            &mut control,
        )
        .map_err(|cause| polygon_cause(face as u32, cause))?;
        for triple in output.values() {
            run_unit(operation, || {
                let mut checked = [0; 3];
                for lane in 0..3 {
                    checked[lane] =
                        u32::try_from(triple[lane]).map_err(|_| PostProcessCause::SizeOverflow)?;
                }
                triangles.values_mut().push(checked);
                Ok::<_, PostProcessCause>(())
            })??;
        }
        run_unit(operation, || {
            let end = u32::try_from(triangles.values().len())
                .map_err(|_| PostProcessCause::SizeOverflow)?;
            face_offsets.values_mut().push(end);
            first_corner = first_corner
                .checked_add(count)
                .ok_or(PostProcessCause::SizeOverflow)?;
            Ok::<_, PostProcessCause>(())
        })??;
    }
    operation.checkpoint()?;
    Ok(Origins {
        triangles,
        face_offsets,
    })
}

fn read_position(
    attribute: AttributeRef<'_>,
    vertex: usize,
    operation: &mut ActiveRuntime<'_>,
) -> Result<[f64; 3], PostProcessCause> {
    let data = attribute.data();
    let index = match data {
        AttributeData::SparseF32 { indices, .. } | AttributeData::SparseF64 { indices, .. } => {
            sparse_index(indices, vertex, operation)?
        }
        _ => Some(vertex),
    };
    run_unit(operation, || match (data, index) {
        (AttributeData::DenseF32 { lanes: 3, values }, Some(index))
        | (
            AttributeData::SparseF32 {
                lanes: 3, values, ..
            },
            Some(index),
        ) => position_tuple(values, index),
        (AttributeData::DenseF64 { lanes: 3, values }, Some(index))
        | (
            AttributeData::SparseF64 {
                lanes: 3, values, ..
            },
            Some(index),
        ) => position_tuple(values, index),
        (
            AttributeData::SparseF32 {
                lanes: 3, default, ..
            },
            None,
        ) => position_tuple(default, 0),
        (
            AttributeData::SparseF64 {
                lanes: 3, default, ..
            },
            None,
        ) => position_tuple(default, 0),
        _ => Err(PostProcessCause::Positions),
    })?
}

fn position_tuple<T: Copy + Into<f64>>(
    values: &[T],
    index: usize,
) -> Result<[f64; 3], PostProcessCause> {
    let start = index.checked_mul(3).ok_or(PostProcessCause::SizeOverflow)?;
    let values = values
        .get(start..)
        .and_then(|tail| tail.get(..3))
        .ok_or(PostProcessCause::Positions)?;
    Ok([values[0].into(), values[1].into(), values[2].into()])
}

fn sparse_index(
    indices: &[u32],
    vertex: usize,
    operation: &mut ActiveRuntime<'_>,
) -> Result<Option<usize>, PostProcessCause> {
    let vertex = u32::try_from(vertex).map_err(|_| PostProcessCause::Positions)?;
    let (mut low, mut high) = (0, indices.len());
    for _ in 0..MAX_SPARSE_COMPARISONS {
        if low == high {
            return Ok(None);
        }
        let middle = low + (high - low) / 2;
        match run_unit(operation, || indices[middle].cmp(&vertex))? {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
            std::cmp::Ordering::Equal => return Ok(Some(middle)),
        }
    }
    if low == high {
        Ok(None)
    } else {
        Err(PostProcessCause::Compile(
            SceneEditCompileError::InvalidSource,
        ))
    }
}

fn polygon_cause(
    face: u32,
    cause: TriangulationError<baozi_operation::StoreRuntimeError<PostProcessDimension>>,
) -> PostProcessCause {
    match cause {
        TriangulationError::Polygon(issue) => PostProcessCause::Polygon { face, issue },
        TriangulationError::Control(cause) => cause.into(),
    }
}
