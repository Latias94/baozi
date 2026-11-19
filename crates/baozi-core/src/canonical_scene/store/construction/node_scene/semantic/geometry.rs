use std::num::NonZeroU32;

use crate::attribute::AttributeDomain;
use crate::canonical_scene::store::typed_storage::{
    GeometryStorage, StoredAttributePayload, StoredAttributeSemantic, StoredTangentBasis,
    StoredTangentEncoding,
};
use crate::geometry::TopologyKind;

use super::{NodeSceneSemanticError, NodeSceneSemanticResult, invariant};

#[cfg(test)]
mod tests;

/// Borrowed actual geometry tables; no record decoding or immutable projection allocation.
#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct NodeSceneGeometryTables<'scene> {
    storage: &'scene GeometryStorage,
}

impl<'scene> NodeSceneGeometryTables<'scene> {
    pub(in crate::canonical_scene::store) const fn new(storage: &'scene GeometryStorage) -> Self {
        Self { storage }
    }

    pub(super) fn logical_mesh_count(&self) -> usize {
        self.storage.logical_meshes().len()
    }
    pub(super) fn primitive_count(&self) -> usize {
        self.storage.primitives().len()
    }
    pub(super) fn attribute_count(&self) -> usize {
        self.storage.attribute_count()
    }
    pub(super) fn mesh_instance_count(&self) -> usize {
        self.storage.mesh_instances().len()
    }

