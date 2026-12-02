mod decode;

use std::ops::Range;

use baozi_import::ImportError;
use serde::{Deserialize, Deserializer, de};

use crate::integer::{self, Integer};
use crate::resources::{Buffers, DecodeContext};
use crate::schema::{Document, item};

pub(crate) use decode::AccessorData;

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

    pub(crate) fn normalization_divisor(self) -> Option<f64> {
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

    fn check_bounds(&self, index: usize, has_data: bool) -> Result<(), ImportError> {
        let bounds = [&self.min, &self.max];
        if bounds.into_iter().flatten().any(|bound| {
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
        if !has_data
            && bounds
                .into_iter()
                .flatten()
                .flatten()
                .any(|&value| self.bound(value) != 0.0)
        {
            return Err(bounds_mismatch(index));
        }
        Ok(())
    }

    fn layout(&self, index: usize, has_data: bool) -> Result<(Layout, Option<f64>), ImportError> {
        if self.count == 0 {
            return Err(invalid("invalid accessor count or byte offset"));
        }
        let (shape, component, normalized) = self.encoding();
        let divisor = if normalized {
            Some(
                component
                    .normalization_divisor()
                    .ok_or_else(|| invalid("invalid normalized accessor component"))?,
            )
        } else {
            None
        };
        self.check_bounds(index, has_data)?;
        Ok((Layout::new(shape, component), divisor))
    }

    fn base_span(
        &self,
        document: &Document,
        layout: Layout,
        vertex: bool,
    ) -> Result<Option<Span>, ImportError> {
        if self.buffer_view.is_none() && self.byte_offset.is_some() {
            return Err(invalid("invalid accessor count or byte offset"));
        }
        self.buffer_view
            .map(|view| {
                Span::new(
                    document,
                    view,
                    self.byte_offset.unwrap_or_default(),
                    self.count,
                    layout,
                    vertex,
                )
            })
            .transpose()
    }

    pub(crate) fn can_use_backing_data(&self, excluded_view: usize, buffers: &Buffers<'_>) -> bool {
        let available = |view| view != excluded_view && buffers.has_view_backing(view);
        // Without a buffer view, an accessor starts at zero. Authored bounds may
        // describe the compressed payload instead, in which case it is not a fallback.
        let implicit_zeros = [&self.min, &self.max].into_iter().all(|bound| {
            bound.as_ref().is_none_or(|values| {
                values.len() == self.shape.lanes()
                    && values.iter().all(|&value| self.bound(value) == 0.0)
            })
        });
        (self.buffer_view.is_some() || self.sparse.is_some() || implicit_zeros)
            && self.buffer_view.is_none_or(available)
            && self.sparse.as_ref().is_none_or(|sparse| {
                available(sparse.indices.buffer_view) && available(sparse.values.buffer_view)
            })
    }

    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub(crate) fn view_indices(&self, include_base: bool) -> impl Iterator<Item = usize> + '_ {
        self.buffer_view.filter(|_| include_base).into_iter().chain(
            self.sparse
                .iter()
                .flat_map(|sparse| [sparse.indices.buffer_view, sparse.values.buffer_view]),
        )
    }

    pub(crate) fn packed_byte_len(&self, index: usize) -> Result<usize, ImportError> {
        let (layout, _) = self.layout(index, true)?;
        self.count
            .checked_mul(layout.stride)
            .ok_or_else(|| invalid("packed accessor byte length overflow"))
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
        // Vertex rows stay four-byte spaced inside the view. Absolute offsets follow component alignment.
        if !offset.is_multiple_of(layout.width)
            || !absolute.is_multiple_of(layout.alignment)
            || (vertex && (!offset.is_multiple_of(4) || (count > 1 && !stride.is_multiple_of(4))))
            || desc.byte_stride.is_some_and(|stride| {
                !vertex
                    || !(4..=252).contains(&stride)
                    || !stride.is_multiple_of(4)
                    || stride < layout.stride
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
        buffers: &'a Buffers<'_>,
        ctx: &mut impl DecodeContext,
    ) -> Result<Source<'a>, ImportError> {
        let bytes = buffers
            .view(self.view, ctx)?
            .get(self.range)
            .ok_or_else(|| invalid("accessor span exceeds available bytes"))?;
        Ok(Source {
            bytes,
            stride: self.stride,
            #[cfg(feature = "meshopt")]
            quaternion_filtered: buffers.is_quaternion_filtered(self.view),
            #[cfg(not(feature = "meshopt"))]
            quaternion_filtered: false,
        })
    }

    fn validate_buffer(&self, document: &Document) -> Result<(), ImportError> {
        let view = &document.buffer_views[self.view];
        let buffer = item(&document.buffers, view.buffer, "buffer")?;
        crate::resources::buffer_range(
            view.byte_offset.unwrap_or_default(),
            view.byte_length,
            buffer.byte_length,
        )?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Source<'a> {
    bytes: &'a [u8],
    stride: usize,
    quaternion_filtered: bool,
}

struct SourceRow<'a> {
    bytes: &'a [u8],
    quaternion_filtered: bool,
}

impl<'a> Source<'a> {
    fn row(self, row: usize) -> SourceRow<'a> {
        // Span::new checked the start and occupied length of the last row.
        SourceRow {
            bytes: &self.bytes[row * self.stride..],
            quaternion_filtered: self.quaternion_filtered,
        }
    }
}

fn bounds_mismatch(index: usize) -> ImportError {
    invalid(format!("accessor {index} min/max disagrees with its data"))
}

fn invalid(message: impl Into<String>) -> ImportError {
    ImportError::invalid_data(message)
}
