//! Borrowed base geometry decoded only by the synchronous checked writer.

use std::cell::RefCell;

use baozi_import::authoring::GeometryValueSource;
use baozi_import::{ImportWorkClass, MeteredVec, ParseContext};

use super::{MeshAccessorBounds, SourceResult, bind};
use crate::GltfFailure;
use crate::document::read::{Bound, Indices, Raw, Samples};
use crate::document::schema::accessor::{ComponentType, Type};
use crate::document::{Accessor, Semantic};
use crate::parser::Result;
use crate::parser::model::BufferData;

pub(in crate::parser) enum AttributeSource<'bytes> {
    F32(FloatAttributeSource<'bytes>),
    U32(IntegerAttributeSource<'bytes>),
}

pub(in crate::parser) struct BindingSet<'scope, 'bytes> {
    pub(in crate::parser) attributes: MeteredVec<'scope, AttributeSource<'bytes>>,
    pub(in crate::parser) indices: MeteredVec<'scope, IndexSource<'bytes>>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BindingRole {
    Position,
    Normal,
    Tangent,
    Color,
    FloatData,
    IntegerData,
    Indices { position_count: usize },
}

impl BindingRole {
    fn float(semantic: &Semantic) -> Self {
        match semantic {
            Semantic::Positions => Self::Position,
            Semantic::Normals => Self::Normal,
            Semantic::Tangents => Self::Tangent,
            Semantic::Colors(_) => Self::Color,
            _ => Self::FloatData,
        }
    }
}

/// Only actual accessor identity and interpretation select a reusable reader.
/// The lookup is discarded before submission; sources borrow the outer buffer owners.
pub(in crate::parser) struct BindingBuilder<'scope, 'bytes> {
    values: BindingSet<'scope, 'bytes>,
    lookup: MeteredVec<'scope, ((usize, BindingRole), usize)>,
}

impl<'scope, 'bytes> BindingBuilder<'scope, 'bytes> {
    pub(in crate::parser) fn new(ctx: &ParseContext<'scope, '_>) -> Self {
        Self {
            values: BindingSet {
                attributes: ctx.vec("gltf-accessor-attribute-bindings"),
                indices: ctx.vec("gltf-accessor-index-bindings"),
            },
            lookup: ctx.vec("gltf-accessor-binding-lookup"),
        }
    }

    fn find(
        &self,
        ctx: &mut ParseContext<'_, '_>,
        key: &(usize, BindingRole),
    ) -> Result<std::result::Result<usize, usize>> {
        ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
        if self
            .lookup
            .as_slice()
            .last()
            .is_none_or(|entry| entry.0 < *key)
        {
            return Ok(Err(self.lookup.len()));
        }
        let comparisons = u64::from(usize::BITS - self.lookup.len().leading_zeros()) + 1;
        ctx.charge_batch([(ImportWorkClass::WorkUnits, comparisons)])?;
        Ok(self
            .lookup
            .as_slice()
            .binary_search_by_key(key, |entry| entry.0))
    }

    fn reserve_binding(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        insertion: usize,
    ) -> Result<()> {
        // Only the actual insertion suffix moves; appending a binding is constant work.
        let work = super::super::to_u64(self.lookup.len() - insertion)
            .checked_add(1)
            .ok_or_else(|| ctx.allocation_failure("gltf-accessor-binding-work"))?;
        ctx.charge_batch([(ImportWorkClass::WorkUnits, work)])?;
        if self.lookup.len() == self.lookup.capacity() {
            ctx.reserve(&mut self.lookup, 1)?;
        }
        Ok(())
    }

    fn insert(&mut self, insertion: usize, key: (usize, BindingRole), index: usize) -> Result<()> {
        self.lookup.try_push_reserved((key, index))?;
        self.lookup.as_mut_slice()[insertion..].rotate_right(1);
        Ok(())
    }

    pub(in crate::parser) fn float(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        accessor: Accessor<'_>,
        buffers: &'bytes [Option<BufferData<'_>>],
        semantic: Semantic,
        expected: usize,
    ) -> Result<usize> {
        let key = (accessor.index(), BindingRole::float(&semantic));
        let insertion = match self.find(ctx, &key)? {
            Ok(index) => return Ok(self.lookup.as_slice()[index].1),
            Err(insertion) => insertion,
        };
        self.reserve_binding(ctx, insertion)?;
        if self.values.attributes.len() == self.values.attributes.capacity() {
            ctx.reserve(&mut self.values.attributes, 1)?;
        }
        let source = FloatAttributeSource::from_bound(
            accessor,
            bind(ctx, accessor, buffers)?,
            semantic,
            expected,
        )?;
        let index = self.values.attributes.len();
        self.values
            .attributes
            .try_push_reserved(AttributeSource::F32(source))?;
        self.insert(insertion, key, index)?;
        Ok(index)
    }

    pub(in crate::parser) fn integer(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        accessor: Accessor<'_>,
        buffers: &'bytes [Option<BufferData<'_>>],
        expected: usize,
    ) -> Result<usize> {
        let key = (accessor.index(), BindingRole::IntegerData);
        let insertion = match self.find(ctx, &key)? {
            Ok(index) => return Ok(self.lookup.as_slice()[index].1),
            Err(insertion) => insertion,
        };
        self.reserve_binding(ctx, insertion)?;
        if self.values.attributes.len() == self.values.attributes.capacity() {
            ctx.reserve(&mut self.values.attributes, 1)?;
        }
        let source =
            IntegerAttributeSource::from_bound(accessor, bind(ctx, accessor, buffers)?, expected)?;
        let index = self.values.attributes.len();
        self.values
            .attributes
            .try_push_reserved(AttributeSource::U32(source))?;
        self.insert(insertion, key, index)?;
        Ok(index)
    }

    pub(in crate::parser) fn indices(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        accessor: Accessor<'_>,
        buffers: &'bytes [Option<BufferData<'_>>],
        count: usize,
        position_count: usize,
    ) -> Result<usize> {
        let key = (accessor.index(), BindingRole::Indices { position_count });
        let insertion = match self.find(ctx, &key)? {
            Ok(index) => return Ok(self.lookup.as_slice()[index].1),
            Err(insertion) => insertion,
        };
        self.reserve_binding(ctx, insertion)?;
        if self.values.indices.len() == self.values.indices.capacity() {
            ctx.reserve(&mut self.values.indices, 1)?;
        }
        let source = IndexSource::from_bound(
            accessor,
            bind(ctx, accessor, buffers)?,
            count,
            position_count,
        )?;
        let index = self.values.indices.len();
        self.values.indices.try_push_reserved(source)?;
        self.insert(insertion, key, index)?;
        Ok(index)
    }

    pub(in crate::parser) fn finish(self) -> BindingSet<'scope, 'bytes> {
        self.values
    }
}

