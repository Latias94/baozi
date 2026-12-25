use crate::{
    Mat4, MetadataMap, NodeId, Scene, ValidationError, WorldTransforms, validate::check_id,
};

/// Joint palette and inverse bind transforms for deforming mesh instances.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Skin {
    /// Optional display name of the skin.
    pub name: Option<String>,
    /// Unique joint nodes in palette order, with at least one entry in a valid scene.
    pub joints: Vec<NodeId>,
    /// One inverse bind matrix for each joint, in palette order.
    /// Each finite affine matrix maps mesh-local bind space to joint-local bind space.
    pub inverse_bind_matrices: Vec<Mat4>,
    /// Optional authored skeleton root hint.
    pub skeleton: Option<NodeId>,
    /// Application or source metadata attached to the skin.
    pub metadata: MetadataMap,
    /// Zero-based object index in the source glTF document, when retained.
    pub source_index: Option<u32>,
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

    /// Resolves each joint's nearest ancestor present in [`Self::joints`], returning palette
    /// indices aligned with [`Self::joints`].
    ///
    /// Returns `None` for root joints of this skin (including when a joint's scene parent lies
    /// outside the skin and has no skin-joint ancestor). When `ReorderSkinPalette` has reordered
    /// the skin (and was not skipped), every `Some(parent)` satisfies `parent < joint_index`;
    /// with `PromoteToJoints` (when not falling back to `Preserve`), each resolved parent is
    /// also the joint's direct scene parent.
    pub fn joint_parents(&self, scene: &Scene) -> Vec<Option<usize>> {
        let mut joint_index = vec![None; scene.nodes.len()];
        for (index, &node) in self.joints.iter().enumerate() {
            if let Some(slot) = joint_index.get_mut(node.index()) {
                *slot = Some(index);
            }
        }
        // Memoize the nearest skin-joint ancestor of every visited scene node in O(N).
        // State: 0 = unvisited, 1 = visiting (cycle guard), 2 = resolved.
        let mut state = vec![0u8; scene.nodes.len()];
        let mut nearest = vec![None; scene.nodes.len()];
        let mut path = Vec::new();
        for &joint in &self.joints {
            let Some(start) = scene.node(joint).and_then(|node| node.parent) else {
                continue;
            };
            path.clear();
            let mut cursor = Some(start);
            let mut resolved = None;
            while let Some(node) = cursor {
                let idx = node.index();
                if idx >= scene.nodes.len() {
                    break;
                }
                if let Some(found) = joint_index[idx] {
                    resolved = Some(found);
                    break;
                }
                match state[idx] {
                    2 => {
                        resolved = nearest[idx];
                        break;
                    }
                    1 => break,
                    _ => {
                        state[idx] = 1;
                        path.push(idx);
                        cursor = scene[node].parent;
                    }
                }
            }
            for idx in path.drain(..) {
                nearest[idx] = resolved;
                state[idx] = 2;
            }
        }
        self.joints
            .iter()
            .map(|&joint| {
                let parent = scene.node(joint).and_then(|node| node.parent)?;
                let idx = parent.index();
                joint_index
                    .get(idx)
                    .copied()
                    .flatten()
                    .or_else(|| nearest.get(idx).copied().flatten())
            })
            .collect()
    }
}

/// Vertex-major skin influences in compressed sparse row form.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InfluenceRows {
    /// One starting offset per vertex, followed by the total influence count.
    /// Offsets start at zero and are nondecreasing. Equal consecutive offsets mark an empty row.
    pub offsets: Vec<u32>,
    /// Joint indices in the skin palette selected by the mesh instance.
    pub joints: Vec<u32>,
    /// One finite, nonnegative weight per joint index. Row sums may vary.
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

/// How to interpret the vertex values of a morph target.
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
    /// One three-component value per vertex, in position stream order.
    Dense(Vec<[f32; 3]>),
    /// Vertices omitted from the sparse payload retain their base values for this target.
    Sparse {
        /// Strictly increasing, zero-based indices in the primitive's position stream.
        indices: Vec<u32>,
        /// One three-component value for each listed vertex.
        values: Vec<[f32; 3]>,
    },
}

impl MorphDelta {
    /// Moves the dense rows out or returns the original delta on mismatch.
    pub fn into_dense(self) -> Result<Vec<[f32; 3]>, Self> {
        match self {
            Self::Dense(values) => Ok(values),
            _ => Err(self),
        }
    }

    /// Moves the sparse indices and rows out or returns the original delta on mismatch.
    pub fn into_sparse(self) -> Result<(Vec<u32>, Vec<[f32; 3]>), Self> {
        match self {
            Self::Sparse { indices, values } => Ok((indices, values)),
            _ => Err(self),
        }
    }
}

/// A single morph target's payload on one primitive, interpreted according to its [`MorphMode`].
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct MorphTargetDeltas {
    /// Optional position values in mesh-local coordinates and scene length units.
    pub positions: Option<MorphDelta>,
    /// Optional normal values. Requires a vertex-domain normal attribute on the primitive.
    pub normals: Option<MorphDelta>,
    /// Three-component tangent values. Tangent handedness is retained from the base mesh.
    /// Requires a vertex-domain tangent attribute on the primitive.
    pub tangents: Option<MorphDelta>,
}

impl MorphTargetDeltas {
    /// Sets the `positions` setting.
    #[must_use]
    pub fn with_positions(mut self, value: Option<MorphDelta>) -> Self {
        self.positions = value;
        self
    }

    /// Sets the `normals` setting.
    #[must_use]
    pub fn with_normals(mut self, value: Option<MorphDelta>) -> Self {
        self.normals = value;
        self
    }

    /// Sets the `tangents` setting.
    #[must_use]
    pub fn with_tangents(mut self, value: Option<MorphDelta>) -> Self {
        self.tangents = value;
        self
    }
}

/// Definition of a morph target shared by the primitives of one logical mesh.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct MorphTargetInfo {
    /// Optional display name of the target.
    pub name: Option<String>,
    /// Whether the target's payload stores offsets or replacements.
    pub mode: MorphMode,
    /// Application or source metadata attached to the target.
    pub metadata: MetadataMap,
}

impl MorphTargetInfo {
    /// Sets the `name` setting.
    #[must_use]
    pub fn with_name(mut self, value: Option<String>) -> Self {
        self.name = value;
        self
    }

    /// Sets the `mode` setting.
    #[must_use]
    pub fn with_mode(mut self, value: MorphMode) -> Self {
        self.mode = value;
        self
    }

    /// Sets the `metadata` setting.
    #[must_use]
    pub fn with_metadata(mut self, value: MetadataMap) -> Self {
        self.metadata = value;
        self
    }
}
