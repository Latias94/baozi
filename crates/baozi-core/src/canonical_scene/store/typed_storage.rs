//! Private typed Scene domains owned inline and replaced only when changed.
//!
//! Unchanged domain owners stay in the Scene. Numeric and topology payloads retain their
//! independently shared physical storage when new field descriptors need the same values.

use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::ops::Range;

use baozi_operation::__retained_store_integration::authority::{
    RetainedStorage, SharedRetainedStorage,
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
    pub(super) nodes: RetainedStorage<NodeStorage>,
    pub(super) spatial: RetainedStorage<spatial::SpatialStorage>,
    pub(super) geometry: GeometryStorage,
    pub(super) deformation: RetainedStorage<deformation::DeformationStorage>,
    pub(super) animation: RetainedStorage<animation::AnimationStorage>,
    pub(super) appearance: appearance::AppearanceStorage,
    pub(super) profile: profile::ProfileStorage,
}

/// A fixed set of replacement owners, or the retired owners returned by commit.
#[derive(Default)]
pub(in crate::canonical_scene::store) struct SceneTableChanges {
    pub(in crate::canonical_scene::store) nodes: Option<RetainedStorage<NodeStorage>>,
    pub(in crate::canonical_scene::store) spatial: Option<RetainedStorage<spatial::SpatialStorage>>,
    pub(in crate::canonical_scene::store) deformation:
        Option<RetainedStorage<deformation::DeformationStorage>>,
    pub(in crate::canonical_scene::store) animation:
        Option<RetainedStorage<animation::AnimationStorage>>,
    pub(in crate::canonical_scene::store) geometry_directory:
        Option<RetainedStorage<GeometryDirectory>>,
    pub(in crate::canonical_scene::store) geometry_fields: Option<RetainedStorage<GeometryFields>>,
    pub(in crate::canonical_scene::store) appearance_rows:
        Option<RetainedStorage<appearance::AppearanceRows>>,
    pub(in crate::canonical_scene::store) profile_state:
        Option<RetainedStorage<profile::ProfileState>>,
    pub(in crate::canonical_scene::store) profile_metadata:
        Option<RetainedStorage<profile::MetadataPayloads>>,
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
                .map(|owner| std::mem::replace(&mut tables.deformation, owner)),
            animation: self
                .animation
                .map(|owner| std::mem::replace(&mut tables.animation, owner)),
            geometry_directory: self
                .geometry_directory
                .map(|owner| std::mem::replace(&mut tables.geometry.directory, owner)),
            geometry_fields: self
                .geometry_fields
                .map(|owner| std::mem::replace(&mut tables.geometry.fields, owner)),
            appearance_rows: self
                .appearance_rows
                .map(|owner| std::mem::replace(&mut tables.appearance.rows, owner)),
            profile_state: self
                .profile_state
                .map(|owner| std::mem::replace(&mut tables.profile.state, owner)),
            profile_metadata: self
                .profile_metadata
                .map(|owner| std::mem::replace(&mut tables.profile.metadata, owner)),
        }
    }
}

/// Selected geometry can replace fields and, when compacting names, its directory.
#[derive(Default)]
pub(in crate::canonical_scene::store) struct GeometryChanges {
    pub(in crate::canonical_scene::store) directory: Option<RetainedStorage<GeometryDirectory>>,
    pub(in crate::canonical_scene::store) fields: Option<RetainedStorage<GeometryFields>>,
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
    pub(super) transform: StoredTransform,
    pub(super) name: Option<TextRange>,
    pub(super) camera: Option<u32>,
    pub(super) light: Option<u32>,
}

/// Canonical row zero is the synthetic root; public node indices address rows one onward.
pub(super) struct NodeStorage {
    pub(super) nodes: Vec<StoredNode>,
    pub(super) children: Vec<StoredNodeIndex>,
    pub(super) names: Vec<u8>,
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
        }
    }
}

/// A complete field owns its original-precision values and sparse presence together.
/// Its immutable retained owner is independent of the current geometry directory.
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

/// Attribute-owned declarations; extension text lives in this geometry owner's names pool.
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
    pub(super) payload: SharedRetainedStorage<StoredAttributePayload>,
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
    pub(super) attributes: TableRange<StoredAttribute>,
}

pub(super) use indices::StoredPrimitive;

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
    pub(super) directory: RetainedStorage<GeometryDirectory>,
    pub(super) fields: RetainedStorage<GeometryFields>,
}

pub(super) struct GeometryDirectory {
    pub(super) logical_meshes: Vec<StoredLogicalMesh>,
    pub(super) mesh_instances: Vec<StoredMeshInstance>,
    pub(super) names: Vec<u8>,
}

pub(super) struct GeometryFields {
    pub(super) primitives: geometry::PrimitiveTable,
    pub(super) attributes: Vec<StoredAttribute>,
}

impl GeometryStorage {
    pub(super) fn logical_meshes(&self) -> &[StoredLogicalMesh] {
        &self.directory.as_ref().logical_meshes
    }

    pub(super) fn primitives(&self) -> &geometry::PrimitiveTable {
        &self.fields.as_ref().primitives
    }

    pub(super) fn attributes(&self) -> &[StoredAttribute] {
        &self.fields.as_ref().attributes
    }

    pub(super) fn primitive_attributes(&self, row: usize) -> Option<&[StoredAttribute]> {
        self.primitives()
            .get(row)?
            .attributes
            .get(self.attributes())
    }

    pub(super) fn mesh_instances(&self) -> &[StoredMeshInstance] {
        &self.directory.as_ref().mesh_instances
    }

    pub(super) fn names(&self) -> &[u8] {
        &self.directory.as_ref().names
    }
}