pub(in crate::parser) enum FloatAttributeSource<'bytes> {
    One(FloatTupleSource<'bytes, 1>),
    Two(FloatTupleSource<'bytes, 2>),
    Three(FloatTupleSource<'bytes, 3>),
    Four(FloatTupleSource<'bytes, 4>),
}

impl<'bytes> FloatAttributeSource<'bytes> {
    pub(in crate::parser) fn from_bound(
        accessor: Accessor<'_>,
        bound: Bound<'bytes>,
        semantic: Semantic,
        expected: usize,
    ) -> SourceResult<Self> {
        Ok(match accessor.row().type_ {
            Type::Scalar => Self::One(FloatTupleSource::new(accessor, bound, semantic, expected)?),
            Type::Vec2 => Self::Two(FloatTupleSource::new(accessor, bound, semantic, expected)?),
            Type::Vec3 => Self::Three(FloatTupleSource::new(accessor, bound, semantic, expected)?),
            Type::Vec4 => Self::Four(FloatTupleSource::new(accessor, bound, semantic, expected)?),
            _ => {
                return Err(GltfFailure::invalid_accessor(
                    Some(accessor.index()),
                    "invalid custom attribute shape",
                ));
            }
        })
    }
}

impl GeometryValueSource<f32, GltfFailure> for FloatAttributeSource<'_> {
    fn read(&self, offset: usize, output: &mut [f32]) -> SourceResult<usize> {
        match self {
            Self::One(source) => source.read(offset, output),
            Self::Two(source) => source.read(offset, output),
            Self::Three(source) => source.read(offset, output),
            Self::Four(source) => source.read(offset, output),
        }
    }
}

struct FloatCursor<'bytes, const N: usize> {
    values: Samples<'bytes, N>,
    bounds: MeshAccessorBounds<N>,
    tuple: [f32; N],
    offset: usize,
}

pub(in crate::parser) struct FloatTupleSource<'bytes, const N: usize> {
    cursor: RefCell<FloatCursor<'bytes, N>>,
    index: usize,
    scalar_count: usize,
    lanes: usize,
    tangent: bool,
    direction_reason: Option<&'static str>,
}

