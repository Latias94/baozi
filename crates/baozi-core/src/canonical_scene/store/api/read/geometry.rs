use std::cmp::Ordering;
use std::fmt;
use std::num::NonZeroU32;
use std::ops::Range;

use super::super::super::typed_storage::{
    GeometryStorage, StoredAttribute, StoredAttributePayload, StoredAttributeSemantic,
    StoredLogicalMesh, StoredMeshInstance, StoredPrimitive, StoredTangentBasis,
    StoredTangentEncoding,
};
use super::{ValidatedScene, checked_index};
use crate::attribute::{AttributeDomain, AttributeSemanticKind};
use crate::geometry::TopologyKind;
use crate::identity::{
    AttributeId, LogicalMeshId, MeshInstanceId, PrimitiveId, SceneEntityKind, SceneLookupError,
};

#[cfg(test)]
mod tests;

fn tables(scene: &ValidatedScene) -> &GeometryStorage {
    scene.as_node_scene().read_geometry()
}

/// An allocation-free semantic, including borrowed namespaced custom names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeSemanticRef<'s> {
    Position,
    Normal,
    Tangent,
    Texcoord(u32),
    Color(u32),
    SmoothingGroup,
    Custom(&'s str),
    /// The borrowed form of [`SmoothingVertex`](crate::AttributeSemantic::SmoothingVertex).
    SmoothingVertex,
}

impl<'s> AttributeSemanticRef<'s> {
    /// Returns the controlled namespace of a custom semantic.
    pub fn namespace(self) -> Option<&'s str> {
        match self {
            Self::Custom(name) => name.split_once(':').map(|(namespace, _)| namespace),
            _ => None,
        }
    }

    /// Returns the exact source-local custom name, preserving case and punctuation.
    pub fn local_name(self) -> Option<&'s str> {
        match self {
            Self::Custom(name) => name.split_once(':').map(|(_, local_name)| local_name),
            _ => None,
        }
    }
}

/// The tangent construction convention, including borrowed extension identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TangentBasisRef<'s> {
    Unknown,
    MikkTspace,
    /// Per-triangle UV derivatives followed by normalized Gram-Schmidt orthogonalization.
    TriangleUvDerivative,
    Namespaced {
        name: &'s str,
        version: NonZeroU32,
    },
}

/// The tangent handedness encoding used to reconstruct this attribute's bitangent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TangentEncodingRef<'s> {
    Unknown,
    SignInW,
    Namespaced { name: &'s str, version: NonZeroU32 },
}

/// Allocation-free declarations borrowed from exactly one tangent descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TangentConventionsRef<'s> {
    pub basis: TangentBasisRef<'s>,
    pub encoding: TangentEncodingRef<'s>,
}

/// Typed scalar slices for one attribute. Sparse indices are sorted logical element indices;
/// `default` is one element and `values` contains one element per explicit index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AttributeData<'s> {
    DenseF32 {
        lanes: u8,
        values: &'s [f32],
    },
    DenseF64 {
        lanes: u8,
        values: &'s [f64],
    },
    DenseU32 {
        lanes: u8,
        values: &'s [u32],
    },
    DenseI32 {
        lanes: u8,
        values: &'s [i32],
    },
    SparseF32 {
        lanes: u8,
        logical_count: u32,
        indices: &'s [u32],
        values: &'s [f32],
        default: &'s [f32],
    },
    SparseF64 {
        lanes: u8,
        logical_count: u32,
        indices: &'s [u32],
        values: &'s [f64],
        default: &'s [f64],
    },
    SparseU32 {
        lanes: u8,
        logical_count: u32,
        indices: &'s [u32],
        values: &'s [u32],
        default: &'s [u32],
    },
    SparseI32 {
        lanes: u8,
        logical_count: u32,
        indices: &'s [u32],
        values: &'s [i32],
        default: &'s [i32],
    },
}