    pub(super) const fn into_cursor(self) -> NodeSceneGeometryCursor<'scene> {
        NodeSceneGeometryCursor {
            tables: self,
            phase: GeometryCursorPhase::LogicalMeshes,
            next_logical_mesh: 0,
            next_primitive: 0,
            primitive_attribute_offset: 0,
            next_attribute: 0,
            attribute_primitive: 0,
            attribute_local: 0,
            next_mesh_instance: 0,
        }
    }

    pub(in crate::canonical_scene::store) fn logical_mesh_at(
        self,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneGeometryLogicalMesh<'scene>> {
        let mesh = self
            .storage
            .logical_meshes()
            .get(row)
            .ok_or_else(|| invariant("logical-mesh row is absent"))?;
        let name = mesh
            .name
            .map(|range| {
                range
                    .get(self.storage.names())
                    .ok_or_else(|| invariant("logical-mesh name range is unavailable"))
            })
            .transpose()?;
        Ok(NodeSceneGeometryLogicalMesh {
            source_index: row,
            name,
            primitive_offset: mesh.primitives.start(),
            primitive_count: mesh.primitives.len(),
        })
    }

    fn primitive_at(
        self,
        row: usize,
        attribute_offset: usize,
    ) -> NodeSceneSemanticResult<NodeSceneGeometryPrimitive<'scene>> {
        let primitive = self
            .storage
            .primitives()
            .get(row)
            .ok_or_else(|| invariant("primitive row is absent"))?;
        let shape = primitive.view();
        let polygon_boundaries = primitive
            .polygon_face_sizes()
            .map(NodeSceneGeometryLeafCursor::new);
        let indices = primitive.indices().map(NodeSceneGeometryLeafCursor::new);
        Ok(NodeSceneGeometryPrimitive {
            source_index: row,
            topology: shape.topology,
            vertex_count: shape.vertex_count,
            corner_count: shape.corner_count,
            face_count: shape.face_count,
            polygon_boundaries_present: polygon_boundaries.is_some(),
            polygon_boundary_count: polygon_boundaries
                .as_ref()
                .map_or(0, |values| values.declared_count()),
            polygon_boundaries,
            indices_present: indices.is_some(),
            index_count: indices.as_ref().map_or(0, |values| values.declared_count()),
            indices,
            material: shape.material.map(|index| index as usize),
            attribute_offset,
            attribute_count: primitive.attributes().len(),
        })
    }

    fn attribute_at(
        self,
        primitive: usize,
        local: usize,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneGeometryAttribute<'scene>> {
        let primitive = self
            .storage
            .primitives()
            .get(primitive)
            .ok_or_else(|| invariant("attribute primitive is absent"))?;
        let (attribute, names) = primitive
            .attribute(local)
            .ok_or_else(|| invariant("attribute row is absent"))?;
        let semantic = match attribute.semantic {
            StoredAttributeSemantic::Position => NodeSceneGeometryAttributeSemantic::Position,
            StoredAttributeSemantic::Normal => NodeSceneGeometryAttributeSemantic::Normal,
            StoredAttributeSemantic::Tangent => NodeSceneGeometryAttributeSemantic::Tangent,
            StoredAttributeSemantic::Texcoord(set) => {
                NodeSceneGeometryAttributeSemantic::Texcoord(set)
            }
            StoredAttributeSemantic::Color(set) => NodeSceneGeometryAttributeSemantic::Color(set),
            StoredAttributeSemantic::SmoothingGroup => {
                NodeSceneGeometryAttributeSemantic::SmoothingGroup
            }
            StoredAttributeSemantic::Custom(range) => NodeSceneGeometryAttributeSemantic::Custom(
                range
                    .get(names)
                    .ok_or_else(|| invariant("attribute semantic name is unavailable"))?,
            ),
            StoredAttributeSemantic::SmoothingVertex => {
                NodeSceneGeometryAttributeSemantic::SmoothingVertex
            }
        };
        let tangent_conventions = attribute
            .tangent_conventions
            .map(|conventions| -> NodeSceneSemanticResult<_> {
                Ok(NodeSceneGeometryTangentConventions {
                    basis: match conventions.basis {
                        StoredTangentBasis::Unknown => NodeSceneGeometryTangentBasis::Unknown,
                        StoredTangentBasis::MikkTspace => NodeSceneGeometryTangentBasis::MikkTspace,
                        StoredTangentBasis::TriangleUvDerivative => {
                            NodeSceneGeometryTangentBasis::TriangleUvDerivative
                        }
                        StoredTangentBasis::Namespaced { name, version } => {
                            NodeSceneGeometryTangentBasis::Namespaced {
                                name: name.get(names).ok_or_else(|| {
                                    invariant("tangent basis schema name is unavailable")
                                })?,
                                version,
                            }
                        }
                    },
                    encoding: match conventions.encoding {
                        StoredTangentEncoding::Unknown => NodeSceneGeometryTangentEncoding::Unknown,
                        StoredTangentEncoding::SignInW => NodeSceneGeometryTangentEncoding::SignInW,
                        StoredTangentEncoding::Namespaced { name, version } => {
                            NodeSceneGeometryTangentEncoding::Namespaced {
                                name: name.get(names).ok_or_else(|| {
                                    invariant("tangent encoding schema name is unavailable")
                                })?,
                                version,
                            }
                        }
                    },
                })
            })
            .transpose()?;
        use NodeSceneGeometryAttributePayload as P;
        use NodeSceneGeometryScalarKind as S;
        let stored_payload = attribute.payload.as_ref();
        let (payload, scalar_kind, sparse, explicit_count, scalar_count) = match stored_payload {
            StoredAttributePayload::DenseF32(values) => (
                P::DenseF32 {
                    values: NodeSceneGeometryLeafCursor::new(values),
                },
                S::F32,
                false,
                attribute.element_count as usize,
                values.len(),
            ),
            StoredAttributePayload::DenseF64(values) => (
                P::DenseF64 {
                    values: NodeSceneGeometryLeafCursor::new(values),
                },
                S::F64,
                false,
                attribute.element_count as usize,
                values.len(),
            ),
            StoredAttributePayload::DenseU32(values) => (
                P::DenseU32 {
                    values: NodeSceneGeometryLeafCursor::new(values),
                },
                S::U32,
                false,
                attribute.element_count as usize,
                values.len(),
            ),
            StoredAttributePayload::DenseI32(values) => (
                P::DenseI32 {
                    values: NodeSceneGeometryLeafCursor::new(values),
                },
                S::I32,
                false,
                attribute.element_count as usize,
                values.len(),
            ),
            StoredAttributePayload::SparseF32 {
                indices,
                values,
                default,
            } => (
                P::SparseF32 {
                    indices: NodeSceneGeometryLeafCursor::new(indices),
                    values: NodeSceneGeometryLeafCursor::new(values),
                    default: NodeSceneGeometryLeafCursor::new(default),
                },
                S::F32,
                true,
                indices.len(),
                values
                    .len()
                    .checked_add(default.len())
                    .ok_or_else(|| invariant("attribute scalar count overflows"))?,
            ),
            StoredAttributePayload::SparseF64 {
                indices,
                values,
                default,
            } => (
                P::SparseF64 {
                    indices: NodeSceneGeometryLeafCursor::new(indices),
                    values: NodeSceneGeometryLeafCursor::new(values),
                    default: NodeSceneGeometryLeafCursor::new(default),
                },
                S::F64,
                true,
                indices.len(),
                values
                    .len()
                    .checked_add(default.len())
                    .ok_or_else(|| invariant("attribute scalar count overflows"))?,
            ),
            StoredAttributePayload::SparseU32 {
                indices,
                values,
                default,
            } => (
                P::SparseU32 {
                    indices: NodeSceneGeometryLeafCursor::new(indices),
                    values: NodeSceneGeometryLeafCursor::new(values),
                    default: NodeSceneGeometryLeafCursor::new(default),
                },
                S::U32,
                true,
                indices.len(),
                values
                    .len()
                    .checked_add(default.len())
                    .ok_or_else(|| invariant("attribute scalar count overflows"))?,
            ),
            StoredAttributePayload::SparseI32 {
                indices,
                values,
                default,
            } => (
                P::SparseI32 {
                    indices: NodeSceneGeometryLeafCursor::new(indices),
                    values: NodeSceneGeometryLeafCursor::new(values),
                    default: NodeSceneGeometryLeafCursor::new(default),
                },
                S::I32,
                true,
                indices.len(),
                values
                    .len()
                    .checked_add(default.len())
                    .ok_or_else(|| invariant("attribute scalar count overflows"))?,
            ),
        };
        Ok(NodeSceneGeometryAttribute {
            source_index: row,
            semantic,
            tangent_conventions,
            domain: attribute.domain,
            scalar_kind,
            lanes: attribute.lanes,
            normalization: NodeSceneGeometryNormalization::None,
            payload_kind: if sparse {
                NodeSceneGeometryPayloadKind::Sparse
            } else {
                NodeSceneGeometryPayloadKind::Dense
            },
            element_count: attribute.element_count,
            explicit_element_count: u32::try_from(explicit_count)
                .map_err(|_| invariant("attribute explicit count overflows"))?,
            canonical_scalar_count: u64::try_from(scalar_count)
                .map_err(|_| invariant("attribute scalar count overflows"))?,
            payload,
        })
    }

    pub(in crate::canonical_scene::store) fn mesh_instance_at(
        self,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneGeometryMeshInstance> {
        let instance = self
            .storage
            .mesh_instances()
            .get(row)
            .ok_or_else(|| invariant("mesh-instance row is absent"))?;
        Ok(NodeSceneGeometryMeshInstance {
            source_index: row,
            owner_node: (instance.owner_node.0 as usize)
                .checked_sub(1)
                .ok_or_else(|| invariant("synthetic root cannot own a mesh instance"))?,
            logical_mesh: instance.logical_mesh.0 as usize,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum GeometryCursorPhase {
    LogicalMeshes,
    Primitives,
    Attributes,
    MeshInstances,
}

pub(in crate::canonical_scene::store) struct NodeSceneGeometryCursor<'scene> {
    tables: NodeSceneGeometryTables<'scene>,
    phase: GeometryCursorPhase,
    next_logical_mesh: usize,
    next_primitive: usize,
    primitive_attribute_offset: usize,
    next_attribute: usize,
    attribute_primitive: usize,
    attribute_local: usize,
    next_mesh_instance: usize,
}

impl<'scene> NodeSceneGeometryCursor<'scene> {
    pub(in crate::canonical_scene::store) fn logical_mesh_count(&self) -> usize {
        self.tables.storage.logical_meshes().len()
    }
    pub(in crate::canonical_scene::store) fn primitive_count(&self) -> usize {
        self.tables.storage.primitives().len()
    }
    pub(in crate::canonical_scene::store) fn attribute_count(&self) -> usize {
        self.tables.storage.attribute_count()
    }
    pub(in crate::canonical_scene::store) fn mesh_instance_count(&self) -> usize {
        self.tables.storage.mesh_instances().len()
    }
    pub(in crate::canonical_scene::store) fn next_logical_mesh(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneGeometryLogicalMesh<'scene>>> {
        self.enter_phase(GeometryCursorPhase::LogicalMeshes)?;
        if self.next_logical_mesh == self.logical_mesh_count() {
            return Ok(None);
        }
        let row = self.tables.logical_mesh_at(self.next_logical_mesh)?;
        self.next_logical_mesh += 1;
        Ok(Some(row))
    }
    pub(in crate::canonical_scene::store) fn next_primitive(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneGeometryPrimitive<'scene>>> {
        self.enter_phase(GeometryCursorPhase::Primitives)?;
        if self.next_primitive == self.primitive_count() {
            return Ok(None);
        }
        let row = self
            .tables
            .primitive_at(self.next_primitive, self.primitive_attribute_offset)?;
        self.primitive_attribute_offset = self
            .primitive_attribute_offset
            .checked_add(row.attribute_count())
            .ok_or_else(|| invariant("primitive attribute offset overflows"))?;
        self.next_primitive += 1;
        Ok(Some(row))
    }
    pub(in crate::canonical_scene::store) fn next_attribute<E: From<NodeSceneSemanticError>>(
        &mut self,
        mut observe: impl FnMut() -> Result<(), E>,
    ) -> Result<Option<NodeSceneGeometryAttribute<'scene>>, E> {
        self.enter_phase(GeometryCursorPhase::Attributes)?;
        if self.next_attribute == self.attribute_count() {
            return Ok(None);
        }
        while let Some(primitive) = self
            .tables
            .storage
            .primitives()
            .get(self.attribute_primitive)
        {
            if primitive.attributes().is_empty() {
                observe()?;
            }
            if self.attribute_local < primitive.attributes().len() {
                let row = self.tables.attribute_at(
                    self.attribute_primitive,
                    self.attribute_local,
                    self.next_attribute,
                )?;
                self.attribute_local += 1;
                self.next_attribute += 1;
                return Ok(Some(row));
            }
            self.attribute_primitive += 1;
            self.attribute_local = 0;
        }
        Err(invariant("attribute row is absent").into())
    }
    pub(in crate::canonical_scene::store) fn next_mesh_instance(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneGeometryMeshInstance>> {
        self.enter_phase(GeometryCursorPhase::MeshInstances)?;
        if self.next_mesh_instance == self.mesh_instance_count() {
            return Ok(None);
        }
        let row = self.tables.mesh_instance_at(self.next_mesh_instance)?;
        self.next_mesh_instance += 1;
        Ok(Some(row))
    }
    pub(in crate::canonical_scene::store) fn finish(self) -> NodeSceneSemanticResult<()> {
        if [
            self.next_logical_mesh,
            self.next_primitive,
            self.next_attribute,
            self.next_mesh_instance,
        ] != [
            self.logical_mesh_count(),
            self.primitive_count(),
            self.attribute_count(),
            self.mesh_instance_count(),
        ] {
            return Err(invariant(
                "geometry cursor ended before its proof-qualified counts",
            ));
        }
        Ok(())
    }
    fn enter_phase(&mut self, target: GeometryCursorPhase) -> NodeSceneSemanticResult<()> {
        if target < self.phase
            || (target >= GeometryCursorPhase::Primitives
                && self.next_logical_mesh != self.logical_mesh_count())
            || (target >= GeometryCursorPhase::Attributes
                && self.next_primitive != self.primitive_count())
            || (target >= GeometryCursorPhase::MeshInstances
                && self.next_attribute != self.attribute_count())
        {
            return Err(invariant(
                "geometry cursor must exhaust its tables in order",
            ));
        }
        self.phase = target;
        Ok(())
    }
}

/// One logical mesh and its exact primitive range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct NodeSceneGeometryLogicalMesh<'scene> {
    source_index: usize,
    name: Option<&'scene str>,
    primitive_offset: usize,
    primitive_count: usize,
}

impl<'scene> NodeSceneGeometryLogicalMesh<'scene> {
    pub(in crate::canonical_scene::store) const fn source_index(self) -> usize {
        self.source_index
    }

    pub(in crate::canonical_scene::store) const fn primitive_offset(self) -> usize {
        self.primitive_offset
    }

    pub(in crate::canonical_scene::store) const fn name(self) -> Option<&'scene str> {
        self.name
    }

    pub(in crate::canonical_scene::store) const fn primitive_count(self) -> usize {
        self.primitive_count
    }
}

/// One primitive row with lazily resolved, presence-preserving payload leaves.
#[must_use = "the primitive payload cursors must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) struct NodeSceneGeometryPrimitive<'scene> {
    source_index: usize,
    topology: TopologyKind,
    vertex_count: u32,
    corner_count: u32,
    face_count: u32,
    polygon_boundaries_present: bool,
    polygon_boundary_count: usize,
    polygon_boundaries: Option<NodeSceneGeometryU32Cursor<'scene>>,
    indices_present: bool,
    index_count: usize,
    indices: Option<NodeSceneGeometryU32Cursor<'scene>>,
    material: crate::MaterialAssignment<usize>,
    attribute_offset: usize,
    attribute_count: usize,
}

