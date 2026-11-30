use std::mem::size_of;

use baozi_core::MorphDelta;
use baozi_import::{Diagnostic, ImportError, ImportLimits, ImportMode};

use crate::budget::{DecodeBudget, decoded_array};
use crate::resources::{Buffers, DecodeContext};
use crate::schema::{Document, item};

use super::{Accessor, Component, Layout, Shape, Source, Span, bounds_mismatch, invalid};

#[derive(Clone, Copy)]
struct SparseData<'a> {
    count: usize,
    component: Component,
    indices: Source<'a>,
    values: Source<'a>,
}

struct SparseSpans {
    count: usize,
    component: Component,
    indices: Span,
    values: Span,
}

impl SparseSpans {
    fn new(
        document: &Document,
        accessor: &Accessor,
        layout: Layout,
    ) -> Result<Option<Self>, ImportError> {
        let Some(sparse) = &accessor.sparse else {
            return Ok(None);
        };
        let component = sparse.indices.component_type;
        if sparse.count == 0 || sparse.count > accessor.count || component.unsigned_max().is_none()
        {
            return Err(invalid("invalid sparse accessor count or index component"));
        }
        Ok(Some(Self {
            count: sparse.count,
            component,
            indices: Span::new(
                document,
                sparse.indices.buffer_view,
                sparse.indices.byte_offset.unwrap_or_default(),
                sparse.count,
                Layout::new(Shape::Scalar, component),
                false,
            )?,
            values: Span::new(
                document,
                sparse.values.buffer_view,
                sparse.values.byte_offset.unwrap_or_default(),
                sparse.count,
                layout,
                false,
            )?,
        }))
    }

    fn borrow<'a>(
        self,
        buffers: &'a Buffers<'_>,
        count: usize,
        ctx: &mut impl DecodeContext,
    ) -> Result<SparseData<'a>, ImportError> {
        let indices = self.indices.borrow(buffers, ctx)?;
        let mut previous = None;
        for row in 0..self.count {
            if row.is_multiple_of(4096) {
                ctx.check_cancelled()?;
            }
            let target = self.component.raw(indices.row(row), 0) as usize;
            if target >= count || previous.is_some_and(|last| last >= target) {
                return Err(invalid("sparse indices must be increasing and in range"));
            }
            previous = Some(target);
        }
        Ok(SparseData {
            count: self.count,
            component: self.component,
            indices,
            values: self.values.borrow(buffers, ctx)?,
        })
    }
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
    draco: bool,
}

impl<'a> AccessorData<'a> {
    pub(crate) fn open(
        buffers: &'a Buffers<'_>,
        index: usize,
        maximum: usize,
        vertex: bool,
        ctx: &mut impl DecodeContext,
    ) -> Result<Self, ImportError> {
        let document = buffers.document();
        let accessor = item(&document.accessors, index, "accessor")?;
        ImportLimits::check_count("accessor elements", accessor.count, maximum)?;
        ctx.check_cancelled()?;
        let (layout, divisor) = accessor.layout(
            index,
            accessor.buffer_view.is_some() || accessor.sparse.is_some(),
        )?;
        let base = accessor.base_span(document, layout, vertex)?;
        let sparse = SparseSpans::new(document, accessor, layout)?
            .map(|spans| spans.borrow(buffers, accessor.count, ctx))
            .transpose()?;
        let base = base.map(|span| span.borrow(buffers, ctx)).transpose()?;
        Ok(Self {
            accessor,
            index,
            layout,
            base,
            sparse,
            divisor,
            draco: false,
        })
    }

    pub(crate) fn validate_layout(
        document: &Document,
        index: usize,
        vertex: bool,
    ) -> Result<(), ImportError> {
        let accessor = item(&document.accessors, index, "accessor")?;
        let (layout, _) = accessor.layout(
            index,
            accessor.buffer_view.is_some() || accessor.sparse.is_some(),
        )?;
        if let Some(span) = accessor.base_span(document, layout, vertex)? {
            span.validate_buffer(document)?;
        }
        if let Some(spans) = SparseSpans::new(document, accessor, layout)? {
            spans.indices.validate_buffer(document)?;
            spans.values.validate_buffer(document)?;
        }
        Ok(())
    }