impl<'bytes, const N: usize> FloatTupleSource<'bytes, N> {
    fn new(
        accessor: Accessor<'_>,
        bound: Bound<'bytes>,
        semantic: Semantic,
        expected: usize,
    ) -> SourceResult<Self> {
        let invalid = |reason| GltfFailure::invalid_accessor(Some(accessor.index()), reason);
        let values = bound
            .samples::<N>()
            .ok_or_else(|| invalid("mesh accessor shape differs from its checked contract"))?;
        let bounds = MeshAccessorBounds::new(
            accessor.row(),
            accessor.index(),
            semantic == Semantic::Positions,
        )?;
        let direction_reason = match (accessor.row().component_type, &semantic) {
            (ComponentType::F32, Semantic::Normals) => Some("NORMAL must be unit length"),
            (ComponentType::F32, Semantic::Tangents) => Some("TANGENT XYZ must be unit length"),
            _ => None,
        };
        let lanes = if matches!(semantic, Semantic::Colors(_)) && N == 3 {
            4
        } else {
            N
        };
        let scalar_count = expected
            .checked_mul(lanes)
            .ok_or_else(|| invalid("accessor logical byte range overflow"))?;
        Ok(Self {
            cursor: RefCell::new(FloatCursor {
                values,
                bounds,
                tuple: [0.0; N],
                offset: 0,
            }),
            index: accessor.index(),
            scalar_count,
            lanes,
            tangent: semantic == Semantic::Tangents,
            direction_reason,
        })
    }
}

