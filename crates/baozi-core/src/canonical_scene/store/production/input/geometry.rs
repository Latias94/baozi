use std::convert::Infallible;
use std::fmt;

use baozi_operation::__retained_store_integration::authority::RetainedStorage;

use crate::attribute::{AttributeDomain, AttributeSemantic, TangentConventions};

use super::appearance::MaterialLocalId;
use super::source::SourceIdentityLocalId;
use super::{NodeLocalId, Presence};

/// A borrowed numerical source read synchronously by the checked geometry writer.
///
/// Offsets and returned counts are scalar counts, independent of attribute lanes.
/// Each field starts at offset zero and advances in contiguous bounded chunks. Each call must
/// fill exactly the requested destination and return its length; a different count is a typed
/// geometry rejection. Conversion and source-specific checks belong to the reader. Core checks
/// final finite values, index domains and cardinality before publishing any Scene.
///
/// The source and its borrowed input only need to live through synchronous submission. Final
/// storage retains neither. Readers run under the original operation's admitted work and must
/// bound their work to the requested chunk; they must not reenter the import context. A closure
/// implementing `Fn(usize, &mut [T]) -> Result<usize, E>` also implements this trait.
pub trait GeometryValueSource<T, E = Infallible> {
    fn read(&self, scalar_offset: usize, destination: &mut [T]) -> Result<usize, E>;
}

impl<T, E, F> GeometryValueSource<T, E> for F
where
    F: Fn(usize, &mut [T]) -> Result<usize, E>,
{
    fn read(&self, scalar_offset: usize, destination: &mut [T]) -> Result<usize, E> {
        self(scalar_offset, destination)
    }
}

pub(in crate::canonical_scene::store) struct GeometrySource<'a, T, E> {
    pub(in crate::canonical_scene::store) reader: &'a dyn GeometryValueSource<T, E>,
}

impl<T, E> Copy for GeometrySource<'_, T, E> {}
impl<T, E> Clone for GeometrySource<'_, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, E> fmt::Debug for GeometrySource<'_, T, E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("GeometrySource")
    }
}

/// A single optional index stream; slice and source ownership cannot overlap.
#[derive(Debug)]
pub(in crate::canonical_scene::store) enum GeometryIndicesAuthoring<'a, E> {
    Slice(&'a [u32]),
    Source {
        count: u32,
        source: GeometrySource<'a, u32, E>,
    },
}

impl<E> Copy for GeometryIndicesAuthoring<'_, E> {}
impl<E> Clone for GeometryIndicesAuthoring<'_, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<E> GeometryIndicesAuthoring<'_, E> {
    pub(in crate::canonical_scene::store) const fn len(self) -> usize {
        match self {
            Self::Slice(values) => values.len(),
            Self::Source { count, .. } => count as usize,
        }
    }
}

/// One contiguous input range checked while writing its actual owner table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AuthoringRange {
    offset: u32,
    count: u32,
}

impl AuthoringRange {
    pub const fn new(offset: u32, count: u32) -> Self {
        Self { offset, count }
    }

    pub(in crate::canonical_scene::store) const fn offset(self) -> u32 {
        self.offset
    }

    pub(in crate::canonical_scene::store) const fn count(self) -> u32 {
        self.count
    }
}

/// Identity of one logical mesh within an authoring batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogicalMeshLocalId(u32);

impl LogicalMeshLocalId {
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    pub(in crate::canonical_scene::store) const fn index(self) -> u32 {
        self.0
    }
}

/// One attribute row in the current batch's flat authoring slice.
///
/// This construction-local ID is resolved before publication and is independent of the
/// published primitive-local attribute IDs and source identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GeometryAttributeLocalId(u32);

impl GeometryAttributeLocalId {
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    pub(in crate::canonical_scene::store) const fn index(self) -> u32 {
        self.0
    }
}

/// Borrowed topology authored for one primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeometryTopologyAuthoring<'a> {
    Points,
    LineList,
    LineStrip,
    LineLoop,
    TriangleList,
    TriangleStrip,
    TriangleFan,
    Polygons(&'a [u32]),
}