impl<'scene> NodeSceneGeometryPrimitive<'scene> {
    pub(in crate::canonical_scene::store) const fn source_index(&self) -> usize {
        self.source_index
    }

    pub(in crate::canonical_scene::store) const fn topology(&self) -> TopologyKind {
        self.topology
    }

    pub(in crate::canonical_scene::store) const fn vertex_count(&self) -> u32 {
        self.vertex_count
    }

    pub(in crate::canonical_scene::store) const fn corner_count(&self) -> u32 {
        self.corner_count
    }

    pub(in crate::canonical_scene::store) const fn face_count(&self) -> u32 {
        self.face_count
    }

    pub(in crate::canonical_scene::store) const fn polygon_boundaries_present(&self) -> bool {
        self.polygon_boundaries_present
    }

    pub(in crate::canonical_scene::store) const fn polygon_boundary_count(&self) -> usize {
        self.polygon_boundary_count
    }

    pub(in crate::canonical_scene::store) fn take_polygon_boundaries(
        &mut self,
    ) -> Option<NodeSceneGeometryU32Cursor<'scene>> {
        self.polygon_boundaries.take()
    }

    pub(in crate::canonical_scene::store) const fn indices_present(&self) -> bool {
        self.indices_present
    }

    pub(in crate::canonical_scene::store) const fn index_count(&self) -> usize {
        self.index_count
    }

    pub(in crate::canonical_scene::store) fn take_indices(
        &mut self,
    ) -> Option<NodeSceneGeometryU32Cursor<'scene>> {
        self.indices.take()
    }

    pub(in crate::canonical_scene::store) const fn material_assignment(
        &self,
    ) -> crate::MaterialAssignment<usize> {
        self.material
    }

    pub(in crate::canonical_scene::store) const fn attribute_offset(&self) -> usize {
        self.attribute_offset
    }

    pub(in crate::canonical_scene::store) const fn attribute_count(&self) -> usize {
        self.attribute_count
    }
}

