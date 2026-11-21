//! Private typed Scene domains replaced only when changed.
//!
//! Unchanged domain owners stay in the Scene. Numeric payloads retain their independently
//! shared physical storage when new field descriptors need the same values.

use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::ops::Range;

use baozi_operation::__retained_store_integration::authority::{
    SharedOutputStorage, UniqueOutputStorage,
};

use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::entity::AuthoredTransform;
use crate::geometry::TopologyKind;

pub(super) mod animation;
pub(super) mod appearance;
pub(super) mod build;
pub(super) mod deformation;
pub(super) mod edit;
pub(super) mod finite;
pub(super) mod geometry;
pub(super) mod indices;
pub(super) mod node;
pub(super) mod profile;
pub(super) mod spatial;
#[cfg(test)]
mod tests;
pub(super) mod validation;

/// The same actual table owners move from checked construction into the Scene root.
pub(super) struct SceneTables {
    pub(super) nodes: NodeStorage,
    pub(super) spatial: spatial::SpatialStorage,
    pub(super) geometry: GeometryStorage,
    pub(super) deformation: Option<UniqueOutputStorage<deformation::DeformationStorage>>,
    pub(super) animation: Option<UniqueOutputStorage<animation::AnimationStorage>>,
    pub(super) appearance: appearance::AppearanceStorage,
    pub(super) profile: profile::ProfileStorage,
}

impl SceneTables {
    pub(super) fn deformation_read(&self) -> &deformation::DeformationStorage {
        self.deformation
            .as_ref()
            .map(AsRef::as_ref)
            .unwrap_or(&deformation::EMPTY_DEFORMATION_READ)
    }
}

/// A fixed set of replacement owners, or the retired owners returned by commit.
#[derive(Default)]
pub(in crate::canonical_scene::store) struct SceneTableChanges {
    pub(in crate::canonical_scene::store) nodes: Option<NodeStorage>,
    pub(in crate::canonical_scene::store) spatial: Option<spatial::SpatialStorage>,
    pub(in crate::canonical_scene::store) deformation:
        Option<UniqueOutputStorage<deformation::DeformationStorage>>,
    pub(in crate::canonical_scene::store) animation:
        Option<UniqueOutputStorage<animation::AnimationStorage>>,
    pub(in crate::canonical_scene::store) geometry: GeometryChanges,
    pub(in crate::canonical_scene::store) appearance_rows: Option<appearance::AppearanceRows>,
}

impl SceneTableChanges {
    /// Replaces only staged domains. The caller keeps retired owners until generation advances.
    #[must_use]
    pub(in crate::canonical_scene::store) fn commit(self, tables: &mut SceneTables) -> Self {
        Self {
            nodes: self
                .nodes
                .map(|owner| std::mem::replace(&mut tables.nodes, owner)),
            spatial: self
                .spatial
                .map(|owner| std::mem::replace(&mut tables.spatial, owner)),
            deformation: self
                .deformation
                .and_then(|owner| tables.deformation.replace(owner)),
            animation: self
                .animation
                .and_then(|owner| tables.animation.replace(owner)),
            geometry: self.geometry.commit(&mut tables.geometry),
            appearance_rows: self
                .appearance_rows
                .map(|owner| std::mem::replace(&mut tables.appearance.rows, owner)),
        }
    }
}

pub(in crate::canonical_scene::store) struct SelectedSceneChanges {
    pub(in crate::canonical_scene::store) geometry: GeometryChanges,
    pub(in crate::canonical_scene::store) profile: Option<profile::ProfileChanges>,
}

impl SelectedSceneChanges {
    #[must_use]
    pub(in crate::canonical_scene::store) fn commit(self, tables: &mut SceneTables) -> Self {
        Self {
            geometry: self.geometry.commit(&mut tables.geometry),
            profile: self.profile.map(|profile| profile::ProfileChanges {
                metadata_entries: std::mem::replace(
                    &mut tables.profile.state.metadata_entries,
                    profile.metadata_entries,
                ),
                metadata: profile
                    .metadata
                    .map(|owner| std::mem::replace(&mut tables.profile.metadata, owner)),
            }),
        }
    }
}