/// Canonical attribute input before its single retained leaf construction.
pub(in crate::canonical_scene::store) enum GeometryAttributePayloadAuthoring<'a, E = Infallible> {
    Reference(GeometryAttributeLocalId),
    OwnedF32 {
        lanes: u8,
        backing: Option<RetainedStorage<Vec<f32>>>,
    },
    OwnedF32x3 {
        backing: Option<RetainedStorage<Vec<[f32; 3]>>>,
    },
    DenseF32 {
        lanes: u8,
        source_values: &'a [f32],
        source_indices: Presence<&'a [u32]>,
    },
    DenseF64 {
        lanes: u8,
        values: &'a [f64],
    },
    DenseU32 {
        lanes: u8,
        values: &'a [u32],
    },
    DenseI32 {
        lanes: u8,
        values: &'a [i32],
    },
    SourceF32 {
        lanes: u8,
        logical_count: u32,
        source: GeometrySource<'a, f32, E>,
    },
    SourceF64 {
        lanes: u8,
        logical_count: u32,
        source: GeometrySource<'a, f64, E>,
    },
    SourceU32 {
        lanes: u8,
        logical_count: u32,
        source: GeometrySource<'a, u32, E>,
    },
    SourceI32 {
        lanes: u8,
        logical_count: u32,
        source: GeometrySource<'a, i32, E>,
    },
    SparseF32 {
        lanes: u8,
        logical_count: u32,
        indices: &'a [u32],
        values: &'a [f32],
        default: &'a [f32],
    },
    SparseF64 {
        lanes: u8,
        logical_count: u32,
        indices: &'a [u32],
        values: &'a [f64],
        default: &'a [f64],
    },
    SparseU32 {
        lanes: u8,
        logical_count: u32,
        indices: &'a [u32],
        values: &'a [u32],
        default: &'a [u32],
    },
    SparseI32 {
        lanes: u8,
        logical_count: u32,
        indices: &'a [u32],
        values: &'a [i32],
        default: &'a [i32],
    },
}

impl<E> fmt::Debug for GeometryAttributePayloadAuthoring<'_, E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reference(target) => formatter.debug_tuple("Reference").field(target).finish(),
            Self::OwnedF32 { lanes, backing } => formatter
                .debug_struct("OwnedF32")
                .field("lanes", lanes)
                .field(
                    "scalar_count",
                    &backing.as_ref().map(|value| value.as_ref().len()),
                )
                .finish(),
            Self::OwnedF32x3 { backing } => formatter
                .debug_struct("OwnedF32x3")
                .field(
                    "triple_count",
                    &backing.as_ref().map(|value| value.as_ref().len()),
                )
                .finish(),
            Self::DenseF32 {
                lanes,
                source_values,
                source_indices,
            } => formatter
                .debug_struct("DenseF32")
                .field("lanes", lanes)
                .field("source_values", source_values)
                .field("source_indices", source_indices)
                .finish(),
            Self::DenseF64 { lanes, values } => formatter
                .debug_struct("DenseF64")
                .field("lanes", lanes)
                .field("values", values)
                .finish(),
            Self::DenseU32 { lanes, values } => formatter
                .debug_struct("DenseU32")
                .field("lanes", lanes)
                .field("values", values)
                .finish(),
            Self::DenseI32 { lanes, values } => formatter
                .debug_struct("DenseI32")
                .field("lanes", lanes)
                .field("values", values)
                .finish(),
            Self::SourceF32 {
                lanes,
                logical_count,
                source,
            } => formatter
                .debug_struct("SourceF32")
                .field("lanes", lanes)
                .field("logical_count", logical_count)
                .field("source", source)
                .finish(),
            Self::SourceF64 {
                lanes,
                logical_count,
                source,
            } => formatter
                .debug_struct("SourceF64")
                .field("lanes", lanes)
                .field("logical_count", logical_count)
                .field("source", source)
                .finish(),
            Self::SourceU32 {
                lanes,
                logical_count,
                source,
            } => formatter
                .debug_struct("SourceU32")
                .field("lanes", lanes)
                .field("logical_count", logical_count)
                .field("source", source)
                .finish(),
            Self::SourceI32 {
                lanes,
                logical_count,
                source,
            } => formatter
                .debug_struct("SourceI32")
                .field("lanes", lanes)
                .field("logical_count", logical_count)
                .field("source", source)
                .finish(),
            Self::SparseF32 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            } => formatter
                .debug_struct("SparseF32")
                .field("lanes", lanes)
                .field("logical_count", logical_count)
                .field("indices", indices)
                .field("values", values)
                .field("default", default)
                .finish(),
            Self::SparseF64 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            } => formatter
                .debug_struct("SparseF64")
                .field("lanes", lanes)
                .field("logical_count", logical_count)
                .field("indices", indices)
                .field("values", values)
                .field("default", default)
                .finish(),
            Self::SparseU32 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            } => formatter
                .debug_struct("SparseU32")
                .field("lanes", lanes)
                .field("logical_count", logical_count)
                .field("indices", indices)
                .field("values", values)
                .field("default", default)
                .finish(),
            Self::SparseI32 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            } => formatter
                .debug_struct("SparseI32")
                .field("lanes", lanes)
                .field("logical_count", logical_count)
                .field("indices", indices)
                .field("values", values)
                .field("default", default)
                .finish(),
        }
    }
}