impl<const N: usize> GeometryValueSource<f32, GltfFailure> for FloatTupleSource<'_, N> {
    fn read(&self, offset: usize, output: &mut [f32]) -> SourceResult<usize> {
        let invalid = |reason| GltfFailure::invalid_accessor(Some(self.index), reason);
        let mut cursor = self
            .cursor
            .try_borrow_mut()
            .map_err(|_| GltfFailure::internal("glTF attribute source is already reading"))?;
        if offset == 0 {
            cursor.values.rewind();
            cursor.bounds.reset_observed();
            cursor.offset = 0;
        }
        if offset != cursor.offset || output.len() > self.scalar_count.saturating_sub(offset) {
            return Err(GltfFailure::internal(
                "glTF attribute source offset is out of sequence",
            ));
        }
        for value in output.iter_mut() {
            let lane = cursor.offset % self.lanes;
            if lane == 0 {
                let sample = cursor
                    .values
                    .next()
                    .ok_or_else(|| invalid("mesh accessor differs from its admitted count"))?;
                cursor.bounds.observe(&sample)?;
                if self.tangent
                    && sample
                        .decoded
                        .get(3)
                        .is_none_or(|&sign| sign != -1.0 && sign != 1.0)
                {
                    return Err(invalid("TANGENT W must be -1 or +1"));
                }
                if let Some(reason) = self.direction_reason {
                    let [x, y, z, ..] = sample.decoded.as_slice() else {
                        return Err(invalid("base direction sample lacks XYZ components"));
                    };
                    let (x, y, z) = (f64::from(*x), f64::from(*y), f64::from(*z));
                    let squared_length = (x * x + y * y) + z * z;
                    if (squared_length - 1.0).abs()
                        > super::FLOAT_BASE_DIRECTION_SQUARED_LENGTH_TOLERANCE
                    {
                        return Err(invalid(reason));
                    }
                }
                cursor.tuple = sample.decoded;
            }
            *value = if lane < N { cursor.tuple[lane] } else { 1.0 };
            cursor.offset += 1;
        }
        if cursor.offset == self.scalar_count {
            if cursor.values.next().is_some() {
                return Err(invalid("mesh accessor exceeds its admitted count"));
            }
            cursor.bounds.finish()?;
        }
        Ok(output.len())
    }
}

pub(in crate::parser) enum IntegerAttributeSource<'bytes> {
    One(IntegerTupleSource<'bytes, 1>),
    Two(IntegerTupleSource<'bytes, 2>),
    Three(IntegerTupleSource<'bytes, 3>),
    Four(IntegerTupleSource<'bytes, 4>),
}

impl<'bytes> IntegerAttributeSource<'bytes> {
    fn from_bound(
        accessor: Accessor<'_>,
        bound: Bound<'bytes>,
        expected: usize,
    ) -> SourceResult<Self> {
        Ok(match accessor.row().type_ {
            Type::Scalar => Self::One(IntegerTupleSource::new(accessor, bound, expected)?),
            Type::Vec2 => Self::Two(IntegerTupleSource::new(accessor, bound, expected)?),
            Type::Vec3 => Self::Three(IntegerTupleSource::new(accessor, bound, expected)?),
            Type::Vec4 => Self::Four(IntegerTupleSource::new(accessor, bound, expected)?),
            _ => {
                return Err(GltfFailure::invalid_accessor(
                    Some(accessor.index()),
                    "invalid custom attribute shape",
                ));
            }
        })
    }
}

impl GeometryValueSource<u32, GltfFailure> for IntegerAttributeSource<'_> {
    fn read(&self, offset: usize, output: &mut [u32]) -> SourceResult<usize> {
        match self {
            Self::One(source) => source.read(offset, output),
            Self::Two(source) => source.read(offset, output),
            Self::Three(source) => source.read(offset, output),
            Self::Four(source) => source.read(offset, output),
        }
    }
}

struct IntegerCursor<'bytes, const N: usize> {
    values: Raw<'bytes, N>,
    bounds: MeshAccessorBounds<N>,
    tuple: [u32; N],
    offset: usize,
}

pub(in crate::parser) struct IntegerTupleSource<'bytes, const N: usize> {
    cursor: RefCell<IntegerCursor<'bytes, N>>,
    index: usize,
    scalar_count: usize,
}

impl<'bytes, const N: usize> IntegerTupleSource<'bytes, N> {
    fn new(accessor: Accessor<'_>, bound: Bound<'bytes>, expected: usize) -> SourceResult<Self> {
        let invalid = |reason| GltfFailure::invalid_accessor(Some(accessor.index()), reason);
        let values = bound
            .unsigned::<N>()
            .ok_or_else(|| invalid("custom integer accessor differs from its checked contract"))?;
        let bounds = MeshAccessorBounds::new(accessor.row(), accessor.index(), false)?;
        let scalar_count = expected
            .checked_mul(N)
            .ok_or_else(|| invalid("accessor logical byte range overflow"))?;
        Ok(Self {
            cursor: RefCell::new(IntegerCursor {
                values,
                bounds,
                tuple: [0; N],
                offset: 0,
            }),
            index: accessor.index(),
            scalar_count,
        })
    }
}