/// One logical attribute element borrowed from its original scalar storage.
///
/// The slice contains exactly the attribute's lane count. Sparse elements borrow either their
/// explicit values or the retained default without copying, converting, or normalizing scalars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AttributeElement<'s> {
    F32(&'s [f32]),
    F64(&'s [f64]),
    U32(&'s [u32]),
    I32(&'s [i32]),
}

/// One primitive attribute, borrowing its descriptor and payload from the Scene.
///
/// Descriptor inspection and element reads borrow this view. Returned payloads retain the
/// Scene's lifetime independently of the temporary view used to read them.
#[derive(Clone, Copy)]
pub struct AttributeRef<'s> {
    primitive: PrimitiveRef<'s>,
    local: usize,
    attribute: &'s StoredAttribute,
    names: &'s [u8],
}

impl<'s> AttributeRef<'s> {
    pub fn id(self) -> AttributeId {
        self.primitive.id().attribute(self.local as u32)
    }

    pub fn semantic(&self) -> AttributeSemanticRef<'s> {
        use StoredAttributeSemantic as S;
        match self.attribute.semantic {
            S::Position => AttributeSemanticRef::Position,
            S::Normal => AttributeSemanticRef::Normal,
            S::Tangent => AttributeSemanticRef::Tangent,
            S::Texcoord(set) => AttributeSemanticRef::Texcoord(set),
            S::Color(set) => AttributeSemanticRef::Color(set),
            S::SmoothingGroup => AttributeSemanticRef::SmoothingGroup,
            S::Custom(name) => AttributeSemanticRef::Custom(
                name.get(self.names)
                    .expect("validated attribute semantic name exists"),
            ),
            S::SmoothingVertex => AttributeSemanticRef::SmoothingVertex,
        }
    }
    pub fn metadata_owner(&self) -> super::EntityMetadataOwner {
        super::EntityMetadataOwner::new(
            self.primitive.scene,
            crate::canonical_scene::store::production::CanonicalProfileOwner::Attribute {
                primitive: self.primitive.row as u32,
                local: self.local as u32,
            },
        )
    }
    pub const fn domain(&self) -> AttributeDomain {
        self.attribute.domain
    }
    pub const fn lanes(&self) -> u8 {
        self.attribute.lanes
    }
    /// Number of logical elements, including implicit sparse defaults.
    pub const fn len(&self) -> usize {
        self.attribute.element_count as usize
    }
    pub const fn is_empty(&self) -> bool {
        self.attribute.element_count == 0
    }
    /// Returns explicit declarations for Tangent; other attribute semantics return `None`.
    pub fn tangent_conventions(&self) -> Option<TangentConventionsRef<'s>> {
        self.attribute
            .tangent_conventions
            .map(|conventions| TangentConventionsRef {
                basis: match conventions.basis {
                    StoredTangentBasis::Unknown => TangentBasisRef::Unknown,
                    StoredTangentBasis::MikkTspace => TangentBasisRef::MikkTspace,
                    StoredTangentBasis::TriangleUvDerivative => {
                        TangentBasisRef::TriangleUvDerivative
                    }
                    StoredTangentBasis::Namespaced { name, version } => {
                        TangentBasisRef::Namespaced {
                            name: name
                                .get(self.names)
                                .expect("validated tangent basis name exists"),
                            version,
                        }
                    }
                },
                encoding: match conventions.encoding {
                    StoredTangentEncoding::Unknown => TangentEncodingRef::Unknown,
                    StoredTangentEncoding::SignInW => TangentEncodingRef::SignInW,
                    StoredTangentEncoding::Namespaced { name, version } => {
                        TangentEncodingRef::Namespaced {
                            name: name
                                .get(self.names)
                                .expect("validated tangent encoding name exists"),
                            version,
                        }
                    }
                },
            })
    }

    pub fn data(&self) -> AttributeData<'s> {
        use StoredAttributePayload as P;
        let lanes = self.attribute.lanes;
        let count = self.attribute.element_count;
        match self.attribute.payload.as_ref() {
            P::DenseF32(values) => AttributeData::DenseF32 { lanes, values },
            P::DenseF64(values) => AttributeData::DenseF64 { lanes, values },
            P::DenseU32(values) => AttributeData::DenseU32 { lanes, values },
            P::DenseI32(values) => AttributeData::DenseI32 { lanes, values },
            P::SparseF32 {
                values,
                indices,
                default,
            } => AttributeData::SparseF32 {
                lanes,
                logical_count: count,
                indices,
                values,
                default,
            },
            P::SparseF64 {
                values,
                indices,
                default,
            } => AttributeData::SparseF64 {
                lanes,
                logical_count: count,
                indices,
                values,
                default,
            },
            P::SparseU32 {
                values,
                indices,
                default,
            } => AttributeData::SparseU32 {
                lanes,
                logical_count: count,
                indices,
                values,
                default,
            },
            P::SparseI32 {
                values,
                indices,
                default,
            } => AttributeData::SparseI32 {
                lanes,
                logical_count: count,
                indices,
                values,
                default,
            },
        }
    }

    /// Borrows one logical element in O(1) for dense data or O(log explicit count) for sparse data.
    ///
    /// Returns `None` outside the logical element range. Sparse defaults and explicit values
    /// retain their original source slices even when their scalar values are equal. Use
    /// [`Self::data`] to inspect the authored dense/sparse representation and explicit indices.
    /// The descriptor is borrowed for the read; returned slices borrow the Scene and may outlive
    /// a temporary attribute view.
    pub fn element(&self, index: usize) -> Option<AttributeElement<'s>> {
        if index >= self.len() {
            return None;
        }
        use StoredAttributePayload as P;
        let lanes = self.attribute.lanes;
        match self.attribute.payload.as_ref() {
            P::DenseF32(values) => dense_element(values, lanes, index).map(AttributeElement::F32),
            P::DenseF64(values) => dense_element(values, lanes, index).map(AttributeElement::F64),
            P::DenseU32(values) => dense_element(values, lanes, index).map(AttributeElement::U32),
            P::DenseI32(values) => dense_element(values, lanes, index).map(AttributeElement::I32),
            P::SparseF32 {
                indices,
                values,
                default,
            } => sparse_element(indices, values, default, lanes, index).map(AttributeElement::F32),
            P::SparseF64 {
                indices,
                values,
                default,
            } => sparse_element(indices, values, default, lanes, index).map(AttributeElement::F64),
            P::SparseU32 {
                indices,
                values,
                default,
            } => sparse_element(indices, values, default, lanes, index).map(AttributeElement::U32),
            P::SparseI32 {
                indices,
                values,
                default,
            } => sparse_element(indices, values, default, lanes, index).map(AttributeElement::I32),
        }
    }
}