/// One primitive-owned built-in or namespaced custom attribute descriptor.
#[derive(Debug)]
pub struct GeometryAttributeAuthoring<'a, E = Infallible> {
    semantic: AttributeSemantic,
    domain: AttributeDomain,
    payload: GeometryAttributePayloadAuthoring<'a, E>,
    tangent_conventions: Option<TangentConventions>,
    source_origin: Option<SourceIdentityLocalId>,
}

impl<'a> GeometryAttributeAuthoring<'a, Infallible> {
    pub const fn f32(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        source_values: &'a [f32],
        source_indices: Presence<&'a [u32]>,
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::DenseF32 {
                lanes,
                source_values,
                source_indices,
            },
            source_origin: None,
        }
    }

    /// Authors a dense F64 attribute without reducing its precision.
    ///
    /// Position, Normal, Tangent, Texcoord, and custom semantics retain F64 values.
    /// Checked writes qualify semantic lanes, domain cardinality and finite final-width values.
    pub const fn f64(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        values: &'a [f64],
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::DenseF64 { lanes, values },
            source_origin: None,
        }
    }

    pub const fn u32(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        values: &'a [u32],
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::DenseU32 { lanes, values },
            source_origin: None,
        }
    }

    pub const fn i32(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        values: &'a [i32],
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::DenseI32 { lanes, values },
            source_origin: None,
        }
    }

    pub const fn sparse_f32(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        logical_count: u32,
        indices: &'a [u32],
        values: &'a [f32],
        default: &'a [f32],
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::SparseF32 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            },
            source_origin: None,
        }
    }

    /// Authors sparse F64 values and one default tuple without densifying or narrowing.
    ///
    /// Explicit indices must be strictly increasing and inside `logical_count`.
    /// Values and defaults retain their floating-point bits, including signed zero.
    pub const fn sparse_f64(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        logical_count: u32,
        indices: &'a [u32],
        values: &'a [f64],
        default: &'a [f64],
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::SparseF64 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            },
            source_origin: None,
        }
    }

    pub const fn sparse_u32(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        logical_count: u32,
        indices: &'a [u32],
        values: &'a [u32],
        default: &'a [u32],
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::SparseU32 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            },
            source_origin: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub const fn sparse_i32(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        logical_count: u32,
        indices: &'a [u32],
        values: &'a [i32],
        default: &'a [i32],
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::SparseI32 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            },
            source_origin: None,
        }
    }
}

