use std::mem::size_of;
use std::ops::Range;

use baozi_core::MorphDelta;
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportLimits, ImportMode, try_reserve};
use serde::{Deserialize, Deserializer, de};

use crate::integer::{self, Integer};
use crate::mesh::{MeshBudget, decoded_array};
use crate::resources::Resources;
use crate::schema::{Document, item};

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Integer<u16>")]
pub(crate) enum Component {
    I8,
    U8,
    I16,
    U16,
    U32,
    F32,
}

impl TryFrom<Integer<u16>> for Component {
    type Error = &'static str;

    fn try_from(value: Integer<u16>) -> Result<Self, Self::Error> {
        match value.0 {
            5120 => Ok(Self::I8),
            5121 => Ok(Self::U8),
            5122 => Ok(Self::I16),
            5123 => Ok(Self::U16),
            5125 => Ok(Self::U32),
            5126 => Ok(Self::F32),
            _ => Err("invalid glTF accessor component type"),
        }
    }
}

impl Component {
    fn width(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::U32 | Self::F32 => 4,
        }
    }

    pub(crate) fn unsigned_max(self) -> Option<u32> {
        match self {
            Self::U8 => Some(u8::MAX.into()),
            Self::U16 => Some(u16::MAX.into()),
            Self::U32 => Some(u32::MAX),
            _ => None,
        }
    }

    fn divisor(self) -> Option<f64> {
        match self {
            Self::I8 => Some(i8::MAX.into()),
            Self::U8 => Some(u8::MAX.into()),
            Self::I16 => Some(i16::MAX.into()),
            Self::U16 => Some(u16::MAX.into()),
            _ => None,
        }
    }

    fn raw(self, bytes: &[u8], start: usize) -> f64 {
        match self {
            Self::I8 => (bytes[start] as i8).into(),
            Self::U8 => bytes[start].into(),
            Self::I16 => i16::from_le_bytes([bytes[start], bytes[start + 1]]).into(),
            Self::U16 => u16::from_le_bytes([bytes[start], bytes[start + 1]]).into(),
            Self::U32 | Self::F32 => {
                let word = u32::from_le_bytes(std::array::from_fn(|lane| bytes[start + lane]));
                if self == Self::F32 {
                    f32::from_bits(word).into()
                } else {
                    word.into()
                }
            }
        }
    }

    fn accepts_bound(self, value: f64) -> bool {
        let (min, max) = match self {
            Self::I8 => (i8::MIN.into(), i8::MAX.into()),
            Self::U8 => (0.0, u8::MAX.into()),
            Self::I16 => (i16::MIN.into(), i16::MAX.into()),
            Self::U16 => (0.0, u16::MAX.into()),
            Self::U32 => (0.0, u32::MAX.into()),
            Self::F32 => return (value as f32).is_finite(),
        };
        value >= min && value <= max && value.fract() == 0.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub(crate) enum Shape {
    Scalar,
    Vec2,
    Vec3,
    Vec4,
    Mat2,
    Mat3,
    Mat4,
}

impl Shape {
    fn dimensions(self) -> (usize, usize) {
        match self {
            Self::Scalar => (1, 1),
            Self::Vec2 => (1, 2),
            Self::Vec3 => (1, 3),
            Self::Vec4 => (1, 4),
            Self::Mat2 => (2, 2),
            Self::Mat3 => (3, 3),
            Self::Mat4 => (4, 4),
        }
    }

    pub(crate) fn lanes(self) -> usize {
        let (columns, rows) = self.dimensions();
        columns * rows
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Accessor {
    #[serde(default, deserialize_with = "integer::optional")]
    buffer_view: Option<usize>,
    #[serde(default, deserialize_with = "integer::optional")]
    byte_offset: Option<usize>,
    #[serde(rename = "componentType")]
    component: Component,
    #[serde(deserialize_with = "integer::deserialize")]
    count: usize,
    #[serde(rename = "type")]
    shape: Shape,
    normalized: Option<bool>,
    min: Option<Vec<f64>>,
    max: Option<Vec<f64>>,
    sparse: Option<Sparse>,
}

impl Accessor {
    pub(crate) fn count(&self) -> usize {
        self.count
    }

    pub(crate) fn encoding(&self) -> (Shape, Component, bool) {
        (self.shape, self.component, self.normalized.unwrap_or(false))
    }

    pub(crate) fn has_bounds(&self) -> bool {
        self.min.is_some() && self.max.is_some()
    }

    pub(crate) fn scalar_max(&self) -> Option<f64> {
        match (self.shape, self.max.as_deref()) {
            (Shape::Scalar, Some(&[max])) if max.is_finite() => Some(self.bound(max)),
            _ => None,
        }
    }

    fn bound(&self, value: f64) -> f64 {
        if self.component == Component::F32 {
            f64::from(value as f32)
        } else {
            value
        }
    }

    fn check_bounds(&self) -> Result<(), ImportError> {
        let bounds = [&self.min, &self.max].into_iter().flatten();
        if bounds.into_iter().any(|bound| {
            bound.len() != self.shape.lanes()
                || bound
                    .iter()
                    .any(|&value| !self.component.accepts_bound(value))
        }) {
            return Err(invalid("invalid accessor min/max components"));
        }
        if let (Some(min), Some(max)) = (&self.min, &self.max)
            && min
                .iter()
                .zip(max)
                .any(|(&min, &max)| self.bound(min) > self.bound(max))
        {
            return Err(invalid("accessor min exceeds max"));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Sparse {
    #[serde(deserialize_with = "integer::deserialize")]
    count: usize,
    #[serde(deserialize_with = "deserialize_sparse_indices")]
    indices: SparseIndices,
    values: SparseView,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SparseView {
    #[serde(deserialize_with = "integer::deserialize")]
    buffer_view: usize,
    #[serde(default, deserialize_with = "integer::optional")]
    byte_offset: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SparseIndices {
    #[serde(deserialize_with = "integer::deserialize")]
    buffer_view: usize,
    #[serde(default, deserialize_with = "integer::optional")]
    byte_offset: Option<usize>,
    component_type: Component,
}

fn deserialize_sparse_indices<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<SparseIndices, D::Error> {
    struct Object;

    impl<'de> de::Visitor<'de> for Object {
        type Value = SparseIndices;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a sparse indices object")
        }

        fn visit_map<M: de::MapAccess<'de>>(self, entries: M) -> Result<Self::Value, M::Error> {
            SparseIndices::deserialize(de::value::MapAccessDeserializer::new(entries))
        }
    }

    input.deserialize_map(Object)
}

#[derive(Clone, Copy)]
struct Layout {
    component: Component,
    width: usize,
    rows: usize,
    column_stride: usize,
    alignment: usize,
    stride: usize,
    occupied: usize,
}

impl Layout {
    fn new(shape: Shape, component: Component) -> Self {
        let (columns, rows) = shape.dimensions();
        let width = component.width();
        let alignment = if columns > 1 { 4 } else { width };
        let column_stride = (rows * width).next_multiple_of(alignment);
        Self {
            component,
            width,
            rows,
            column_stride,
            alignment,
            stride: columns * column_stride,
            // Only the start of each matrix column needs padding alignment.
            occupied: (columns - 1) * column_stride + rows * width,
        }
    }

    fn raw(self, bytes: &[u8], lane: usize) -> f64 {
        let start = (lane / self.rows) * self.column_stride + (lane % self.rows) * self.width;
        self.component.raw(bytes, start)
    }
}

struct Span {
    view: usize,
    range: Range<usize>,
    stride: usize,
}

impl Span {
    fn new(
        document: &Document,
        view: usize,
        offset: usize,
        count: usize,
        layout: Layout,
        vertex: bool,
    ) -> Result<Self, ImportError> {
        let desc = item(&document.buffer_views, view, "accessor buffer view")?;
        let absolute = desc
            .byte_offset
            .unwrap_or(0)
            .checked_add(offset)
            .ok_or_else(|| invalid("accessor offset overflow"))?;
        let stride = desc.byte_stride.unwrap_or(layout.stride);
        if !offset.is_multiple_of(layout.width)
            || !absolute.is_multiple_of(layout.alignment)
            || (vertex
                && (!offset.is_multiple_of(4)
                    || !absolute.is_multiple_of(4)
                    || (count > 1 && !stride.is_multiple_of(4))))
            || desc.byte_stride.is_some_and(|stride| {
                !vertex
                    || !(4..=252).contains(&stride)
                    || !stride.is_multiple_of(4)
                    || stride < layout.stride
                    || stride > desc.byte_length
            })
        {
            return Err(invalid("invalid accessor alignment or byte stride"));
        }
        let end = count
            .checked_sub(1)
            .and_then(|last| last.checked_mul(stride))
            .and_then(|last| offset.checked_add(last))
            .and_then(|last| last.checked_add(layout.occupied))
            .filter(|&end| end > offset && end <= desc.byte_length)
            .ok_or_else(|| invalid("accessor span exceeds its buffer view"))?;
        Ok(Self {
            view,
            range: offset..end,
            stride,
        })
    }

    fn borrow<'a>(
        self,
        resources: &'a Resources<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Source<'a>, ImportError> {
        let bytes = resources
            .view(self.view, ctx)?
            .get(self.range)
            .ok_or_else(|| invalid("accessor span exceeds available bytes"))?;
        Ok(Source {
            bytes,
            stride: self.stride,
        })
    }
}

#[derive(Clone, Copy)]
struct Source<'a> {
    bytes: &'a [u8],
    stride: usize,
}

impl<'a> Source<'a> {
    fn row(self, row: usize) -> &'a [u8] {
        // Span::new checked the start and occupied length of the last row.
        &self.bytes[row * self.stride..]
    }
}

#[derive(Clone, Copy)]
struct SparseData<'a> {
    count: usize,
    component: Component,
    indices: Source<'a>,
    values: Source<'a>,
}

impl<'a> SparseData<'a> {
    fn entries(self) -> impl Iterator<Item = (u32, &'a [u8])> {
        (0..self.count).map(move |row| {
            (
                self.component.raw(self.indices.row(row), 0) as u32,
                self.values.row(row),
            )
        })
    }
}

pub(crate) struct AccessorData<'a> {
    accessor: &'a Accessor,
    index: usize,
    layout: Layout,
    base: Option<Source<'a>>,
    sparse: Option<SparseData<'a>>,
    divisor: Option<f64>,
}

impl<'a> AccessorData<'a> {
    pub(crate) fn open(
        document: &'a Document,
        resources: &'a Resources<'_>,
        index: usize,
        maximum: usize,
        vertex: bool,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let accessor = item(&document.accessors, index, "accessor")?;
        let (shape, component, normalized) = accessor.encoding();
        ImportLimits::check_count("accessor elements", accessor.count, maximum)?;
        ctx.check_cancelled()?;
        if accessor.count == 0 || (accessor.buffer_view.is_none() && accessor.byte_offset.is_some())
        {
            return Err(invalid("invalid accessor count or byte offset"));
        }
        let divisor = if normalized {
            Some(
                component
                    .divisor()
                    .ok_or_else(|| invalid("invalid normalized accessor component"))?,
            )
        } else {
            None
        };
        accessor.check_bounds()?;
        let layout = Layout::new(shape, component);
        let base = accessor
            .buffer_view
            .map(|view| {
                Span::new(
                    document,
                    view,
                    accessor.byte_offset.unwrap_or_default(),
                    accessor.count,
                    layout,
                    vertex,
                )
            })
            .transpose()?;
        let sparse = if let Some(sparse) = &accessor.sparse {
            let component = sparse.indices.component_type;
            if sparse.count == 0
                || sparse.count > accessor.count
                || component.unsigned_max().is_none()
            {
                return Err(invalid("invalid sparse accessor count or index component"));
            }
            let indices = &sparse.indices;
            let values = &sparse.values;
            let index_span = Span::new(
                document,
                indices.buffer_view,
                indices.byte_offset.unwrap_or_default(),
                sparse.count,
                Layout::new(Shape::Scalar, component),
                false,
            )?;
            let value_span = Span::new(
                document,
                values.buffer_view,
                values.byte_offset.unwrap_or_default(),
                sparse.count,
                layout,
                false,
            )?;
            let indices = index_span.borrow(resources, ctx)?;
            let mut previous = None;
            for row in 0..sparse.count {
                if row.is_multiple_of(4096) {
                    ctx.check_cancelled()?;
                }
                let target = component.raw(indices.row(row), 0) as usize;
                if target >= accessor.count || previous.is_some_and(|last| last >= target) {
                    return Err(invalid("sparse indices must be increasing and in range"));
                }
                previous = Some(target);
            }
            Some(SparseData {
                count: sparse.count,
                component,
                indices,
                values: value_span.borrow(resources, ctx)?,
            })
        } else {
            None
        };
        let base = base.map(|span| span.borrow(resources, ctx)).transpose()?;
        Ok(Self {
            accessor,
            index,
            layout,
            base,
            sparse,
            divisor,
        })
    }

    pub(crate) fn for_each(
        &self,
        ctx: &mut ImportContext<'_>,
        emit: impl FnMut(usize, &[f64]) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        let mut patches = self
            .sparse
            .into_iter()
            .flat_map(SparseData::entries)
            .peekable();
        let rows = (0..self.accessor.count).map(|row| {
            if patches
                .peek()
                .is_some_and(|&(target, _)| target as usize == row)
            {
                patches.next().map(|(_, bytes)| bytes)
            } else {
                self.base.map(|base| base.row(row))
            }
        });
        self.visit(rows, false, ctx, emit)
    }

    fn visit(
        &self,
        rows: impl Iterator<Item = Option<&'a [u8]>>,
        missing_zeros: bool,
        ctx: &mut ImportContext<'_>,
        mut emit: impl FnMut(usize, &[f64]) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        let has_data = self.base.is_some() || self.sparse.is_some();
        let check_min = has_data && self.accessor.min.is_some();
        let check_max = has_data && self.accessor.max.is_some();
        let mut min = [f64::INFINITY; 16];
        let mut max = [f64::NEG_INFINITY; 16];
        if missing_zeros {
            min.fill(0.0);
            max.fill(0.0);
        }
        let mut components = [0.0; 16];
        let values = &mut components[..self.accessor.shape.lanes()];
        for (row, bytes) in rows.enumerate() {
            if row.is_multiple_of(4096) {
                ctx.check_cancelled()?;
            }
            for (lane, value) in values.iter_mut().enumerate() {
                let raw = bytes.map_or(0.0, |bytes| self.layout.raw(bytes, lane));
                if !raw.is_finite() {
                    return Err(self.non_finite());
                }
                if check_min {
                    min[lane] = min[lane].min(raw);
                }
                if check_max {
                    max[lane] = max[lane].max(raw);
                }
                // Widen before division so each normalized integer rounds only once to f32.
                *value = self
                    .divisor
                    .map_or(raw, |divisor| (raw / divisor).max(-1.0));
            }
            emit(row, values)?;
        }
        if has_data {
            self.check_extrema(&min, &max, ctx)?;
        }
        Ok(())
    }

    fn check_extrema(
        &self,
        min: &[f64],
        max: &[f64],
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let mut rounded = false;
        for (declared, observed) in [(&self.accessor.min, min), (&self.accessor.max, max)] {
            for (&bound, &actual) in declared.iter().flatten().zip(observed) {
                let bound = self.accessor.bound(bound);
                if bound == actual {
                    continue;
                }
                let tolerance = 1e-6 * bound.abs().max(actual.abs()).max(1.0);
                if self.accessor.component != Component::F32
                    || ctx.mode() == ImportMode::Strict
                    || (bound - actual).abs() > tolerance
                {
                    return Err(invalid(format!(
                        "accessor {} min/max disagrees with its data",
                        self.index
                    )));
                }
                rounded = true;
            }
        }
        if rounded {
            ctx.warn(Diagnostic::warning(
                "gltf-accessor-bounds",
                format!("accessor {} has rounded min/max bounds", self.index),
            ));
        }
        Ok(())
    }

    fn non_finite(&self) -> ImportError {
        invalid(format!("accessor {} contains non-finite data", self.index))
    }

    pub(crate) fn floats<const N: usize>(
        &self,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<[f32; N]>, ImportError> {
        self.floats_with_budget(ctx, None)
    }

    pub(crate) fn floats_with_budget<const N: usize>(
        &self,
        ctx: &mut ImportContext<'_>,
        budget: Option<&mut MeshBudget>,
    ) -> Result<Vec<[f32; N]>, ImportError> {
        if N != self.accessor.shape.lanes() {
            return Err(invalid("accessor has the wrong number of components"));
        }
        let mut values = if let Some(budget) = budget {
            budget.array(self.accessor.count, "accessor values", ctx.limits())?
        } else {
            let mut values = Vec::new();
            try_reserve(&mut values, self.accessor.count, "accessor values")?;
            values
        };
        if cfg!(target_endian = "little")
            && self.layout.component == Component::F32
            && self.sparse.is_none()
            && let Some(base) = self.base.filter(|base| base.stride == self.layout.stride)
            && let Ok(scalars) = bytemuck::try_cast_slice::<u8, f32>(base.bytes)
        {
            let (rows, _) = scalars.as_chunks::<N>();
            let check_bounds = self.accessor.min.is_some() || self.accessor.max.is_some();
            let mut min = [f32::INFINITY; N];
            let mut max = [f32::NEG_INFINITY; N];
            for chunk in rows.chunks(4096) {
                ctx.check_cancelled()?;
                if !chunk.iter().flatten().all(|value| value.is_finite()) {
                    return Err(self.non_finite());
                }
                if check_bounds {
                    for row in chunk {
                        for (lane, &value) in row.iter().enumerate() {
                            min[lane] = min[lane].min(value);
                            max[lane] = max[lane].max(value);
                        }
                    }
                }
                values.extend_from_slice(chunk);
            }
            self.check_extrema(&min.map(f64::from), &max.map(f64::from), ctx)?;
            return Ok(values);
        }
        self.for_each(ctx, |_, row| {
            values.push(std::array::from_fn(|lane| row[lane] as f32));
            Ok(())
        })?;
        Ok(values)
    }

    pub(crate) fn morph_delta(
        &self,
        ctx: &mut ImportContext<'_>,
        budget: &mut MeshBudget,
    ) -> Result<MorphDelta, ImportError> {
        if self.accessor.shape != Shape::Vec3 {
            return Err(invalid("morph accessor must be VEC3"));
        }
        if let (None, Some(sparse)) = (self.base, self.sparse) {
            budget.charge_arrays(
                &[
                    (sparse.count, size_of::<u32>()),
                    (sparse.count, size_of::<[f32; 3]>()),
                ],
                ctx.limits(),
            )?;
            let mut indices = decoded_array(sparse.count, "morph indices")?;
            let mut values = decoded_array(sparse.count, "morph values")?;
            let rows = sparse.entries().map(|(index, bytes)| {
                indices.push(index);
                Some(bytes)
            });
            self.visit(rows, sparse.count < self.accessor.count, ctx, |_, row| {
                values.push(std::array::from_fn(|lane| row[lane] as f32));
                Ok(())
            })?;
            Ok(MorphDelta::Sparse { indices, values })
        } else {
            Ok(MorphDelta::Dense(
                self.floats_with_budget(ctx, Some(budget))?,
            ))
        }
    }
}

pub(crate) fn read_f32<const N: usize>(
    document: &Document,
    resources: &Resources<'_>,
    index: usize,
    maximum: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<Vec<[f32; N]>, ImportError> {
    let accessor = item(&document.accessors, index, "accessor")?;
    let (shape, component, normalized) = accessor.encoding();
    if shape.lanes() != N || component != Component::F32 || normalized {
        return Err(invalid(format!(
            "accessor {index} has the wrong float encoding"
        )));
    }
    AccessorData::open(document, resources, index, maximum, false, ctx)?.floats(ctx)
}

fn invalid(message: impl Into<String>) -> ImportError {
    ImportError::invalid_data(message)
}
