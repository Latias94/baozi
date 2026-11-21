//! Animation rows and directly borrowed scalar pools in one retained Scene owner.
//!
//! Rows contain logical, generation-independent indices and ranges only. Later Scene
//! generations can keep the owner in place when its animation values are unchanged.
//! Construction checks local input and numeric validity while writing. Final relations
//! resolve targets and value shapes against the actual owners with one marks scratch.

use crate::animation::{
    AnimationCurveKind, AnimationExtrapolation, AnimationInterpolation, AnimationTimeDomain,
};

use super::{StoredNodeIndex, TableRange, TextRange};

pub(in crate::canonical_scene::store) mod build;
pub(in crate::canonical_scene::store) mod error;
pub(in crate::canonical_scene::store) mod validation;

/// Zero-based logical row in GeometryStorage::mesh_instances. Unlike StoredNodeIndex,
/// this domain has no synthetic root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::canonical_scene::store) struct StoredMeshInstanceIndex(
    pub(in crate::canonical_scene::store) u32,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum StoredAnimationTarget {
    NodeTranslation(StoredNodeIndex),
    NodeRotation(StoredNodeIndex),
    NodeScale(StoredNodeIndex),
    MeshInstanceMorphWeights(StoredMeshInstanceIndex),
}

impl StoredAnimationTarget {
    pub(in crate::canonical_scene::store) const fn kind(self) -> AnimationCurveKind {
        match self {
            Self::NodeTranslation(_) => AnimationCurveKind::Translation,
            Self::NodeRotation(_) => AnimationCurveKind::Rotation,
            Self::NodeScale(_) => AnimationCurveKind::Scale,
            Self::MeshInstanceMorphWeights(_) => AnimationCurveKind::MorphWeights,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredAnimationClip {
    pub(in crate::canonical_scene::store) source_index: u32,
    pub(in crate::canonical_scene::store) name: Option<TextRange>,
    pub(in crate::canonical_scene::store) duration: f64,
    pub(in crate::canonical_scene::store) time_domain: AnimationTimeDomain,
    pub(in crate::canonical_scene::store) channels: TableRange<StoredAnimationChannel>,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredAnimationChannel {
    pub(in crate::canonical_scene::store) source_index: u32,
    pub(in crate::canonical_scene::store) target: StoredAnimationTarget,
    pub(in crate::canonical_scene::store) curve: u32,
    pub(in crate::canonical_scene::store) pre_extrapolation: AnimationExtrapolation,
    pub(in crate::canonical_scene::store) post_extrapolation: AnimationExtrapolation,
}

/// Key-major values and separate cubic derivative ranges shared by channel bindings.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredAnimationCurve {
    pub(in crate::canonical_scene::store) time_track: u32,
    /// Flat ordinal of the first binding, used by Space conversion diagnostics.
    pub(in crate::canonical_scene::store) first_channel: u32,
    pub(in crate::canonical_scene::store) kind: AnimationCurveKind,
    pub(in crate::canonical_scene::store) interpolation: AnimationInterpolation,
    pub(in crate::canonical_scene::store) values: TableRange<f32>,
    pub(in crate::canonical_scene::store) in_tangents: Option<TableRange<f32>>,
    pub(in crate::canonical_scene::store) out_tangents: Option<TableRange<f32>>,
}

impl StoredAnimationCurve {
    /// Shape-derived width only; this does not validate pool bounds, finite values,
    /// target ownership, or the instance's actual morph width.
    pub(in crate::canonical_scene::store) fn value_width(self, keys: usize) -> Option<usize> {
        if keys == 0 || !self.values.len().is_multiple_of(keys) {
            return None;
        }
        let width = self.values.len() / keys;
        (width != 0
            && self
                .kind
                .fixed_width()
                .is_none_or(|expected| width == expected))
        .then_some(width)
    }
}

/// Four row tables and five compact pools. All allocations belong to this
/// value; operation's retained-storage owner accounts for and releases the whole value.
pub(in crate::canonical_scene::store) struct AnimationStorage {
    pub(in crate::canonical_scene::store) clips: Vec<StoredAnimationClip>,
    pub(in crate::canonical_scene::store) channels: Vec<StoredAnimationChannel>,
    pub(in crate::canonical_scene::store) curves: Vec<StoredAnimationCurve>,
    pub(in crate::canonical_scene::store) time_tracks: Vec<TableRange<f64>>,
    pub(in crate::canonical_scene::store) times: Vec<f64>,
    pub(in crate::canonical_scene::store) values: Vec<f32>,
    pub(in crate::canonical_scene::store) in_tangents: Vec<f32>,
    pub(in crate::canonical_scene::store) out_tangents: Vec<f32>,
    pub(in crate::canonical_scene::store) names: Vec<u8>,
}
