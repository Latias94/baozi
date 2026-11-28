use crate::{Mat4, MetadataMap, NodeId, ValidationError, WorldTransforms, validate::check_id};

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Skin {
    pub name: Option<String>,
    pub joints: Vec<NodeId>,
    /// One inverse bind matrix for each joint, in palette order.
    pub inverse_bind_matrices: Vec<Mat4>,
    pub skeleton: Option<NodeId>,
    pub metadata: MetadataMap,
}

impl Skin {
    /// Creates a skin with joints and their inverse bind matrices in palette order.
    pub fn new(joints: Vec<NodeId>, inverse_bind_matrices: Vec<Mat4>) -> Self {
        Self {
            joints,
            inverse_bind_matrices,
            ..Self::default()
        }
    }

    /// Replaces `out` with `joint_world * inverse_bind` for each joint.
    /// If supplied, `mesh_world_inverse` converts the matrices into mesh-local space.
    /// The output capacity is reused. On error the output is empty.
    pub fn compute_palette(
        &self,
        worlds: &WorldTransforms,
        mesh_world_inverse: Option<Mat4>,
        out: &mut Vec<Mat4>,
    ) -> Result<(), ValidationError> {
        out.clear();
        if self.joints.len() != self.inverse_bind_matrices.len() {
            return Err(ValidationError::InvalidSkinPalette);
        }
        for &joint in &self.joints {
            check_id("skin joint", joint.0, worlds.len())?;
        }
        for (&joint, &bind) in self.joints.iter().zip(&self.inverse_bind_matrices) {
            let joint_world = worlds[joint];
            let matrix =
                mesh_world_inverse.map_or(joint_world, |inverse| inverse * joint_world) * bind;
            if !matrix.is_finite() {
                out.clear();
                return Err(ValidationError::NonFiniteValue("skin palette"));
            }
            out.push(matrix);
        }
        Ok(())
    }
}

/// Vertex-major skin influences in compressed sparse row form.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InfluenceRows {
    /// One starting offset per vertex, followed by the total influence count.
    pub offsets: Vec<u32>,
    /// Joint indices in the skin palette selected by the mesh instance.
    pub joints: Vec<u32>,
    pub weights: Vec<f32>,
}

impl InfluenceRows {
    /// Creates compressed influence rows from the offsets, joint indices, and weights.
    pub fn new(offsets: Vec<u32>, joints: Vec<u32>, weights: Vec<f32>) -> Self {
        Self {
            offsets,
            joints,
            weights,
        }
    }

    /// Borrows a vertex's joint indices and weights.
    /// Returns `None` if the row offsets are missing or define an invalid slice range.
    pub fn row(&self, vertex: usize) -> Option<(&[u32], &[f32])> {
        let &[start, end] = self.offsets.get(vertex..)?.first_chunk::<2>()?;
        let range = start as usize..end as usize;
        Some((self.joints.get(range.clone())?, self.weights.get(range)?))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MorphMode {
    /// The target stores offsets from the base attribute values.
    #[default]
    Relative,
    /// The target stores replacement attribute values.
    Absolute,
}

/// Vertex-domain values for one semantic of a morph target.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MorphDelta {
    Dense(Vec<[f32; 3]>),
    /// Vertices omitted from the sparse payload retain their base values for this target.
    Sparse {
        indices: Vec<u32>,
        values: Vec<[f32; 3]>,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MorphTargetDeltas {
    pub positions: Option<MorphDelta>,
    pub normals: Option<MorphDelta>,
    /// Three-component tangent values. Tangent handedness is retained from the base mesh.
    pub tangents: Option<MorphDelta>,
}

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MorphTargetInfo {
    pub name: Option<String>,
    pub mode: MorphMode,
    pub metadata: MetadataMap,
}