/// Allocation-free built-in semantic decoded from the canonical wire code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum NodeSceneGeometryAttributeSemantic<'scene> {
    Position,
    Normal,
    Tangent,
    Texcoord(u32),
    Color(u32),
    SmoothingGroup,
    Custom(&'scene str),
    SmoothingVertex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum NodeSceneGeometryScalarKind {
    F32,
    F64,
    U32,
    I32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum NodeSceneGeometryNormalization {
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum NodeSceneGeometryPayloadKind {
    Dense,
    Sparse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct NodeSceneGeometryTangentConventions<'scene> {
    pub(in crate::canonical_scene::store) basis: NodeSceneGeometryTangentBasis<'scene>,
    pub(in crate::canonical_scene::store) encoding: NodeSceneGeometryTangentEncoding<'scene>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum NodeSceneGeometryTangentBasis<'scene> {
    Unknown,
    MikkTspace,
    /// Per-triangle UV derivatives followed by normalized Gram-Schmidt orthogonalization.
    TriangleUvDerivative,
    Namespaced {
        name: &'scene str,
        version: NonZeroU32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum NodeSceneGeometryTangentEncoding<'scene> {
    Unknown,
    SignInW,
    Namespaced {
        name: &'scene str,
        version: NonZeroU32,
    },
}

/// One attribute descriptor coupled to its exact typed payload cursors.
#[must_use = "the attribute payload cursors must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) struct NodeSceneGeometryAttribute<'scene> {
    source_index: usize,
    semantic: NodeSceneGeometryAttributeSemantic<'scene>,
    tangent_conventions: Option<NodeSceneGeometryTangentConventions<'scene>>,
    domain: AttributeDomain,
    scalar_kind: NodeSceneGeometryScalarKind,
    lanes: u8,
    normalization: NodeSceneGeometryNormalization,
    payload_kind: NodeSceneGeometryPayloadKind,
    element_count: u32,
    explicit_element_count: u32,
    canonical_scalar_count: u64,
    payload: NodeSceneGeometryAttributePayload<'scene>,
}

impl<'scene> NodeSceneGeometryAttribute<'scene> {
    pub(in crate::canonical_scene::store) const fn source_index(&self) -> usize {
        self.source_index
    }

    pub(in crate::canonical_scene::store) const fn semantic(
        &self,
    ) -> NodeSceneGeometryAttributeSemantic<'scene> {
        self.semantic
    }

    pub(in crate::canonical_scene::store) const fn tangent_conventions(
        &self,
    ) -> Option<NodeSceneGeometryTangentConventions<'scene>> {
        self.tangent_conventions
    }

    pub(in crate::canonical_scene::store) const fn domain(&self) -> AttributeDomain {
        self.domain
    }

    pub(in crate::canonical_scene::store) const fn scalar_kind(
        &self,
    ) -> NodeSceneGeometryScalarKind {
        self.scalar_kind
    }

    pub(in crate::canonical_scene::store) const fn lanes(&self) -> u8 {
        self.lanes
    }

    pub(in crate::canonical_scene::store) const fn normalization(
        &self,
    ) -> NodeSceneGeometryNormalization {
        self.normalization
    }

    pub(in crate::canonical_scene::store) const fn payload_kind(
        &self,
    ) -> NodeSceneGeometryPayloadKind {
        self.payload_kind
    }

    pub(in crate::canonical_scene::store) const fn element_count(&self) -> u32 {
        self.element_count
    }

    pub(in crate::canonical_scene::store) const fn explicit_element_count(&self) -> u32 {
        self.explicit_element_count
    }

    pub(in crate::canonical_scene::store) const fn canonical_scalar_count(&self) -> u64 {
        self.canonical_scalar_count
    }

    pub(in crate::canonical_scene::store) fn into_payload(
        self,
    ) -> NodeSceneGeometryAttributePayload<'scene> {
        self.payload
    }
}

/// Typed attribute payload; empty cursors remain present for authored empty data.
#[must_use = "every payload leaf cursor must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) enum NodeSceneGeometryAttributePayload<'scene> {
    DenseF32 {
        values: NodeSceneGeometryF32Cursor<'scene>,
    },
    DenseF64 {
        values: NodeSceneGeometryLeafCursor<'scene, f64>,
    },
    DenseU32 {
        values: NodeSceneGeometryU32Cursor<'scene>,
    },
    DenseI32 {
        values: NodeSceneGeometryI32Cursor<'scene>,
    },
    SparseF32 {
        values: NodeSceneGeometryF32Cursor<'scene>,
        indices: NodeSceneGeometryU32Cursor<'scene>,
        default: NodeSceneGeometryF32Cursor<'scene>,
    },
    SparseF64 {
        values: NodeSceneGeometryLeafCursor<'scene, f64>,
        indices: NodeSceneGeometryU32Cursor<'scene>,
        default: NodeSceneGeometryLeafCursor<'scene, f64>,
    },
    SparseU32 {
        values: NodeSceneGeometryU32Cursor<'scene>,
        indices: NodeSceneGeometryU32Cursor<'scene>,
        default: NodeSceneGeometryU32Cursor<'scene>,
    },
    SparseI32 {
        values: NodeSceneGeometryI32Cursor<'scene>,
        indices: NodeSceneGeometryU32Cursor<'scene>,
        default: NodeSceneGeometryI32Cursor<'scene>,
    },
}

