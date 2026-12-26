//! Constructive solid geometry and source-leaf surface reconstruction.

use std::collections::{BTreeMap, btree_map::Entry};
use std::sync::Arc;
use std::time::Instant;

use baozi_core::CancellationToken;
use serde::{Deserialize, Serialize};

use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, MaterialSlotId, TagInterner};
use crate::math::{Mat4D, Vec3D};
use crate::mesh::{EdgeMarks, FaceId};

#[cfg(feature = "csg")]
mod import;
#[cfg(feature = "csg")]
mod manifold_backend;
#[cfg(feature = "csg")]
mod provenance;
#[cfg(feature = "csg")]
mod surface;
#[cfg(feature = "csg")]
mod to_poly;
#[cfg(not(feature = "csg"))]
mod unavailable;

#[cfg(feature = "csg")]
pub use manifold_backend::ManifoldSolid;
#[cfg(not(feature = "csg"))]
pub use unavailable::ManifoldSolid;

/// Set operation on closed Euclidean solids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BooleanOp {
    /// Keep the volume inside either operand.
    Union,
    /// Remove the right operand's volume from the left operand.
    Difference,
    /// Keep the volume common to both operands.
    Intersection,
}

/// Selects the backend's Boolean algorithm.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CsgEngineKind {
    /// Let the backend choose based on the operand geometry.
    #[default]
    Auto,
    /// Use the fast manifold Boolean algorithm.
    Exact,
    /// Use the rational-arithmetic Boolean algorithm.
    Robust,
}

/// Cooperative interruption settings for a modeling operation.
///
/// The native backend polls during Boolean evaluation. On WebAssembly without
/// native threads, interruption is checked at the boundaries of a Boolean call.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct CsgControl<'a> {
    /// Optional flag polled during modeling.
    pub cancel: Option<&'a CancellationToken>,
    /// Optional monotonic deadline on targets with a native clock.
    pub deadline: Option<Instant>,
}

impl<'a> CsgControl<'a> {
    /// Creates interruption settings with an optional cancellation token and deadline.
    pub const fn new(cancel: Option<&'a CancellationToken>, deadline: Option<Instant>) -> Self {
        Self { cancel, deadline }
    }

    /// Returns an interruption error if cancellation or deadline expiry is observed.
    pub fn check(&self) -> Result<(), ModelError> {
        if self.cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(ModelError::new(
                ModelErrorKind::Cancelled,
                "modeling was cancelled",
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(ModelError::new(
                ModelErrorKind::DeadlineExceeded,
                "modeling deadline expired",
            ));
        }
        Ok(())
    }
}

/// A triangulated source polygon, with its original corner attributes.
#[derive(Debug, Clone)]
pub struct SourceTriangle {
    /// Positions in source leaf local space.
    pub local_positions: [Vec3D; 3],
    /// Corner UVs, including the source's choice of wrap discontinuity.
    pub local_uvs: [[f32; 2]; 3],
    /// Input polygon that contributed this triangle and its metadata.
    pub face_id: FaceId,
    /// Representative input polygon used to aggregate face-weighted normals across triangulation islands.
    pub logical_face_id: FaceId,
    /// Unmodified metadata in the source leaf's coordinates and tag namespace.
    pub meta: FaceMeta,
    /// Edge categories on the directed side from each corner to the next.
    pub edge_marks: [EdgeMarks; 3],
}

/// Immutable geometry metadata shared by placements of a source leaf.
#[derive(Debug, Clone)]
pub struct SourceLeaf {
    /// Source triangles indexed by the backend face relation.
    pub triangles: Vec<SourceTriangle>,
    /// Tag namespace used by the source triangles.
    pub tags: TagInterner,
    /// Part name namespace used by the source triangles.
    pub origins: TagInterner,
}

/// Source metadata and the current placement of one backend original run.
#[derive(Debug, Clone)]
pub struct InstanceRunRecord {
    /// Source leaf shared by all derived runs of the placement.
    pub leaf: Arc<SourceLeaf>,
    /// Complete source-local to world placement.
    pub local_to_world: Mat4D,
    /// Inverse of the complete placement.
    pub world_to_local: Mat4D,
    /// Sign of the determinant of the placement's linear part.
    pub det_sign: f64,
    /// Optional uniform material assignment for this placement.
    pub material_override: Option<MaterialSlotId>,
    /// Sorted, deduplicated operand names applied to this run's inheriting faces.
    pub origin_names: Arc<[String]>,
}

/// Source leaf placements indexed by backend original run ID.
#[derive(Debug, Clone, Default)]
pub struct ProvenanceTable {
    /// Original run IDs and their source records.
    pub runs: BTreeMap<u32, InstanceRunRecord>,
}

impl ProvenanceTable {
    /// Combines disjoint source namespaces, rejecting ambiguous original IDs.
    pub fn merge(&self, other: &Self) -> Result<Self, ModelError> {
        self.merge_remapped(other, |id| id)
    }

    fn merge_remapped(&self, other: &Self, remap: impl Fn(u32) -> u32) -> Result<Self, ModelError> {
        let mut runs = self.runs.clone();
        for (&original, record) in &other.runs {
            let id = remap(original);
            match runs.entry(id) {
                Entry::Vacant(entry) => {
                    entry.insert(record.clone());
                }
                Entry::Occupied(_) => {
                    return Err(ModelError::new(
                        ModelErrorKind::UnknownProvenance,
                        format!("original run {id} appears in both operands"),
                    ));
                }
            }
        }
        Ok(Self { runs })
    }
}

/// Triangulated world-space surface with geometric vertex sharing and corner attributes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Surface {
    /// World-space geometric positions in meters.
    pub positions: Vec<Vec3D>,
    /// Outward oriented triangles with reconstructed source attributes.
    pub triangles: Vec<SurfaceTriangle>,
    /// Number of geometric edges incident to triangles of distinct original runs.
    pub boolean_seam_edge_count: usize,
}

/// A reconstructed triangle in backend output winding.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceTriangle {
    /// Indices in [`Surface::positions`].
    pub vertices: [u32; 3],
    /// World-space unit normals, one per corner in matching order.
    pub normals: [[f32; 3]; 3],
    /// UV0 coordinates, one per corner in matching order.
    pub uv0: [[f32; 2]; 3],
    /// Resolved material slot, including any placement override.
    pub material: MaterialSlotId,
    /// Original run that supplied this triangle.
    pub run_original_id: u32,
    /// Logical source polygon in the original run's leaf.
    pub face_id: FaceId,
}