impl fmt::Debug for AttributeRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttributeRef")
            .field("metadata_owner", &self.metadata_owner())
            .field("semantic", &self.semantic())
            .field("tangent_conventions", &self.tangent_conventions())
            .field("domain", &self.domain())
            .field("lanes", &self.lanes())
            .field("count", &self.len())
            .field("data", &self.data())
            .finish()
    }
}

fn dense_element<T>(values: &[T], lanes: u8, index: usize) -> Option<&[T]> {
    let lanes = usize::from(lanes);
    let start = index.checked_mul(lanes)?;
    values.get(start..start.checked_add(lanes)?)
}

fn sparse_element<'s, T>(
    indices: &[u32],
    values: &'s [T],
    default: &'s [T],
    lanes: u8,
    index: usize,
) -> Option<&'s [T]> {
    match indices.binary_search(&u32::try_from(index).ok()?) {
        Ok(explicit) => dense_element(values, lanes, explicit),
        Err(_) => Some(default),
    }
}

/// A logical mesh with an ordered primitive range, independent of its placements.
#[derive(Clone, Copy)]
pub struct LogicalMeshRef<'s> {
    scene: &'s ValidatedScene,
    index: usize,
}

impl<'s> LogicalMeshRef<'s> {
    pub fn metadata_owner(self) -> super::EntityMetadataOwner {
        super::EntityMetadataOwner::new(
            self.scene,
            crate::canonical_scene::store::production::CanonicalProfileOwner::LogicalMesh(
                self.index as u32,
            ),
        )
    }
    pub(super) const fn scene(self) -> &'s ValidatedScene {
        self.scene
    }

    pub(super) const fn at(scene: &'s ValidatedScene, index: usize) -> Self {
        Self { scene, index }
    }

    fn read(self) -> &'s StoredLogicalMesh {
        &tables(self.scene).logical_meshes()[self.index]
    }
    pub fn id(self) -> LogicalMeshId {
        LogicalMeshId::new(self.scene.generation(), self.index as u32)
    }
    /// Zero-based index in this scene's mesh order.
    pub const fn index_in_scene(self) -> usize {
        self.index
    }
    pub fn name(self) -> Option<&'s str> {
        self.read().name.map(|name| {
            name.get(tables(self.scene).names())
                .expect("validated logical mesh name exists")
        })
    }
    pub fn primitive_count(self) -> usize {
        self.read().primitives.len()
    }
    /// Range in the order obtained by visiting this scene's meshes and their primitives.
    pub fn primitive_range_in_scene(self) -> Range<usize> {
        let range = self.read().primitives;
        range.start()..range.start() + range.len()
    }
    pub fn primitives(
        self,
    ) -> impl ExactSizeIterator<Item = PrimitiveRef<'s>> + DoubleEndedIterator + Clone + 's {
        self.primitive_range_in_scene()
            .enumerate()
            .map(move |(local, row)| PrimitiveRef {
                scene: self.scene,
                mesh: self.index,
                row,
                local,
            })
    }
    pub fn primitive(self, id: PrimitiveId) -> Result<PrimitiveRef<'s>, SceneLookupError> {
        let mesh = self.read();
        if id.generation() == self.scene.generation() && id.logical_mesh() != self.id() {
            return Err(SceneLookupError::OwnerMismatch {
                kind: SceneEntityKind::Primitive,
                expected: self.id(),
                actual: id.logical_mesh(),
            });
        }
        let local = checked_index(
            self.scene,
            SceneEntityKind::Primitive,
            id.generation(),
            id.local(),
            mesh.primitives.len(),
        )?;
        Ok(PrimitiveRef {
            scene: self.scene,
            mesh: self.index,
            row: mesh.primitives.start() + local,
            local,
        })
    }
}