#[derive(Default)]
pub(in crate::canonical_scene::store) enum GeometryChanges {
    #[default]
    Unchanged,
    Single {
        row: usize,
        fields: indices::PrimitiveFieldChanges,
        stats: geometry::PrimitiveTableStats,
    },
    Batch {
        rows: Vec<PrimitiveRowChange>,
        stats: geometry::PrimitiveTableStats,
    },
    Bulk {
        fields: Vec<indices::PrimitiveFieldChanges>,
        stats: geometry::PrimitiveTableStats,
    },
}

pub(in crate::canonical_scene::store) struct PrimitiveRowChange {
    pub(in crate::canonical_scene::store) row: usize,
    pub(in crate::canonical_scene::store) fields: indices::PrimitiveFieldChanges,
}

impl GeometryChanges {
    pub(in crate::canonical_scene::store) fn len(&self) -> usize {
        match self {
            Self::Unchanged => 0,
            Self::Single { .. } => 1,
            Self::Batch { rows, .. } => rows.len(),
            Self::Bulk { fields, .. } => fields.len(),
        }
    }

    pub(in crate::canonical_scene::store) fn swap_at(
        &mut self,
        storage: &mut GeometryStorage,
        index: usize,
    ) {
        match self {
            Self::Unchanged => unreachable!("unchanged geometry has no publication actions"),
            Self::Single { row, fields, .. } => storage.primitives.swap_fields(*row, fields),
            Self::Batch { rows, .. } => {
                let change = &mut rows[index];
                storage
                    .primitives
                    .swap_fields(change.row, &mut change.fields);
            }
            Self::Bulk { fields, .. } => storage.primitives.swap_fields(index, &mut fields[index]),
        }
    }

    fn commit(mut self, storage: &mut GeometryStorage) -> Self {
        match &mut self {
            Self::Unchanged => {}
            Self::Single { stats, .. } | Self::Batch { stats, .. } | Self::Bulk { stats, .. } => {
                *stats = storage.primitives.replace_stats(*stats);
            }
        }
        self
    }
}

/// A half-open range in exactly one private typed table or scalar pool.
#[derive(Debug)]
pub(super) struct TableRange<T> {
    start: usize,
    count: usize,
    marker: PhantomData<fn() -> T>,
}

impl<T> Copy for TableRange<T> {}

impl<T> Clone for TableRange<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> PartialEq for TableRange<T> {
    fn eq(&self, other: &Self) -> bool {
        self.start == other.start && self.count == other.count
    }
}

impl<T> Eq for TableRange<T> {}

impl<T> TableRange<T> {
    pub(super) const fn new(start: usize, count: usize) -> Self {
        Self {
            start,
            count,
            marker: PhantomData,
        }
    }

    pub(super) const fn start(self) -> usize {
        self.start
    }
    pub(super) const fn len(self) -> usize {
        self.count
    }

    #[cfg(test)]
    pub(super) const fn is_empty(self) -> bool {
        self.count == 0
    }

    pub(super) fn checked(self, length: usize) -> Option<Range<usize>> {
        let end = self.start.checked_add(self.count)?;
        (end <= length).then_some(self.start..end)
    }

