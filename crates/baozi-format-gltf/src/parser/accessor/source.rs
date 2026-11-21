//! Borrowed base geometry decoded only by the synchronous checked writer.

use std::cell::RefCell;

use baozi_import::authoring::GeometryValueSource;
use baozi_import::{ImportWorkClass, MeteredVec, ParseContext};

use super::{MeshAccessorDeclaration, MeshAccessorObserved, SourceResult, bind};
use crate::GltfFailure;
use crate::document::read::{Bound, Indices, Integers, Samples};
use crate::document::schema::accessor::{ComponentType, Type};
use crate::document::{Accessor, Semantic};
use crate::parser::Result;
use crate::parser::model::BufferData;

pub(in crate::parser) enum AttributeSource<'bytes> {
    F32(FloatAttributeSource<'bytes>),
    U32(IntegerAttributeSource<'bytes>),
    I32(IntegerAttributeSource<'bytes>),
}

pub(in crate::parser) struct BindingSet<'scope, 'bytes> {
    pub(in crate::parser) attributes: MeteredVec<'scope, (AttributeSource<'bytes>, u32)>,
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

/// Only actual accessor identity and interpretation select a reusable binding.
/// The lookup is discarded before submission; sources borrow the outer buffer owners.
pub(in crate::parser) struct BindingBuilder<'scope, 'bytes> {
    values: BindingSet<'scope, 'bytes>,
    lookup: MeteredVec<'scope, ((usize, BindingRole), usize)>,
    active: &'bytes RefCell<ActiveRead<'bytes>>,
}

impl<'scope, 'bytes> BindingBuilder<'scope, 'bytes> {
    pub(in crate::parser) fn new(
        ctx: &ParseContext<'scope, '_>,
        active: &'bytes RefCell<ActiveRead<'bytes>>,
    ) -> Self {
        Self {
            values: BindingSet {
                attributes: ctx.vec("gltf-accessor-attribute-bindings"),
                indices: ctx.vec("gltf-accessor-index-bindings"),
            },
            lookup: ctx.vec("gltf-accessor-binding-lookup"),
            active,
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
        attribute: u32,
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
            self.active,
        )?;
        let index = self.values.attributes.len();
        self.values
            .attributes
            .try_push_reserved((AttributeSource::F32(source), attribute))?;
        self.insert(insertion, key, index)?;
        Ok(index)
    }

    pub(in crate::parser) fn integer(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        accessor: Accessor<'_>,
        buffers: &'bytes [Option<BufferData<'_>>],
        expected: usize,
        attribute: u32,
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
        let source = IntegerAttributeSource::from_bound(
            accessor,
            bind(ctx, accessor, buffers)?,
            expected,
            self.active,
        )?;
        let source = match accessor.row().component_type {
            ComponentType::I8 | ComponentType::I16 => AttributeSource::I32(source),
            _ => AttributeSource::U32(source),
        };
        let index = self.values.attributes.len();
        self.values
            .attributes
            .try_push_reserved((source, attribute))?;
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
            self.active,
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

/// Core drains each field synchronously; only its current read owns mutable state.
pub(in crate::parser) enum ActiveRead<'bytes> {
    Empty,
    FloatOne(FloatCursor<'bytes, 1>),
    FloatTwo(FloatCursor<'bytes, 2>),
    FloatThree(FloatCursor<'bytes, 3>),
    FloatFour(FloatCursor<'bytes, 4>),
    IntegerOne(IntegerCursor<'bytes, 1>),
    IntegerTwo(IntegerCursor<'bytes, 2>),
    IntegerThree(IntegerCursor<'bytes, 3>),
    IntegerFour(IntegerCursor<'bytes, 4>),
    Indices(IndexCursor<'bytes>),
}

struct AttributeBinding<'bytes> {
    bound: Bound<'bytes>,
    declaration: MeshAccessorDeclaration,
    index: usize,
    active: &'bytes RefCell<ActiveRead<'bytes>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FloatRole {
    Position,
    Normal,
    Tangent,
    QuantizedNormal,
    QuantizedTangent,
    Color,
    Data,
}

impl FloatRole {
    fn new(component: ComponentType, semantic: Semantic) -> Self {
        match semantic {
            Semantic::Positions => Self::Position,
            Semantic::Normals if component == ComponentType::F32 => Self::Normal,
            Semantic::Tangents if component == ComponentType::F32 => Self::Tangent,
            Semantic::Normals => Self::QuantizedNormal,
            Semantic::Tangents => Self::QuantizedTangent,
            Semantic::Colors(_) => Self::Color,
            _ => Self::Data,
        }
    }

    fn lanes(self, stored: usize) -> usize {
        if self == Self::Color && stored == 3 {
            4
        } else {
            stored
        }
    }

    fn direction_reason(self) -> Option<&'static str> {
        match self {
            Self::Normal => Some("NORMAL must be unit length"),
            Self::Tangent => Some("TANGENT XYZ must be unit length"),
            _ => None,
        }
    }
}

pub(in crate::parser) struct FloatAttributeSource<'bytes> {
    binding: AttributeBinding<'bytes>,
    role: FloatRole,
}

impl<'bytes> FloatAttributeSource<'bytes> {
    pub(in crate::parser) fn from_bound(
        accessor: Accessor<'_>,
        bound: Bound<'bytes>,
        semantic: Semantic,
        expected: usize,
        active: &'bytes RefCell<ActiveRead<'bytes>>,
    ) -> SourceResult<Self> {
        let invalid = |reason| GltfFailure::invalid_accessor(Some(accessor.index()), reason);
        let (lanes, count) = match accessor.row().type_ {
            Type::Scalar => (1, bound.samples::<1>().map(|values| values.len())),
            Type::Vec2 => (2, bound.samples::<2>().map(|values| values.len())),
            Type::Vec3 => (3, bound.samples::<3>().map(|values| values.len())),
            Type::Vec4 => (4, bound.samples::<4>().map(|values| values.len())),
            _ => return Err(invalid("invalid custom attribute shape")),
        };
        let count = count
            .ok_or_else(|| invalid("mesh accessor shape differs from its checked contract"))?;
        let role = FloatRole::new(accessor.row().component_type, semantic);
        let declaration = MeshAccessorDeclaration::new(
            accessor.row(),
            accessor.index(),
            role == FloatRole::Position,
            lanes,
        )?;
        expected
            .checked_mul(role.lanes(lanes))
            .ok_or_else(|| invalid("accessor logical byte range overflow"))?;
        if count < expected {
            return Err(invalid("mesh accessor differs from its admitted count"));
        }
        if count > expected {
            return Err(invalid("mesh accessor exceeds its admitted count"));
        }
        Ok(Self {
            binding: AttributeBinding {
                bound,
                declaration,
                index: accessor.index(),
                active,
            },
            role,
        })
    }

    fn activate(&self) -> SourceResult<ActiveRead<'bytes>> {
        let bound = self.binding.bound;
        if let Some(values) = bound.samples::<1>() {
            return Ok(ActiveRead::FloatOne(FloatCursor::new(self, values)));
        }
        if let Some(values) = bound.samples::<2>() {
            return Ok(ActiveRead::FloatTwo(FloatCursor::new(self, values)));
        }
        if let Some(values) = bound.samples::<3>() {
            return Ok(ActiveRead::FloatThree(FloatCursor::new(self, values)));
        }
        if let Some(values) = bound.samples::<4>() {
            return Ok(ActiveRead::FloatFour(FloatCursor::new(self, values)));
        }
        Err(GltfFailure::invalid_accessor(
            Some(self.binding.index),
            "mesh accessor shape differs from its checked contract",
        ))
    }
}

impl GeometryValueSource<f32, GltfFailure> for FloatAttributeSource<'_> {
    fn read(&self, offset: usize, output: &mut [f32]) -> SourceResult<usize> {
        let mut active = self
            .binding
            .active
            .try_borrow_mut()
            .map_err(|_| GltfFailure::internal("glTF attribute source is already reading"))?;
        if offset == 0 {
            *active = self.activate()?;
        }
        match &mut *active {
            ActiveRead::FloatOne(cursor) => cursor.read(self, offset, output),
            ActiveRead::FloatTwo(cursor) => cursor.read(self, offset, output),
            ActiveRead::FloatThree(cursor) => cursor.read(self, offset, output),
            ActiveRead::FloatFour(cursor) => cursor.read(self, offset, output),
            _ => Err(GltfFailure::internal(
                "glTF attribute source offset is out of sequence",
            )),
        }
    }
}

pub(in crate::parser) struct FloatCursor<'bytes, const N: usize> {
    binding: (usize, FloatRole),
    values: Samples<'bytes, N>,
    observed: MeshAccessorObserved<N>,
    tuple: [f32; N],
    offset: usize,
    scalar_count: usize,
}

impl<'bytes, const N: usize> FloatCursor<'bytes, N> {
    fn new(source: &FloatAttributeSource<'bytes>, values: Samples<'bytes, N>) -> Self {
        let scalar_count = values.len() * source.role.lanes(N);
        Self {
            binding: (source.binding.index, source.role),
            values,
            observed: MeshAccessorObserved::new(),
            tuple: [0.0; N],
            offset: 0,
            scalar_count,
        }
    }

    fn read(
        &mut self,
        source: &FloatAttributeSource<'_>,
        offset: usize,
        output: &mut [f32],
    ) -> SourceResult<usize> {
        let binding = &source.binding;
        let invalid = |reason| GltfFailure::invalid_accessor(Some(binding.index), reason);
        if self.binding != (binding.index, source.role)
            || offset != self.offset
            || output.len() > self.scalar_count.saturating_sub(offset)
        {
            return Err(GltfFailure::internal(
                "glTF attribute source offset is out of sequence",
            ));
        }
        let lanes = source.role.lanes(N);
        for value in output.iter_mut() {
            let lane = self.offset % lanes;
            if lane == 0 {
                let sample = self
                    .values
                    .next()
                    .ok_or_else(|| invalid("mesh accessor differs from its admitted count"))?;
                binding
                    .declaration
                    .observe(binding.index, &mut self.observed, &sample)?;
                if matches!(
                    source.role,
                    FloatRole::Tangent | FloatRole::QuantizedTangent
                ) && sample
                    .decoded
                    .get(3)
                    .is_none_or(|&sign| sign != -1.0 && sign != 1.0)
                {
                    return Err(invalid("TANGENT W must be -1 or +1"));
                }
                if let Some(reason) = source.role.direction_reason() {
                    let [x, y, z, ..] = sample.decoded.as_slice() else {
                        return Err(invalid("base direction sample lacks XYZ components"));
                    };
                    let (x, y, z) = (f64::from(*x), f64::from(*y), f64::from(*z));
                    let squared_length = (x * x + y * y) + z * z;
                    if (squared_length.sqrt() - 1.0).abs()
                        > super::FLOAT_BASE_DIRECTION_LENGTH_TOLERANCE
                    {
                        return Err(invalid(reason));
                    }
                }
                self.tuple = sample.decoded;
            }
            *value = if lane < N { self.tuple[lane] } else { 1.0 };
            self.offset += 1;
        }
        if self.offset == self.scalar_count {
            if self.values.next().is_some() {
                return Err(invalid("mesh accessor exceeds its admitted count"));
            }
            binding.declaration.finish(binding.index, &self.observed)?;
        }
        Ok(output.len())
    }
}

pub(in crate::parser) struct IntegerAttributeSource<'bytes>(AttributeBinding<'bytes>);

impl<'bytes> IntegerAttributeSource<'bytes> {
    fn from_bound(
        accessor: Accessor<'_>,
        bound: Bound<'bytes>,
        expected: usize,
        active: &'bytes RefCell<ActiveRead<'bytes>>,
    ) -> SourceResult<Self> {
        let invalid = |reason| GltfFailure::invalid_accessor(Some(accessor.index()), reason);
        let (lanes, count) = match accessor.row().type_ {
            Type::Scalar => (1, bound.integers::<1>().map(|values| values.len())),
            Type::Vec2 => (2, bound.integers::<2>().map(|values| values.len())),
            Type::Vec3 => (3, bound.integers::<3>().map(|values| values.len())),
            Type::Vec4 => (4, bound.integers::<4>().map(|values| values.len())),
            _ => return Err(invalid("invalid custom attribute shape")),
        };
        let count = count
            .ok_or_else(|| invalid("custom integer accessor differs from its checked contract"))?;
        let declaration =
            MeshAccessorDeclaration::new(accessor.row(), accessor.index(), false, lanes)?;
        expected
            .checked_mul(lanes)
            .ok_or_else(|| invalid("accessor logical byte range overflow"))?;
        if count < expected {
            return Err(invalid(
                "custom integer accessor is shorter than its admitted count",
            ));
        }
        if count > expected {
            return Err(invalid(
                "custom integer accessor exceeds its admitted count",
            ));
        }
        Ok(Self(AttributeBinding {
            bound,
            declaration,
            index: accessor.index(),
            active,
        }))
    }

    fn activate(&self) -> SourceResult<ActiveRead<'bytes>> {
        let bound = self.0.bound;
        if let Some(values) = bound.integers::<1>() {
            return Ok(ActiveRead::IntegerOne(IntegerCursor::new(self, values)));
        }
        if let Some(values) = bound.integers::<2>() {
            return Ok(ActiveRead::IntegerTwo(IntegerCursor::new(self, values)));
        }
        if let Some(values) = bound.integers::<3>() {
            return Ok(ActiveRead::IntegerThree(IntegerCursor::new(self, values)));
        }
        if let Some(values) = bound.integers::<4>() {
            return Ok(ActiveRead::IntegerFour(IntegerCursor::new(self, values)));
        }
        Err(GltfFailure::invalid_accessor(
            Some(self.0.index),
            "custom integer accessor differs from its checked contract",
        ))
    }

    fn read_as<T>(
        &self,
        offset: usize,
        output: &mut [T],
        convert: impl Fn(i32) -> T,
    ) -> SourceResult<usize> {
        let mut active = self
            .0
            .active
            .try_borrow_mut()
            .map_err(|_| GltfFailure::internal("glTF attribute source is already reading"))?;
        if offset == 0 {
            *active = self.activate()?;
        }
        match &mut *active {
            ActiveRead::IntegerOne(cursor) => cursor.read(self, offset, output, convert),
            ActiveRead::IntegerTwo(cursor) => cursor.read(self, offset, output, convert),
            ActiveRead::IntegerThree(cursor) => cursor.read(self, offset, output, convert),
            ActiveRead::IntegerFour(cursor) => cursor.read(self, offset, output, convert),
            _ => Err(GltfFailure::internal(
                "glTF attribute source offset is out of sequence",
            )),
        }
    }
}

impl GeometryValueSource<u32, GltfFailure> for IntegerAttributeSource<'_> {
    fn read(&self, offset: usize, output: &mut [u32]) -> SourceResult<usize> {
        self.read_as(offset, output, |value| value as u32)
    }
}

impl GeometryValueSource<i32, GltfFailure> for IntegerAttributeSource<'_> {
    fn read(&self, offset: usize, output: &mut [i32]) -> SourceResult<usize> {
        self.read_as(offset, output, std::convert::identity)
    }
}

pub(in crate::parser) struct IntegerCursor<'bytes, const N: usize> {
    index: usize,
    values: Integers<'bytes, N>,
    observed: MeshAccessorObserved<N>,
    tuple: [i32; N],
    offset: usize,
    scalar_count: usize,
}

impl<'bytes, const N: usize> IntegerCursor<'bytes, N> {
    fn new(source: &IntegerAttributeSource<'bytes>, values: Integers<'bytes, N>) -> Self {
        let scalar_count = values.len() * N;
        Self {
            index: source.0.index,
            values,
            observed: MeshAccessorObserved::new(),
            tuple: [0; N],
            offset: 0,
            scalar_count,
        }
    }

    fn read<T>(
        &mut self,
        source: &IntegerAttributeSource<'_>,
        offset: usize,
        output: &mut [T],
        convert: impl Fn(i32) -> T,
    ) -> SourceResult<usize> {
        let binding = &source.0;
        let invalid = |reason| GltfFailure::invalid_accessor(Some(binding.index), reason);
        if self.index != binding.index
            || offset != self.offset
            || output.len() > self.scalar_count.saturating_sub(offset)
        {
            return Err(GltfFailure::internal(
                "glTF attribute source offset is out of sequence",
            ));
        }
        for value in output.iter_mut() {
            let lane = self.offset % N;
            if lane == 0 {
                let tuple = self.values.next().ok_or_else(|| {
                    invalid("custom integer accessor is shorter than its admitted count")
                })?;
                // All admitted integer components are exact in the F32 bounds check.
                binding.declaration.observe_stored(
                    binding.index,
                    &mut self.observed,
                    tuple.map(|lane| lane as f32),
                )?;
                self.tuple = tuple;
            }
            *value = convert(self.tuple[lane]);
            self.offset += 1;
        }
        if self.offset == self.scalar_count {
            if self.values.next().is_some() {
                return Err(invalid(
                    "custom integer accessor exceeds its admitted count",
                ));
            }
            binding.declaration.finish(binding.index, &self.observed)?;
        }
        Ok(output.len())
    }
}

pub(in crate::parser) struct IndexCursor<'bytes> {
    binding: (usize, usize),
    values: Indices<'bytes>,
    offset: usize,
    count: usize,
}