impl<const N: usize> GeometryValueSource<u32, GltfFailure> for IntegerTupleSource<'_, N> {
    fn read(&self, offset: usize, output: &mut [u32]) -> SourceResult<usize> {
        let invalid = |reason| GltfFailure::invalid_accessor(Some(self.index), reason);
        let mut cursor = self
            .cursor
            .try_borrow_mut()
            .map_err(|_| GltfFailure::internal("glTF attribute source is already reading"))?;
        if offset == 0 {
            cursor.values.rewind();
            cursor.bounds.reset_observed();
            cursor.offset = 0;
        }
        if offset != cursor.offset || output.len() > self.scalar_count.saturating_sub(offset) {
            return Err(GltfFailure::internal(
                "glTF attribute source offset is out of sequence",
            ));
        }
        for value in output.iter_mut() {
            let lane = cursor.offset % N;
            if lane == 0 {
                let tuple = cursor.values.next().ok_or_else(|| {
                    invalid("custom integer accessor is shorter than its admitted count")
                })?;
                // U8/U16 bounds are exact in F32; final payloads stay in the integer domain.
                cursor
                    .bounds
                    .observe_stored(tuple.map(|lane| lane as f32))?;
                cursor.tuple = tuple;
            }
            *value = cursor.tuple[lane];
            cursor.offset += 1;
        }
        if cursor.offset == self.scalar_count {
            if cursor.values.next().is_some() {
                return Err(invalid(
                    "custom integer accessor exceeds its admitted count",
                ));
            }
            cursor.bounds.finish()?;
        }
        Ok(output.len())
    }
}

struct IndexCursor<'bytes> {
    values: Indices<'bytes>,
    offset: usize,
}

pub(in crate::parser) struct IndexSource<'bytes> {
    cursor: RefCell<IndexCursor<'bytes>>,
    count: usize,
    position_count: usize,
}

impl<'bytes> IndexSource<'bytes> {
    pub(in crate::parser) fn from_bound(
        accessor: Accessor<'_>,
        bound: Bound<'bytes>,
        count: usize,
        position_count: usize,
    ) -> SourceResult<Self> {
        let values = bound.indices().ok_or_else(|| {
            GltfFailure::invalid_accessor(Some(accessor.index()), "invalid index accessor encoding")
        })?;
        Ok(Self {
            cursor: RefCell::new(IndexCursor { values, offset: 0 }),
            count,
            position_count,
        })
    }
}

impl GeometryValueSource<u32, GltfFailure> for IndexSource<'_> {
    fn read(&self, offset: usize, output: &mut [u32]) -> SourceResult<usize> {
        let mut cursor = self
            .cursor
            .try_borrow_mut()
            .map_err(|_| GltfFailure::internal("glTF index source is already reading"))?;
        if offset == 0 {
            cursor.values.rewind();
            cursor.offset = 0;
        }
        if offset != cursor.offset || output.len() > self.count.saturating_sub(offset) {
            return Err(GltfFailure::internal(
                "glTF index source offset is out of sequence",
            ));
        }
        for value in output.iter_mut() {
            let index = cursor.values.next().ok_or_else(|| {
                GltfFailure::invalid_document("glTF index stream differs from its admitted count")
            })?;
            if index == cursor.values.restart || index as usize >= self.position_count {
                return Err(GltfFailure::invalid_document(format_args!(
                    "glTF index {} contains invalid vertex index {index}",
                    cursor.offset,
                )));
            }
            *value = index;
            cursor.offset += 1;
        }
        if cursor.offset == self.count && cursor.values.next().is_some() {
            return Err(GltfFailure::invalid_document(
                "glTF index stream exceeds its admitted count",
            ));
        }
        Ok(output.len())
    }
}