    pub(super) fn get(self, table: &[T]) -> Option<&[T]> {
        table.get(self.checked(table.len())?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct StoredNodeIndex(pub(super) u32);

impl StoredNodeIndex {
    pub(super) const fn authored_index(self) -> Option<u32> {
        self.0.checked_sub(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct StoredLogicalMeshIndex(pub(super) u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TextRange(pub(super) TableRange<u8>);

impl TextRange {
    pub(super) fn get(self, text: &[u8]) -> Option<&str> {
        std::str::from_utf8(self.0.get(text)?).ok()
    }

    pub(super) fn get_str(self, text: &str) -> Option<&str> {
        text.get(self.0.checked(text.len())?)
    }
}

/// Authored rows retain the original closed value and its Matrix/TRS component bits.
#[derive(Debug, Clone, Copy)]
pub(super) enum StoredTransform {
    Synthetic,
    Authored(AuthoredTransform),
}

impl StoredTransform {
    pub(super) const fn from_authored(authored: AuthoredTransform) -> Self {
        Self::Authored(authored)
    }

    pub(super) const fn authored(self) -> Option<AuthoredTransform> {
        match self {
            Self::Synthetic => None,
            Self::Authored(authored) => Some(authored),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct StoredNode {
    pub(super) children: TableRange<StoredNodeIndex>,
    pub(super) parent: StoredNodeIndex,
    pub(super) transform: StoredTransform,
    pub(super) name: Option<TextRange>,
    pub(super) camera: Option<u32>,
    pub(super) light: Option<u32>,
}

/// Row zero is synthetic; authored local indices are final public node indices.
pub(super) struct NodeStorage {
    pub(super) nodes: Vec<StoredNode>,
    pub(super) children: Vec<StoredNodeIndex>,
    pub(super) names: Vec<u8>,
}

/// Projects a producer-local node into the final stored row after checking its real domain.
pub(in crate::canonical_scene::store) fn authoring_node_index(
    local: u32,
    authored_node_count: usize,
) -> Option<u32> {
    ((local as usize) < authored_node_count)
        .then(|| local.checked_add(1))
        .flatten()
}

impl NodeStorage {
    pub(in crate::canonical_scene::store) const fn authored_node_count(&self) -> usize {
        self.nodes
            .len()
            .checked_sub(1)
            .expect("a node owner includes its synthetic root")
    }

    pub(in crate::canonical_scene::store) fn source_root_count(&self) -> usize {
        self.nodes
            .first()
            .expect("a node owner includes its synthetic root")
            .children
            .len()
    }

    pub(in crate::canonical_scene::store) fn source_edge_count(&self) -> usize {
        self.authored_node_count()
            .checked_sub(self.source_root_count())
            .expect("authored roots are a subset of the compiled forest")
    }

    #[cfg(test)]
    pub(super) fn source_node(&self, index: usize) -> Option<&StoredNode> {
        self.nodes.get(index.checked_add(1)?)
    }

    #[cfg(test)]
    pub(super) fn roots(&self) -> Option<&[StoredNodeIndex]> {
        self.nodes.first()?.children.get(&self.children)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StoredAttributeSemantic {
    Position,
    Normal,
    Tangent,
    Texcoord(u32),
    Color(u32),
    SmoothingGroup,
    Custom(TextRange),
    SmoothingVertex,
}

impl StoredAttributeSemantic {
    pub(super) fn from_authored(value: &AttributeSemantic, custom: TextRange) -> Self {
        match value {
            AttributeSemantic::Position => Self::Position,
            AttributeSemantic::Normal => Self::Normal,
            AttributeSemantic::Tangent => Self::Tangent,
            AttributeSemantic::Texcoord(set) => Self::Texcoord(*set),
            AttributeSemantic::Color(set) => Self::Color(*set),
            AttributeSemantic::SmoothingGroup => Self::SmoothingGroup,
            AttributeSemantic::Custom(_) => Self::Custom(custom),
            AttributeSemantic::SmoothingVertex => Self::SmoothingVertex,
        }
    }
}

/// A complete field owns its original-precision values and sparse presence together.
/// Its immutable shared owner is independent of the current geometry directory.
#[derive(Debug)]
pub(super) enum StoredAttributePayload {
    DenseF32(finite::FiniteScalarPool<f32>),
    DenseF64(finite::FiniteScalarPool<f64>),
    DenseU32(Vec<u32>),
    DenseI32(Vec<i32>),
    SparseF32 {
        indices: Vec<u32>,
        values: finite::FiniteScalarPool<f32>,
        default: finite::FiniteScalarPool<f32>,
    },
    SparseF64 {
        indices: Vec<u32>,
        values: finite::FiniteScalarPool<f64>,
        default: finite::FiniteScalarPool<f64>,
    },
    SparseU32 {
        indices: Vec<u32>,
        values: Vec<u32>,
        default: Vec<u32>,
    },
    SparseI32 {
        indices: Vec<u32>,
        values: Vec<i32>,
        default: Vec<i32>,
    },
}

/// Attribute-owned declarations; extension text lives in the descriptor block's names pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StoredTangentConventions {
    pub(super) basis: StoredTangentBasis,
    pub(super) encoding: StoredTangentEncoding,
}

impl StoredTangentConventions {
    #[cfg(test)]
    pub(super) const UNKNOWN: Self = Self {
        basis: StoredTangentBasis::Unknown,
        encoding: StoredTangentEncoding::Unknown,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StoredTangentBasis {
    Unknown,
    MikkTspace,
    /// Per-triangle UV derivatives followed by normalized Gram-Schmidt orthogonalization.
    TriangleUvDerivative,
    Namespaced {
        name: TextRange,
        version: NonZeroU32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StoredTangentEncoding {
    Unknown,
    SignInW,
    Namespaced {
        name: TextRange,
        version: NonZeroU32,
    },
}

pub(super) struct StoredAttribute {
    pub(super) semantic: StoredAttributeSemantic,
    pub(super) tangent_conventions: Option<StoredTangentConventions>,
    /// Direct source inventory index encoded as index + 1.
    pub(super) source_origin: Option<NonZeroU32>,
    pub(super) domain: AttributeDomain,
    pub(super) lanes: u8,
    pub(super) element_count: u32,
    pub(super) payload: SharedOutputStorage<StoredAttributePayload>,
}

impl std::fmt::Debug for StoredAttribute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredAttribute")
            .field("semantic", &self.semantic)
            .field("tangent_conventions", &self.tangent_conventions)
            .field("source_origin", &self.source_origin)
            .field("domain", &self.domain)
            .field("lanes", &self.lanes)
            .field("element_count", &self.element_count)
            .field("payload", self.payload.as_ref())
            .finish()
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct StoredPrimitiveView {
    pub(super) topology: TopologyKind,
    pub(super) vertex_count: u32,
    pub(super) corner_count: u32,
    pub(super) face_count: u32,
    pub(super) material: crate::MaterialAssignment<u32>,
}

pub(super) use indices::{PrimitiveAttributes, StoredPrimitive};

#[derive(Debug, Clone, Copy)]
pub(super) struct StoredLogicalMesh {
    pub(super) primitives: TableRange<StoredPrimitive>,
    pub(super) name: Option<TextRange>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct StoredMeshInstance {
    pub(super) owner_node: StoredNodeIndex,
    pub(super) logical_mesh: StoredLogicalMeshIndex,
}

/// Compact current geometry rows retain each field and topology payload directly.
/// No current row retains an ancestor geometry directory or another field's numeric allocation.
pub(super) struct GeometryStorage {
    pub(super) directory: GeometryDirectory,
    pub(super) primitives: geometry::PrimitiveTable,
}

pub(super) struct GeometryDirectory {
    pub(super) logical_meshes: Vec<StoredLogicalMesh>,
    pub(super) mesh_instances: Vec<StoredMeshInstance>,
    pub(super) names: Vec<u8>,
}

impl GeometryStorage {
    pub(super) fn logical_meshes(&self) -> &[StoredLogicalMesh] {
        &self.directory.logical_meshes
    }

    pub(super) fn primitives(&self) -> &geometry::PrimitiveTable {
        &self.primitives
    }

    pub(super) fn attribute_count(&self) -> usize {
        self.primitives.stats().attribute_count
    }

    pub(super) fn primitive_attributes(&self, row: usize) -> Option<PrimitiveAttributes<'_>> {
        Some(self.primitives().get(row)?.attributes())
    }

    pub(super) fn mesh_instances(&self) -> &[StoredMeshInstance] {
        &self.directory.mesh_instances
    }

    pub(super) fn names(&self) -> &[u8] {
        &self.directory.names
    }
}