/// One source-ordered mesh instance with canonical source-space references.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct NodeSceneGeometryMeshInstance {
    source_index: usize,
    owner_node: usize,
    logical_mesh: usize,
}

impl NodeSceneGeometryMeshInstance {
    pub(in crate::canonical_scene::store) const fn source_index(self) -> usize {
        self.source_index
    }

    pub(in crate::canonical_scene::store) const fn owner_node(self) -> usize {
        self.owner_node
    }

    pub(in crate::canonical_scene::store) const fn logical_mesh(self) -> usize {
        self.logical_mesh
    }
}

/// Exact, allocation-free traversal of one typed scalar-sequence leaf.
#[must_use = "the payload leaf cursor must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) struct NodeSceneGeometryLeafCursor<'scene, T: Copy> {
    values: &'scene [T],
    next: usize,
}

pub(in crate::canonical_scene::store) type NodeSceneGeometryF32Cursor<'scene> =
    NodeSceneGeometryLeafCursor<'scene, f32>;
pub(in crate::canonical_scene::store) type NodeSceneGeometryU32Cursor<'scene> =
    NodeSceneGeometryLeafCursor<'scene, u32>;
pub(in crate::canonical_scene::store) type NodeSceneGeometryI32Cursor<'scene> =
    NodeSceneGeometryLeafCursor<'scene, i32>;

impl<'scene, T: Copy> NodeSceneGeometryLeafCursor<'scene, T> {
    const fn new(values: &'scene [T]) -> Self {
        Self { values, next: 0 }
    }

    pub(in crate::canonical_scene::store) const fn declared_count(&self) -> usize {
        self.values.len()
    }

    pub(in crate::canonical_scene::store) fn next(&mut self) -> NodeSceneSemanticResult<Option<T>> {
        if self.next == self.values.len() {
            return Ok(None);
        }
        let value =
            self.values.get(self.next).copied().ok_or_else(|| {
                invariant("payload leaf cursor advanced beyond its declared count")
            })?;
        self.next = advance_row(self.next, "payload leaf cursor index overflows")?;
        Ok(Some(value))
    }

    pub(in crate::canonical_scene::store) fn finish(self) -> NodeSceneSemanticResult<()> {
        if self.next != self.values.len() {
            return Err(invariant(
                "payload leaf cursor ended before its declared count",
            ));
        }
        Ok(())
    }
}

fn advance_row(row: usize, reason: &'static str) -> NodeSceneSemanticResult<usize> {
    row.checked_add(1).ok_or_else(|| invariant(reason))
}