impl<'a, E> GeometryAttributeAuthoring<'a, E> {
    /// Transfers completed F32 backing at the final checked write without copying its values.
    ///
    /// The original capacity is retained and charged. A consumed row cannot define another
    /// payload; explicit references in the same batch share its completed output instead.
    /// On failure, rows not reached by the writer keep their owners for caller cleanup.
    pub fn owned_f32(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        backing: RetainedStorage<Vec<f32>>,
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::OwnedF32 {
                lanes,
                backing: Some(backing),
            },
            source_origin: None,
        }
    }

    /// Transfers completed three-lane F32 backing without changing any scalar bits.
    ///
    /// Finite values and the declaration are checked before adoption. The final writer
    /// safely flattens the adopted allocation while preserving its original capacity bytes.
    pub fn owned_f32x3(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        backing: RetainedStorage<Vec<[f32; 3]>>,
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::OwnedF32x3 {
                backing: Some(backing),
            },
            source_origin: None,
        }
    }

    /// Shares the final numeric payload of an earlier, directly authored attribute.
    ///
    /// The target must precede this row in the batch's flat attribute slice and must not
    /// itself be a shared reference. Its scalar type, lanes, element count and dense or
    /// sparse representation are inherited without conversion. The defining source is
    /// read once; this descriptor causes no additional numeric read or allocation.
    ///
    /// Semantic, domain, source origin and tangent conventions belong to this descriptor
    /// and are checked independently. In particular, sharing does not waive domain
    /// cardinality or projected-source restrictions. The resulting Scene owns the payload
    /// independently of the input and the continued presence of the defining descriptor.
    pub const fn shared(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        target: GeometryAttributeLocalId,
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::Reference(target),
            source_origin: None,
        }
    }

    /// Authors final F32 tuples from a borrowed bounded source.
    pub const fn f32_source(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        logical_count: u32,
        source: &'a dyn GeometryValueSource<f32, E>,
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::SourceF32 {
                lanes,
                logical_count,
                source: GeometrySource { reader: source },
            },
            source_origin: None,
        }
    }

    /// Authors final F64 tuples from a borrowed bounded source.
    pub const fn f64_source(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        logical_count: u32,
        source: &'a dyn GeometryValueSource<f64, E>,
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::SourceF64 {
                lanes,
                logical_count,
                source: GeometrySource { reader: source },
            },
            source_origin: None,
        }
    }

    /// Authors final U32 tuples from a borrowed bounded source.
    pub const fn u32_source(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        logical_count: u32,
        source: &'a dyn GeometryValueSource<u32, E>,
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::SourceU32 {
                lanes,
                logical_count,
                source: GeometrySource { reader: source },
            },
            source_origin: None,
        }
    }

    /// Authors final I32 tuples from a borrowed bounded source.
    pub const fn i32_source(
        semantic: AttributeSemantic,
        domain: AttributeDomain,
        lanes: u8,
        logical_count: u32,
        source: &'a dyn GeometryValueSource<i32, E>,
    ) -> Self {
        Self {
            tangent_conventions: if matches!(&semantic, AttributeSemantic::Tangent) {
                Some(TangentConventions::UNKNOWN)
            } else {
                None
            },
            semantic,
            domain,
            payload: GeometryAttributePayloadAuthoring::SourceI32 {
                lanes,
                logical_count,
                source: GeometrySource { reader: source },
            },
            source_origin: None,
        }
    }

    /// Attaches this declaration to one source identity in the same authoring batch.
    pub fn with_source_origin(mut self, source: SourceIdentityLocalId) -> Self {
        self.source_origin = Some(source);
        self
    }

    pub const fn source_origin(&self) -> Option<SourceIdentityLocalId> {
        self.source_origin
    }

    /// Declares construction and reconstruction conventions for this exact tangent attribute.
    ///
    /// Checked writes reject this declaration on any other semantic.
    pub fn with_tangent_conventions(mut self, conventions: TangentConventions) -> Self {
        self.tangent_conventions = Some(conventions);
        self
    }

    pub(in crate::canonical_scene::store) const fn tangent_conventions(
        &self,
    ) -> Option<&TangentConventions> {
        self.tangent_conventions.as_ref()
    }

    pub(in crate::canonical_scene::store) const fn semantic(&self) -> &AttributeSemantic {
        &self.semantic
    }

    pub(in crate::canonical_scene::store) const fn domain(&self) -> AttributeDomain {
        self.domain
    }

    pub(in crate::canonical_scene::store) const fn payload(
        &self,
    ) -> &GeometryAttributePayloadAuthoring<'a, E> {
        &self.payload
    }

    pub(in crate::canonical_scene::store) fn payload_mut(
        &mut self,
    ) -> &mut GeometryAttributePayloadAuthoring<'a, E> {
        &mut self.payload
    }
}

/// One primitive descriptor using flat attribute ownership ranges.
#[derive(Debug)]
pub struct GeometryPrimitiveAuthoring<'a, E = Infallible> {
    topology: GeometryTopologyAuthoring<'a>,
    indices: Presence<GeometryIndicesAuthoring<'a, E>>,
    material: crate::MaterialAssignment<MaterialLocalId>,
    attributes: AuthoringRange,
}

impl<E> Copy for GeometryPrimitiveAuthoring<'_, E> {}
impl<E> Clone for GeometryPrimitiveAuthoring<'_, E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, E> GeometryPrimitiveAuthoring<'a, E> {
    pub const fn new(
        topology: GeometryTopologyAuthoring<'a>,
        indices: Presence<&'a [u32]>,
        material: crate::MaterialAssignment<MaterialLocalId>,
        attributes: AuthoringRange,
    ) -> Self {
        Self {
            topology,
            indices: match indices {
                Presence::Absent => Presence::Absent,
                Presence::Present(values) => {
                    Presence::Present(GeometryIndicesAuthoring::Slice(values))
                }
            },
            material,
            attributes,
        }
    }