/// One primitive; topology and domain-specific attributes retain their authored meaning.
///
/// Payload borrows cannot outlive their owning Scene:
///
/// ```compile_fail,E0515
/// use baozi_core::{AttributeData, ValidatedScene};
///
/// fn escape_positions(scene: ValidatedScene) -> &'static [f32] {
///     let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
///     let AttributeData::DenseF32 { values, .. } = primitive.positions().unwrap().data() else {
///         panic!("expected F32 positions")
///     };
///     values
/// }
/// ```
#[derive(Clone, Copy)]
pub struct PrimitiveRef<'s> {
    scene: &'s ValidatedScene,
    mesh: usize,
    row: usize,
    local: usize,
}

impl<'s> PrimitiveRef<'s> {
    pub fn metadata_owner(self) -> super::EntityMetadataOwner {
        super::EntityMetadataOwner::new(
            self.scene,
            crate::canonical_scene::store::production::CanonicalProfileOwner::Primitive(
                self.row as u32,
            ),
        )
    }
    pub(super) const fn scene(self) -> &'s ValidatedScene {
        self.scene
    }

    pub(super) const fn row(self) -> usize {
        self.row
    }

    fn read(self) -> &'s StoredPrimitive {
        &tables(self.scene).primitives()[self.row]
    }
    pub fn id(self) -> PrimitiveId {
        PrimitiveId::new(
            LogicalMeshId::new(self.scene.generation(), self.mesh as u32),
            self.local as u32,
        )
    }
    pub fn mesh(self) -> LogicalMeshRef<'s> {
        LogicalMeshRef::at(self.scene, self.mesh)
    }
    /// Zero-based index within the owning logical mesh's primitive order.
    pub const fn index_in_mesh(self) -> usize {
        self.local
    }
    pub fn topology(self) -> TopologyKind {
        self.read().topology
    }
    pub fn vertex_count(self) -> u32 {
        self.read().vertex_count
    }
    pub fn corner_count(self) -> u32 {
        self.read().corner_count
    }
    pub fn face_count(self) -> u32 {
        self.read().face_count
    }
    /// Absent indices denote the validated implicit index stream; authored emptiness is preserved.
    pub fn indices(self) -> Option<&'s [u32]> {
        self.read().indices()
    }
    /// Number of corners in each polygon face, present only for polygon topology.
    pub fn polygon_face_sizes(self) -> Option<&'s [u32]> {
        self.read().polygon_face_sizes()
    }
    /// Reads the complete authored/implicit/unspecified assignment without allocating.
    pub fn material_assignment(self) -> crate::MaterialAssignment<super::MaterialRef<'s>> {
        self.read()
            .material
            .map(|index| super::MaterialRef::at(self.scene, index as usize))
    }
    pub fn authored_material(self) -> Option<super::MaterialRef<'s>> {
        self.material_assignment().authored()
    }
    pub fn effective_material(self) -> Option<super::MaterialRef<'s>> {
        self.material_assignment().effective()
    }
    pub fn attributes(
        self,
    ) -> impl ExactSizeIterator<Item = AttributeRef<'s>> + DoubleEndedIterator + Clone + 's {
        let owner = self.read();
        let primary = owner.primary();
        let primary_end = usize::from(owner.position().is_some()) + primary.attributes().len();
        let primary_names = primary.names();
        let secondary_names = owner
            .secondary()
            .map_or(&[][..], |block| block.as_ref().names());
        owner
            .attributes()
            .into_iter()
            .enumerate()
            .map(move |(local, attribute)| AttributeRef {
                primitive: self,
                local,
                attribute,
                names: if local < primary_end {
                    primary_names
                } else {
                    secondary_names
                },
            })
    }

    /// Borrows Position, Normal and Tangent fields in their canonical attribute order.
    pub fn spatial_attributes(
        self,
    ) -> impl ExactSizeIterator<Item = AttributeRef<'s>> + DoubleEndedIterator + Clone + 's {
        let owner = self.read();
        let names = owner.primary().names();
        owner
            .spatial_attributes()
            .enumerate()
            .map(move |(local, attribute)| AttributeRef {
                primitive: self,
                local,
                attribute,
                names,
            })
    }

    /// Looks up an exact semantic/domain pair without copying its values.
    /// Position is stored directly. Normal and Tangent search the bounded primary block.
    pub fn attribute(
        self,
        semantic: AttributeSemanticRef<'_>,
        domain: AttributeDomain,
    ) -> Option<AttributeRef<'s>> {
        if matches!(semantic, AttributeSemanticRef::Position) {
            return if domain == AttributeDomain::Vertex {
                self.positions()
            } else {
                None
            };
        }
        let owner = self.read();
        let position_count = usize::from(owner.position().is_some());
        let (block, offset) = match semantic {
            AttributeSemanticRef::Normal | AttributeSemanticRef::Tangent => {
                (owner.primary(), position_count)
            }
            _ => (
                owner.secondary()?.as_ref(),
                position_count + owner.primary().attributes().len(),
            ),
        };
        let names = if matches!(semantic, AttributeSemanticRef::Custom(_)) {
            block.names()
        } else {
            &[]
        };
        let local = block
            .attributes()
            .binary_search_by(|attribute| {
                compare_attribute_semantic(attribute.semantic, semantic, names)
                    .then_with(|| attribute.domain.cmp(&domain))
            })
            .ok()?;
        Some(AttributeRef {
            primitive: self,
            local: offset + local,
            attribute: &block.attributes()[local],
            names: block.names(),
        })
    }
    /// Returns the Vertex-domain position attribute.
    pub fn positions(self) -> Option<AttributeRef<'s>> {
        Some(AttributeRef {
            primitive: self,
            local: 0,
            attribute: self.read().position()?,
            names: &[],
        })
    }
    /// Returns the normal attribute in the requested domain.
    pub fn normals(self, domain: AttributeDomain) -> Option<AttributeRef<'s>> {
        self.attribute(AttributeSemanticRef::Normal, domain)
    }
    /// Returns the texture-coordinate set in the requested domain.
    pub fn texcoords(self, set: u32, domain: AttributeDomain) -> Option<AttributeRef<'s>> {
        self.attribute(AttributeSemanticRef::Texcoord(set), domain)
    }
}