    pub(crate) fn from_packed(
        buffers: &'a Buffers<'_>,
        index: usize,
        bytes: &'a [u8],
        ctx: &mut impl DecodeContext,
    ) -> Result<Self, ImportError> {
        let document = buffers.document();
        let accessor = item(&document.accessors, index, "Draco accessor")?;
        let (layout, divisor) = accessor.layout(index, true)?;
        if accessor.count.checked_mul(layout.stride) != Some(bytes.len()) {
            return Err(invalid("packed accessor length disagrees with its layout"));
        }
        let sparse = SparseSpans::new(document, accessor, layout)?
            .map(|spans| spans.borrow(buffers, accessor.count, ctx))
            .transpose()?;
        Ok(Self {
            accessor,
            index,
            layout,
            base: Some(Source {
                bytes,
                stride: layout.stride,
            }),
            sparse,
            divisor,
            draco: true,
        })
    }

    pub(crate) fn for_each(
        &self,
        ctx: &mut impl DecodeContext,
        emit: impl FnMut(usize, &[f64]) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        self.for_prefix(self.accessor.count, ctx, emit)
    }

    pub(crate) fn for_prefix(
        &self,
        count: usize,
        ctx: &mut impl DecodeContext,
        emit: impl FnMut(usize, &[f64]) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        if count > self.accessor.count {
            return Err(invalid("accessor prefix exceeds its declared count"));
        }
        let mut patches = self
            .sparse
            .into_iter()
            .flat_map(SparseData::entries)
            .peekable();
        let rows = (0..count).map(|row| {
            if patches
                .peek()
                .is_some_and(|&(target, _)| target as usize == row)
            {
                patches.next().map(|(_, bytes)| bytes)
            } else {
                self.base.map(|base| base.row(row))
            }
        });
        self.visit(rows, false, count == self.accessor.count, ctx, emit)
    }

    fn visit(
        &self,
        rows: impl Iterator<Item = Option<&'a [u8]>>,
        missing_zeros: bool,
        complete: bool,
        ctx: &mut impl DecodeContext,
        mut emit: impl FnMut(usize, &[f64]) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        let check_bounds = complete && (self.base.is_some() || self.sparse.is_some());
        let check_min = check_bounds && self.accessor.min.is_some();
        let check_max = check_bounds && self.accessor.max.is_some();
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
        if check_bounds {
            self.check_extrema(&min, &max, ctx)?;
        }
        Ok(())
    }

    fn check_extrema(
        &self,
        min: &[f64],
        max: &[f64],
        ctx: &mut impl DecodeContext,
    ) -> Result<(), ImportError> {
        let mut rounded = false;
        for (declared, observed) in [(&self.accessor.min, min), (&self.accessor.max, max)] {
            for (&bound, &actual) in declared.iter().flatten().zip(observed) {
                let bound = self.accessor.bound(bound);
                if bound == actual {
                    continue;
                }
                if self.draco && ctx.mode() == ImportMode::Lenient {
                    ctx.warn(Diagnostic::warning(
                        "gltf-draco-accessor-bounds",
                        format!(
                            "accessor {} min/max was replaced by the decoded Draco extrema",
                            self.index
                        ),
                    ));
                    return Ok(());
                }
                let tolerance = 1e-6 * bound.abs().max(actual.abs()).max(1.0);
                if self.accessor.component != Component::F32
                    || ctx.mode() == ImportMode::Strict
                    || (bound - actual).abs() > tolerance
                {
                    return Err(bounds_mismatch(self.index));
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
        ctx: &mut impl DecodeContext,
        budget: &DecodeBudget,
    ) -> Result<Vec<[f32; N]>, ImportError> {
        if N != self.accessor.shape.lanes() {
            return Err(invalid("accessor has the wrong number of components"));
        }
        let mut values = budget.array(self.accessor.count, "accessor values")?;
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
        ctx: &mut impl DecodeContext,
        budget: &DecodeBudget,
    ) -> Result<MorphDelta, ImportError> {
        if self.accessor.shape != Shape::Vec3 {
            return Err(invalid("morph accessor must be VEC3"));
        }
        if let (None, Some(sparse)) = (self.base, self.sparse) {
            budget.charge_arrays(&[
                (sparse.count, size_of::<u32>()),
                (sparse.count, size_of::<[f32; 3]>()),
            ])?;
            let mut indices = decoded_array(sparse.count, "morph indices")?;
            let mut values = decoded_array(sparse.count, "morph values")?;
            let rows = sparse.entries().map(|(index, bytes)| {
                indices.push(index);
                Some(bytes)
            });
            self.visit(
                rows,
                sparse.count < self.accessor.count,
                true,
                ctx,
                |_, row| {
                    values.push(std::array::from_fn(|lane| row[lane] as f32));
                    Ok(())
                },
            )?;
            Ok(MorphDelta::Sparse { indices, values })
        } else {
            Ok(MorphDelta::Dense(self.floats(ctx, budget)?))
        }
    }
}