pub(in crate::parser) struct IndexSource<'bytes> {
    bound: Bound<'bytes>,
    index: usize,
    position_count: usize,
    active: &'bytes RefCell<ActiveRead<'bytes>>,
}

impl<'bytes> IndexSource<'bytes> {
    pub(in crate::parser) fn from_bound(
        accessor: Accessor<'_>,
        bound: Bound<'bytes>,
        count: usize,
        position_count: usize,
        active: &'bytes RefCell<ActiveRead<'bytes>>,
    ) -> SourceResult<Self> {
        let values = bound.indices().ok_or_else(|| {
            GltfFailure::invalid_accessor(Some(accessor.index()), "invalid index accessor encoding")
        })?;
        if values.len() < count {
            return Err(GltfFailure::invalid_document(
                "glTF index stream differs from its admitted count",
            ));
        }
        if values.len() > count {
            return Err(GltfFailure::invalid_document(
                "glTF index stream exceeds its admitted count",
            ));
        }
        Ok(Self {
            bound,
            index: accessor.index(),
            position_count,
            active,
        })
    }
}

impl GeometryValueSource<u32, GltfFailure> for IndexSource<'_> {
    fn read(&self, offset: usize, output: &mut [u32]) -> SourceResult<usize> {
        let mut active = self
            .active
            .try_borrow_mut()
            .map_err(|_| GltfFailure::internal("glTF index source is already reading"))?;
        if offset == 0 {
            let values = self.bound.indices().ok_or_else(|| {
                GltfFailure::invalid_accessor(Some(self.index), "invalid index accessor encoding")
            })?;
            let count = values.len();
            *active = ActiveRead::Indices(IndexCursor {
                binding: (self.index, self.position_count),
                values,
                offset: 0,
                count,
            });
        }
        let ActiveRead::Indices(cursor) = &mut *active else {
            return Err(GltfFailure::internal(
                "glTF index source offset is out of sequence",
            ));
        };
        if cursor.binding != (self.index, self.position_count)
            || offset != cursor.offset
            || output.len() > cursor.count.saturating_sub(offset)
        {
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
        if cursor.offset == cursor.count && cursor.values.next().is_some() {
            return Err(GltfFailure::invalid_document(
                "glTF index stream exceeds its admitted count",
            ));
        }
        Ok(output.len())
    }
}