fn compare_attribute_semantic(
    stored: StoredAttributeSemantic,
    requested: AttributeSemanticRef<'_>,
    names: &[u8],
) -> Ordering {
    use AttributeSemanticKind as K;
    use AttributeSemanticRef as R;
    use StoredAttributeSemantic as S;

    let stored_kind = match stored {
        S::Position => K::Position,
        S::Normal => K::Normal,
        S::Tangent => K::Tangent,
        S::Texcoord(_) => K::Texcoord,
        S::Color(_) => K::Color,
        S::SmoothingGroup => K::SmoothingGroup,
        S::Custom(_) => K::Custom,
        S::SmoothingVertex => K::SmoothingVertex,
    };
    let requested_kind = match requested {
        R::Position => K::Position,
        R::Normal => K::Normal,
        R::Tangent => K::Tangent,
        R::Texcoord(_) => K::Texcoord,
        R::Color(_) => K::Color,
        R::SmoothingGroup => K::SmoothingGroup,
        R::Custom(_) => K::Custom,
        R::SmoothingVertex => K::SmoothingVertex,
    };
    stored_kind
        .cmp(&requested_kind)
        .then_with(|| match (stored, requested) {
            (S::Texcoord(stored), R::Texcoord(requested))
            | (S::Color(stored), R::Color(requested)) => stored.cmp(&requested),
            (S::Custom(stored), R::Custom(requested)) => stored
                .get(names)
                .expect("validated attribute semantic name exists")
                .as_bytes()
                .cmp(requested.as_bytes()),
            _ => Ordering::Equal,
        })
}

/// One mesh placement. Following its node or mesh does not allocate or repeat lookup checks.
#[derive(Clone, Copy)]
pub struct MeshInstanceRef<'s> {
    scene: &'s ValidatedScene,
    index: usize,
}

