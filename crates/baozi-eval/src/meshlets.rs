//! Partitions triangle primitives into meshlets for GPU rendering.

use baozi_core::{Primitive, TopologyKind};

use crate::EvalError;

mod bounds;
mod math;
mod partition;

const MAX_LOCAL_VERTICES: usize = u8::MAX as usize + 1;

/// Capacity limits and scoring options for [`build_meshlets`].
///
/// Defaults to 64 vertices, 124 triangles, and a cone weight of 0.5.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct MeshletConfig {
    /// Maximum number of distinct vertices in one meshlet, from 3 through 256.
    pub max_vertices: usize,
    /// Maximum number of triangles in one meshlet, from 1 through `u32::MAX`.
    pub max_triangles: usize,
    /// Weight of normal alignment relative to spatial proximity, from 0 through 1.
    pub cone_weight: f32,
}

impl MeshletConfig {
    /// Sets the `max_vertices` setting.
    #[must_use]
    pub const fn with_max_vertices(mut self, value: usize) -> Self {
        self.max_vertices = value;
        self
    }

    /// Sets the `max_triangles` setting.
    #[must_use]
    pub const fn with_max_triangles(mut self, value: usize) -> Self {
        self.max_triangles = value;
        self
    }

    /// Sets the `cone_weight` setting.
    #[must_use]
    pub const fn with_cone_weight(mut self, value: f32) -> Self {
        self.cone_weight = value;
        self
    }
}

impl Default for MeshletConfig {
    fn default() -> Self {
        Self {
            max_vertices: 64,
            max_triangles: 124,
            cone_weight: 0.5,
        }
    }
}

/// The vertex and triangle ranges of one meshlet in a [`MeshletMesh`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meshlet {
    /// Offset in [`MeshletMesh::vertices`], in vertex rows.
    pub vertex_offset: u32,
    /// Number of vertex rows belonging to this meshlet.
    pub vertex_count: u32,
    /// Offset in [`MeshletMesh::triangles`], in triangle rows.
    pub triangle_offset: u32,
    /// Number of triangle rows belonging to this meshlet.
    pub triangle_count: u32,
}

/// A local-space sphere and one-sided backface-culling cone for a [`Meshlet`].
///
/// The cone follows the right-handed cross product of the emitted triangle corner order.
/// Use the view direction pointing into the scene for orthographic culling. Use
/// `cone_apex - eye` for perspective culling. Both directions are mesh-local. The meshlet is
/// backfacing when `dot(direction, cone_axis) > length(direction) * cone_cutoff`.
/// Use the same positions and winding for culling and drawing.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshletBounds {
    /// Center of the sphere enclosing every referenced vertex in mesh-local coordinates.
    pub center: [f32; 3],
    /// Outward-rounded radius in the primitive's length units.
    pub radius: f32,
    /// Point on or behind each triangle plane when the cone is enabled.
    pub cone_apex: [f32; 3],
    /// Approximately unit-length normal cone axis, or zero when the cone is disabled.
    pub cone_axis: [f32; 3],
    /// Backface cutoff derived from the sine of the cone half-angle. A value of 1 disables culling.
    pub cone_cutoff: f32,
}

/// GPU-oriented connectivity for one primitive, grouped into independent meshlets.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct MeshletMesh {
    /// Contiguous meshlet vertex rows, each containing an index into the source position stream.
    pub vertices: Vec<u32>,
    /// Contiguous meshlet triangle rows, each containing three meshlet-local vertex indices.
    pub triangles: Vec<[u8; 3]>,
    /// Ranges into the two streams, in build order.
    pub meshlets: Vec<Meshlet>,
    /// Local-space culling bounds, one row per meshlet in the same order.
    pub bounds: Vec<MeshletBounds>,
}

/// Partitions indexed or unindexed triangle lists, strips, and fans into meshlets.
///
/// Every source triangle is emitted exactly once with its original corner order, including
/// degenerate and duplicate faces. Meshlet and triangle order may differ from source face order.
/// Greedy partitioning prioritizes shared vertices, then scores by proximity and normal alignment.
/// Use a vertex stream with corner- and face-domain attributes expanded for vertex-based draws.
/// Run the `Triangulate` post-process before passing polygon topology to this function.
///
/// Invalid limits, topology lengths, and source indices return [`EvalError::InvalidData`].
/// Non-finite referenced positions or conservative bounds outside the `f32` range return
/// [`EvalError::NonFinite`].
pub fn build_meshlets(
    primitive: &Primitive,
    config: MeshletConfig,
) -> Result<MeshletMesh, EvalError> {
    let face_count = validate_input(primitive, config)?;
    partition::build(primitive, config, face_count)
}

fn validate_input(primitive: &Primitive, config: MeshletConfig) -> Result<usize, EvalError> {
    if !(3..=MAX_LOCAL_VERTICES).contains(&config.max_vertices) {
        return Err(EvalError::InvalidData(
            "meshlet max_vertices must be in 3..=256",
        ));
    }
    if config.max_triangles == 0 || u32::try_from(config.max_triangles).is_err() {
        return Err(EvalError::InvalidData(
            "meshlet max_triangles must be in 1..=u32::MAX",
        ));
    }
    if !(0.0..=1.0).contains(&config.cone_weight) {
        return Err(EvalError::InvalidData(
            "meshlet cone_weight must be in 0..=1",
        ));
    }

    let corners = primitive.corner_count();
    let valid_count = match primitive.topology {
        TopologyKind::Triangles => corners.is_multiple_of(3),
        TopologyKind::TriangleStrip | TopologyKind::TriangleFan => corners == 0 || corners >= 3,
        TopologyKind::Polygons => {
            return Err(EvalError::Unsupported(
                "run Triangulate before building polygon meshlets",
            ));
        }
        _ => return Err(EvalError::Unsupported("meshlets require triangle topology")),
    };
    if !valid_count || primitive.polygon_face_sizes.is_some() {
        return Err(EvalError::InvalidData("invalid meshlet triangle topology"));
    }
    let faces = primitive.face_count();
    row_index(faces)?;
    Ok(faces)
}

fn read_triangle(primitive: &Primitive, face: usize) -> Result<[u32; 3], EvalError> {
    let corners = primitive
        .triangle_corners(face)
        .ok_or(EvalError::InvalidData("invalid meshlet source face"))?;
    let mut triangle = [0; 3];
    for (vertex, corner) in triangle.iter_mut().zip(corners) {
        let index = primitive
            .try_vertex_index(corner)
            .ok_or(EvalError::InvalidData(
                "meshlet source index is out of bounds",
            ))?;
        *vertex = row_index(index)?;
    }
    Ok(triangle)
}

fn finish_meshlet(
    result: &mut MeshletMesh,
    vertex_start: usize,
    triangle_start: usize,
    bounds: MeshletBounds,
) -> Result<(), EvalError> {
    row_index(result.vertices.len())?;
    result.meshlets.try_reserve(1)?;
    result.bounds.try_reserve(1)?;
    result.meshlets.push(Meshlet {
        vertex_offset: row_index(vertex_start)?,
        vertex_count: (result.vertices.len() - vertex_start) as u32,
        triangle_offset: row_index(triangle_start)?,
        triangle_count: (result.triangles.len() - triangle_start) as u32,
    });
    result.bounds.push(bounds);
    Ok(())
}

fn row_index(index: usize) -> Result<u32, EvalError> {
    u32::try_from(index).map_err(|_| EvalError::InvalidData("meshlet row index exceeds u32"))
}