    /// Replaces the primitive's index stream with a borrowed source.
    pub const fn with_indices_source(
        mut self,
        count: u32,
        source: &'a dyn GeometryValueSource<u32, E>,
    ) -> Self {
        self.indices = Presence::Present(GeometryIndicesAuthoring::Source {
            count,
            source: GeometrySource { reader: source },
        });
        self
    }

    pub(in crate::canonical_scene::store) const fn topology(self) -> GeometryTopologyAuthoring<'a> {
        self.topology
    }

    pub(in crate::canonical_scene::store) const fn indices(
        self,
    ) -> Presence<GeometryIndicesAuthoring<'a, E>> {
        self.indices
    }

    pub(in crate::canonical_scene::store) const fn material_assignment(
        self,
    ) -> crate::MaterialAssignment<MaterialLocalId> {
        self.material
    }

    pub const fn attributes(self) -> AuthoringRange {
        self.attributes
    }
}

/// One logical mesh descriptor using a flat primitive ownership range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeometryLogicalMeshAuthoring<'a> {
    primitives: AuthoringRange,
    name: Presence<&'a str>,
}

impl<'a> GeometryLogicalMeshAuthoring<'a> {
    pub const fn new(primitives: AuthoringRange) -> Self {
        Self {
            primitives,
            name: Presence::Absent,
        }
    }

    pub const fn with_name(mut self, name: &'a str) -> Self {
        self.name = Presence::Present(name);
        self
    }

    pub const fn primitives(self) -> AuthoringRange {
        self.primitives
    }

    pub(in crate::canonical_scene::store) const fn name(self) -> Presence<&'a str> {
        self.name
    }
}

/// One node-owned instance of a logical mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeometryMeshInstanceAuthoring {
    owner: NodeLocalId,
    logical_mesh: LogicalMeshLocalId,
}

impl GeometryMeshInstanceAuthoring {
    pub const fn new(owner: NodeLocalId, logical_mesh: LogicalMeshLocalId) -> Self {
        Self {
            owner,
            logical_mesh,
        }
    }

    pub(in crate::canonical_scene::store) const fn owner(self) -> NodeLocalId {
        self.owner
    }

    pub(in crate::canonical_scene::store) const fn logical_mesh(self) -> LogicalMeshLocalId {
        self.logical_mesh
    }
}

/// Flat geometry input with an exclusive loan of its attribute rows.
///
/// The final writer consumes owned backing from reached rows exactly once. Borrowed sources
/// remain borrowed, and unvisited owners stay in the caller's rows on rejection. Construct a
/// fresh batch to reuse borrowed rows; consumed owned definitions must first be replaced.
#[derive(Debug)]
pub struct GeometryAuthoringBatch<'rows, 'a, E = Infallible> {
    logical_meshes: &'rows [GeometryLogicalMeshAuthoring<'a>],
    primitives: &'rows [GeometryPrimitiveAuthoring<'a, E>],
    attributes: &'rows mut [GeometryAttributeAuthoring<'a, E>],
    mesh_instances: &'rows [GeometryMeshInstanceAuthoring],
}

impl<'rows, 'a> GeometryAuthoringBatch<'rows, 'a, Infallible> {
    pub const fn empty() -> Self {
        Self::new(&[], &[], &mut [], &[])
    }
}

impl<'rows, 'a, E> GeometryAuthoringBatch<'rows, 'a, E> {
    pub const fn new(
        logical_meshes: &'rows [GeometryLogicalMeshAuthoring<'a>],
        primitives: &'rows [GeometryPrimitiveAuthoring<'a, E>],
        attributes: &'rows mut [GeometryAttributeAuthoring<'a, E>],
        mesh_instances: &'rows [GeometryMeshInstanceAuthoring],
    ) -> Self {
        Self {
            logical_meshes,
            primitives,
            attributes,
            mesh_instances,
        }
    }

    pub const fn logical_meshes(&self) -> &'rows [GeometryLogicalMeshAuthoring<'a>] {
        self.logical_meshes
    }

    pub const fn primitives(&self) -> &'rows [GeometryPrimitiveAuthoring<'a, E>] {
        self.primitives
    }

    pub const fn attributes(&self) -> &[GeometryAttributeAuthoring<'a, E>] {
        self.attributes
    }

    pub(in crate::canonical_scene::store) fn attributes_mut(
        &mut self,
    ) -> &mut [GeometryAttributeAuthoring<'a, E>] {
        self.attributes
    }

    pub const fn mesh_instances(&self) -> &'rows [GeometryMeshInstanceAuthoring] {
        self.mesh_instances
    }
}