impl<'s> MeshInstanceRef<'s> {
    pub fn metadata_owner(self) -> super::EntityMetadataOwner {
        super::EntityMetadataOwner::new(
            self.scene,
            crate::canonical_scene::store::production::CanonicalProfileOwner::MeshInstance(
                self.index as u32,
            ),
        )
    }
    pub(super) const fn scene(self) -> &'s ValidatedScene {
        self.scene
    }

    fn read(self) -> &'s StoredMeshInstance {
        &tables(self.scene).mesh_instances()[self.index]
    }
    pub fn id(self) -> MeshInstanceId {
        MeshInstanceId::new(self.scene.generation(), self.index as u32)
    }
    pub fn node(self) -> super::NodeRef<'s> {
        let index = (self.read().owner_node.0 as usize)
            .checked_sub(1)
            .expect("synthetic root cannot own a validated mesh instance");
        super::NodeRef::at(self.scene, index)
    }
    pub fn mesh(self) -> LogicalMeshRef<'s> {
        LogicalMeshRef::at(self.scene, self.read().logical_mesh.0 as usize)
    }
}

impl fmt::Debug for LogicalMeshRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogicalMeshRef")
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}
impl fmt::Debug for PrimitiveRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrimitiveRef")
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}
impl fmt::Debug for MeshInstanceRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MeshInstanceRef")
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}

impl ValidatedScene {
    /// Returns the actual topology kinds without traversing the Scene's primitives.
    #[inline]
    pub fn topologies(&self) -> crate::PrimitiveTopologies {
        self.as_node_scene()
            .read_geometry()
            .primitives()
            .topologies()
    }

    pub fn mesh_count(&self) -> usize {
        self.as_node_scene().read_geometry().logical_meshes().len()
    }
    pub fn primitive_count(&self) -> usize {
        self.as_node_scene().read_geometry().primitives().len()
    }
    pub fn attribute_count(&self) -> usize {
        self.as_node_scene().read_geometry().attribute_count()
    }
    pub fn mesh_instance_count(&self) -> usize {
        self.as_node_scene().read_geometry().mesh_instances().len()
    }
    pub fn meshes(
        &self,
    ) -> impl ExactSizeIterator<Item = LogicalMeshRef<'_>> + DoubleEndedIterator + Clone {
        (0..self.mesh_count()).map(|index| LogicalMeshRef::at(self, index))
    }
    pub fn mesh_instances(
        &self,
    ) -> impl ExactSizeIterator<Item = MeshInstanceRef<'_>> + DoubleEndedIterator + Clone {
        (0..self.mesh_instance_count()).map(|index| MeshInstanceRef { scene: self, index })
    }
    pub fn mesh(&self, id: LogicalMeshId) -> Result<LogicalMeshRef<'_>, SceneLookupError> {
        let index = checked_index(
            self,
            SceneEntityKind::LogicalMesh,
            id.generation(),
            id.index(),
            self.mesh_count(),
        )?;
        Ok(LogicalMeshRef::at(self, index))
    }
    pub fn primitive(&self, id: PrimitiveId) -> Result<PrimitiveRef<'_>, SceneLookupError> {
        checked_index(
            self,
            SceneEntityKind::Primitive,
            id.generation(),
            id.logical_mesh().index(),
            self.mesh_count(),
        )?;
        self.mesh(id.logical_mesh())?.primitive(id)
    }
    /// Resolves a field through its generation-qualified primitive and local position.
    pub fn attribute(&self, id: AttributeId) -> Result<AttributeRef<'_>, SceneLookupError> {
        let primitive = self.primitive(id.primitive())?;
        let owner = primitive.read();
        let local = checked_index(
            self,
            SceneEntityKind::Attribute,
            id.generation(),
            id.local(),
            owner.attributes().len(),
        )?;
        let (attribute, names) = owner
            .attribute(local)
            .expect("validated attribute row exists");
        Ok(AttributeRef {
            primitive,
            local,
            attribute,
            names,
        })
    }
    pub fn mesh_instance(
        &self,
        id: MeshInstanceId,
    ) -> Result<MeshInstanceRef<'_>, SceneLookupError> {
        let index = checked_index(
            self,
            SceneEntityKind::MeshInstance,
            id.generation(),
            id.index(),
            self.mesh_instance_count(),
        )?;
        Ok(MeshInstanceRef { scene: self, index })
    }
}
