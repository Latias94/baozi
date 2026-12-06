use std::{
    collections::HashSet,
    hash::{Hash, Hasher},
    ops::Range,
};

use baozi_core::{
    AttributeDomain, CustomAttributeData, InfluenceRows, MorphDelta, Positions, Primitive, Scene,
    TexcoordValues,
};

use super::{
    float_scale::{canonical_f32_bits as key_f32, canonical_f64_bits as key_f64},
    ordered,
    topology::{
        checked_vertex, checkpoint, face_width, lower_strips_with_context, output_corner_count,
        validate_topology,
    },
    vertex_map::{Rows, VertexMap, VertexSource, face_sizes, filled, index32, is_strip, reserved},
};
use crate::{
    PassContext, PostProcessBudget, PostProcessError, PostProcessErrorKind, PostProcessPass,
};

mod budget;
mod indexed_keys;

use indexed_keys::IndexedKeys;

/// Promotes corner and face channels to vertices and welds identical vertex tuples.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnifyAndJoinVertices;

/// Direct outcomes from vertex unification and welding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnifyAndJoinVerticesStats {
    /// Primitives where the pass installed a unified layout or an index stream.
    pub primitives_updated: usize,
    /// Distinct source vertex contributions merged into equivalent output vertices.
    pub vertices_merged: usize,
    /// Source vertices removed because no corner referenced them.
    pub vertices_removed_unreferenced: usize,
    /// Additional vertices needed to keep distinct corner or face attribute tuples.
    pub vertices_split: usize,
    /// Total source vertex rows.
    pub vertices_before: usize,
    /// Total output vertex rows.
    pub vertices_after: usize,
}

impl UnifyAndJoinVerticesStats {
    fn add(&mut self, other: Self) {
        self.primitives_updated += other.primitives_updated;
        self.vertices_merged += other.vertices_merged;
        self.vertices_removed_unreferenced += other.vertices_removed_unreferenced;
        self.vertices_split += other.vertices_split;
        self.vertices_before += other.vertices_before;
        self.vertices_after += other.vertices_after;
    }
}

impl UnifyAndJoinVertices {
    /// Returns one unified primitive without modifying the source.
    /// Checks the exact index count before expanding the topology and stops when adding a
    /// unique vertex would exceed `max_vertices`. The context's budget can further limit the
    /// operation's output vertices, indices, and estimated buffer allocations.
    pub fn unify_primitive(
        source: &Primitive,
        max_vertices: usize,
        max_indices: usize,
        context: &PassContext<'_>,
    ) -> Result<Primitive, PostProcessError> {
        context.check_cancelled()?;
        let mut budget = context.budget();
        budget.max_vertices = budget.max_vertices.min(max_vertices);
        budget.max_indices = budget.max_indices.min(max_indices);
        let edit = join(source, &mut budget, context, true)?;
        let mut output = edit.replacement.unwrap_or_else(|| source.clone());
        if let Some(indices) = edit.indices {
            output.indices = Some(indices);
        }
        context.check_cancelled()?;
        Ok(output)
    }

    /// Unifies and welds primitives with the context's budget and reports actual edits.
    ///
    /// Output vertex and index limits apply across the pass. Bounded runs reserve deduplication
    /// buffers first, then reserve copy buffers for primitives that need replacement.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<UnifyAndJoinVerticesStats, PostProcessError> {
        context.check_cancelled()?;
        let mut budget = context.budget();
        let mut stats = UnifyAndJoinVerticesStats::default();
        if budget::is_bounded(budget) {
            for primitive in ordered::primitives(&mut scene.meshes) {
                let edit = join(primitive, &mut budget, context, false)?;
                stats.add(edit.apply(primitive));
            }
        } else {
            let workers = ordered::primitive_workers(context, &scene.meshes, ordered::rows);
            ordered::for_each(
                ordered::primitives(&mut scene.meshes),
                context,
                workers,
                |_, primitive, context, edit| {
                    *edit = join(primitive, &mut context.budget(), context, false)?;
                    Ok(())
                },
                |primitive, edit| stats.add(JoinEdit::apply(edit, primitive)),
            )?;
        }
        context.check_cancelled()?;
        Ok(stats)
    }
}

impl PostProcessPass for UnifyAndJoinVertices {
    fn name(&self) -> &'static str {
        "unify_and_join_vertices"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, context).map(|_| ())
    }
}

#[derive(Default)]
struct JoinEdit {
    replacement: Option<Primitive>,
    indices: Option<Vec<u32>>,
    stats: UnifyAndJoinVerticesStats,
}

impl JoinEdit {
    fn apply(self, primitive: &mut Primitive) -> UnifyAndJoinVerticesStats {
        ordered::replace(primitive, self.replacement);
        if let Some(indices) = self.indices {
            primitive.indices = Some(indices);
        }
        self.stats
    }
}

fn join(
    primitive: &Primitive,
    budget: &mut PostProcessBudget,
    context: &PassContext<'_>,
    copy_unmodified: bool,
) -> Result<JoinEdit, PostProcessError> {
    context.check_cancelled()?;
    let mut edit = JoinEdit::default();
    let output_indices = prepare_join(primitive, budget, context, &mut edit, copy_unmodified)?;
    edit.stats.vertices_before = primitive.positions.len();
    edit.stats.primitives_updated =
        usize::from(edit.replacement.is_some() || edit.indices.is_some());
    budget.max_vertices -= edit.stats.vertices_after;
    budget.max_indices -= output_indices;
    Ok(edit)
}

fn prepare_join(
    primitive: &Primitive,
    budget: &mut PostProcessBudget,
    context: &PassContext<'_>,
    edit: &mut JoinEdit,
    copy_unmodified: bool,
) -> Result<usize, PostProcessError> {
    if primitive
        .smoothing_groups
        .as_ref()
        .is_some_and(|groups| groups.len() != primitive.face_count())
    {
        return Err(PostProcessError::invalid(
            "smoothing group count does not match face count",
        ));
    }
    budget::charge_columns(budget, primitive)?;
    let columns = KeyLayout::columns_for(primitive)?;
    let vertex_only = columns
        .iter()
        .all(|column| column.domain == AttributeDomain::Vertex);
    let lower_strips = !vertex_only && is_strip(primitive.topology);
    let index_count = if lower_strips {
        output_corner_count(primitive.face_count(), face_width(primitive.topology))?
    } else {
        primitive.corner_count()
    };
    if index_count > budget.max_indices {
        return Err(PostProcessErrorKind::LimitExceeded(format!(
            "output index limit exceeded ({index_count} needed, {} available)",
            budget.max_indices
        ))
        .into());
    }
    budget::charge_working_buffers(budget, primitive, !vertex_only, index_count, context)?;
    if vertex_only {
        join_vertex_rows(primitive, columns, budget, context, edit, copy_unmodified)?;
    } else {
        join_unified_rows(primitive, columns, budget, index_count, context, edit)?;
    }
    Ok(index_count)
}

fn join_vertex_rows<'a>(
    primitive: &'a Primitive,
    columns: Vec<Column<'a>>,
    budget: &mut PostProcessBudget,
    context: &PassContext<'_>,
    edit: &mut JoinEdit,
    copy_unmodified: bool,
) -> Result<(), PostProcessError> {
    validate_topology(primitive, Some(context))?;
    let count = primitive.positions.len();
    let referenced = if primitive.indices.is_some() {
        let mut referenced = filled(count, false)?;
        for corner in 0..primitive.corner_count() {
            checkpoint(Some(context), corner)?;
            referenced[checked_vertex(primitive, corner)?] = true;
        }
        Some(referenced)
    } else {
        None
    };
    let layout = KeyLayout::new(primitive, columns, context)?;
    let mut keys = IndexedKeys::new(primitive, budget.max_vertices)?;
    let mut vertices = Vec::new();
    let mut old_to_new = filled(count, 0)?;
    let mut removed_unused = 0;
    let vertex_source = |vertex| VertexSource {
        vertex,
        corner: 0,
        face: 0,
    };
    for (vertex, mapped) in old_to_new.iter_mut().enumerate() {
        checkpoint(Some(context), vertex)?;
        if referenced.as_ref().is_some_and(|used| !used[vertex]) {
            removed_unused += 1;
            continue;
        }
        *mapped = keys.intern(&layout, vertex_source(vertex), &vertices, vertex_source)?;
        if *mapped as usize == vertices.len() {
            vertices.try_reserve(1)?;
            vertices.push(vertex);
        }
    }
    drop(keys);
    edit.stats.vertices_after = vertices.len();
    edit.stats.vertices_removed_unreferenced = removed_unused;
    edit.stats.vertices_merged = count - removed_unused - vertices.len();
    if vertices.len() == count {
        if copy_unmodified {
            budget::charge_clone(budget, primitive, &layout.columns, context)?;
        }
        if primitive.indices.is_none() {
            edit.indices = Some(old_to_new);
        }
    } else {
        budget::charge_replacement(
            budget,
            primitive,
            &layout.columns,
            vertices.len(),
            false,
            context,
        )?;
        let indices = if let Some(indices) = &primitive.indices {
            budget::charge_indices(budget, indices.len())?;
            let mut remapped = reserved(indices.len())?;
            for (corner, &index) in indices.iter().enumerate() {
                checkpoint(Some(context), corner)?;
                remapped.push(old_to_new[index as usize]);
            }
            remapped
        } else {
            old_to_new
        };
        let mut result = VertexMap::Separate {
            vertices: &vertices,
            corners: Rows::range(0..primitive.corner_count()),
        }
        .remap_with_context(
            primitive,
            Rows::range(0..primitive.face_count()),
            Some(indices),
            Some(context),
        )?;
        if removed_unused != 0 {
            result.bounds = None;
        }
        edit.replacement = Some(result);
    }
    Ok(())
}

fn join_unified_rows<'a>(
    primitive: &'a Primitive,
    columns: Vec<Column<'a>>,
    budget: &mut PostProcessBudget,
    index_count: usize,
    context: &PassContext<'_>,
    edit: &mut JoinEdit,
) -> Result<(), PostProcessError> {
    let mut lowered;
    let (source, columns) = if is_strip(primitive.topology) {
        budget::charge_strip_copy(budget, primitive, &columns, index_count, context)?;
        lowered = primitive.clone();
        lower_strips_with_context(&mut lowered, Some(context))?;
        (&lowered, KeyLayout::columns_for(&lowered)?)
    } else {
        (primitive, columns)
    };
    let faces = face_sizes(source, context)?;
    let layout = KeyLayout::new(source, columns, context)?;
    let mut keys = IndexedKeys::new(source, budget.max_vertices)?;
    let mut vertices = Vec::new();
    let mut indices = reserved(index_count)?;
    let mut referenced = filled(source.positions.len(), false)?;
    let mut referenced_count = 0;
    let mut additional_sources = HashSet::new();
    let mut corner = 0usize;
    for (face, width) in faces.enumerate() {
        for _ in 0..width {
            checkpoint(Some(context), corner)?;
            let vertex = checked_vertex(source, corner)?;
            let origin = VertexSource {
                vertex,
                corner,
                face,
            };
            let index = keys.intern(&layout, origin, &vertices, std::convert::identity)?;
            let output = index as usize;
            if output == vertices.len() {
                vertices.try_reserve(1)?;
                vertices.push(origin);
            } else if vertices[output].vertex != vertex {
                additional_sources.try_reserve(1)?;
                additional_sources.insert((vertex, index));
            }
            referenced_count += usize::from(!referenced[vertex]);
            referenced[vertex] = true;
            indices.push(index);
            corner += 1;
        }
    }
    drop(keys);
    // Each output already has one source representative. The set counts the other
    // distinct (source, output) relations, independently of who became representative.
    edit.stats.vertices_merged = additional_sources.len();
    edit.stats.vertices_split = vertices.len() + additional_sources.len() - referenced_count;
    edit.stats.vertices_removed_unreferenced = source.positions.len() - referenced_count;
    edit.stats.vertices_after = vertices.len();
    drop((additional_sources, referenced));
    budget::charge_replacement(
        budget,
        source,
        &layout.columns,
        vertices.len(),
        true,
        context,
    )?;
    let mut result = VertexMap::Unified(&vertices).remap_with_context(
        source,
        Rows::range(0..source.face_count()),
        Some(indices),
        Some(context),
    )?;
    result.bounds = None;
    edit.replacement = Some(result);
    Ok(())
}

fn invalid_layout() -> PostProcessError {
    PostProcessError::invalid("invalid source vertex or attribute layout for welding")
}

#[derive(Clone, Copy)]
enum Scalars<'a> {
    F32(&'a [f32]),
    F64(&'a [f64]),
    I32(&'a [i32]),
    U32(&'a [u32]),
}

impl Eq for Scalars<'_> {}

impl PartialEq for Scalars<'_> {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::F32(a), Self::F32(b)) => a
                .iter()
                .copied()
                .map(key_f32)
                .eq(b.iter().copied().map(key_f32)),
            (Self::F64(a), Self::F64(b)) => a
                .iter()
                .copied()
                .map(key_f64)
                .eq(b.iter().copied().map(key_f64)),
            (Self::I32(a), Self::I32(b)) => a == b,
            (Self::U32(a), Self::U32(b)) => a == b,
            _ => false,
        }
    }
}

impl Hash for Scalars<'_> {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        match *self {
            Self::F32(values) => values.iter().for_each(|&value| key_f32(value).hash(hasher)),
            Self::F64(values) => values.iter().for_each(|&value| key_f64(value).hash(hasher)),
            Self::I32(values) => values.hash(hasher),
            Self::U32(values) => values.hash(hasher),
        }
    }
}

impl<'a> Scalars<'a> {
    fn slice(self, range: Range<usize>) -> Self {
        match self {
            Self::F32(values) => Self::F32(&values[range]),
            Self::F64(values) => Self::F64(&values[range]),
            Self::I32(values) => Self::I32(&values[range]),
            Self::U32(values) => Self::U32(&values[range]),
        }
    }
}

struct Column<'a> {
    domain: AttributeDomain,
    lanes: usize,
    values: Scalars<'a>,
}

impl<'a> Column<'a> {
    fn f32<const N: usize>(domain: AttributeDomain, values: &'a [[f32; N]]) -> Self {
        Self {
            domain,
            lanes: N,
            values: Scalars::F32(values.as_flattened()),
        }
    }

    fn row(&self, source: VertexSource) -> Scalars<'a> {
        let first = source.at(self.domain) * self.lanes;
        self.values.slice(first..first + self.lanes)
    }
}

struct KeyLayout<'a> {
    columns: Vec<Column<'a>>,
    skin: Option<&'a InfluenceRows>,
    morphs: MorphRows<'a>,
}

impl<'a> KeyLayout<'a> {
    fn columns_for(primitive: &'a Primitive) -> Result<Vec<Column<'a>>, PostProcessError> {
        let vertex = AttributeDomain::Vertex;
        let mut columns = reserved(budget::column_count(primitive))?;
        columns.push(match &primitive.positions {
            Positions::F32(values) => Column::f32(vertex, values),
            Positions::F64(values) => Column {
                domain: vertex,
                lanes: 3,
                values: Scalars::F64(values.as_flattened()),
            },
            _ => return Err(PostProcessError::invalid("unsupported position encoding")),
        });
        for attribute in [&primitive.normals, &primitive.bitangents]
            .into_iter()
            .flatten()
        {
            columns.push(Column::f32(attribute.domain, &attribute.values));
        }
        if let Some(attribute) = &primitive.tangents {
            columns.push(Column::f32(attribute.domain, &attribute.values));
        }
        for attribute in &primitive.texcoords {
            columns.push(match &attribute.values {
                TexcoordValues::Vec2(values) => Column::f32(attribute.domain, values),
                TexcoordValues::Vec3(values) => Column::f32(attribute.domain, values),
                _ => return Err(PostProcessError::invalid("unsupported UV encoding")),
            });
        }
        for attribute in &primitive.colors {
            columns.push(Column::f32(attribute.domain, &attribute.values));
        }
        for attribute in &primitive.custom_attributes {
            let values = match &attribute.data {
                CustomAttributeData::F32(values) => Scalars::F32(values),
                CustomAttributeData::F64(values) => Scalars::F64(values),
                CustomAttributeData::I32(values) => Scalars::I32(values),
                CustomAttributeData::U32(values) => Scalars::U32(values),
                _ => {
                    return Err(PostProcessError::invalid(
                        "unsupported custom attribute encoding",
                    ));
                }
            };
            columns.push(Column {
                values,
                domain: attribute.domain,
                lanes: attribute.lanes,
            });
        }
        for column in &columns {
            let actual = match column.values {
                Scalars::F32(values) => values.len(),
                Scalars::F64(values) => values.len(),
                Scalars::I32(values) => values.len(),
                Scalars::U32(values) => values.len(),
            };
            if !matches!(
                column.domain,
                AttributeDomain::Vertex | AttributeDomain::Corner | AttributeDomain::Face
            ) || column.lanes == 0
                || primitive
                    .domain_len(column.domain)
                    .checked_mul(column.lanes)
                    != Some(actual)
            {
                return Err(invalid_layout());
            }
        }
        Ok(columns)
    }

    fn new(
        primitive: &'a Primitive,
        columns: Vec<Column<'a>>,
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
        let count = primitive.positions.len();
        let skin = primitive.influences.as_ref();
        if skin.is_some_and(|rows| {
            rows.offsets.len() != count.saturating_add(1)
                || rows.offsets.first() != Some(&0)
                || rows.offsets.last().copied().map(|end| end as usize) != Some(rows.joints.len())
                || rows.joints.len() != rows.weights.len()
                || rows.offsets.windows(2).any(|row| row[0] > row[1])
        }) {
            return Err(invalid_layout());
        }
        Ok(Self {
            columns,
            skin,
            morphs: MorphRows::new(primitive, context)?,
        })
    }
}

type MorphKeyRow = (usize, [u32; 3]);

struct MorphRows<'a> {
    dense: Vec<(usize, &'a [[f32; 3]])>,
    offsets: Vec<usize>,
    sparse: Vec<MorphKeyRow>,
}

impl<'a> MorphRows<'a> {
    fn new(primitive: &'a Primitive, context: &PassContext<'_>) -> Result<Self, PostProcessError> {
        let count = primitive.positions.len();
        let mut dense = Vec::new();
        let mut ends = Vec::new();
        let mut sparse_streams = Vec::new();
        let streams = primitive.morph_deltas.iter().flat_map(|target| {
            [
                target.positions.as_ref(),
                target.normals.as_ref(),
                target.tangents.as_ref(),
            ]
        });
        for (stream, delta) in streams.enumerate() {
            checkpoint(Some(context), stream)?;
            match delta {
                None => {}
                Some(MorphDelta::Dense(values)) if values.len() == count => {
                    dense.try_reserve(1)?;
                    dense.push((stream, values.as_slice()));
                }
                Some(MorphDelta::Sparse { indices, values }) if indices.len() == values.len() => {
                    if indices.is_empty() {
                        continue;
                    }
                    if ends.is_empty() {
                        ends = filled(count.checked_add(1).ok_or_else(invalid_layout)?, 0usize)?;
                    }
                    let mut previous = None;
                    for (row, &vertex) in indices.iter().enumerate() {
                        checkpoint(Some(context), row)?;
                        let vertex = vertex as usize;
                        if vertex >= count || previous.is_some_and(|last| last >= vertex) {
                            return Err(invalid_layout());
                        }
                        ends[vertex] += 1;
                        previous = Some(vertex);
                    }
                    sparse_streams.try_reserve(1)?;
                    sparse_streams.push((stream, indices, values));
                }
                _ => return Err(invalid_layout()),
            }
        }
        let mut total = 0usize;
        for (vertex, end) in ends.iter_mut().enumerate() {
            checkpoint(Some(context), vertex)?;
            total = total.checked_add(*end).ok_or_else(invalid_layout)?;
            *end = total;
        }
        let mut sparse = filled(total, (0, [0; 3]))?;
        for (stream, indices, values) in sparse_streams.into_iter().rev() {
            for (row, (&vertex, value)) in indices.iter().zip(values).enumerate() {
                checkpoint(Some(context), row)?;
                let end = &mut ends[vertex as usize];
                *end -= 1;
                sparse[*end] = (stream, value.map(key_f32));
            }
        }
        Ok(Self {
            dense,
            offsets: ends,
            sparse,
        })
    }

    fn at_vertex(&self, vertex: usize) -> impl Iterator<Item = MorphKeyRow> + '_ {
        let sparse = if self.offsets.is_empty() {
            &[]
        } else {
            &self.sparse[self.offsets[vertex]..self.offsets[vertex + 1]]
        };
        self.dense
            .iter()
            .map(move |&(stream, values)| (stream, values[vertex].map(key_f32)))
            .chain(sparse.iter().copied())
    }
}

struct VertexKey<'a> {
    layout: &'a KeyLayout<'a>,
    source: VertexSource,
}

impl<'a> VertexKey<'a> {
    fn skin_row(&self) -> Option<(&'a [u32], Scalars<'a>)> {
        self.layout
            .skin?
            .row(self.source.vertex)
            .map(|(joints, weights)| (joints, Scalars::F32(weights)))
    }

    fn morph_rows(&self) -> impl Iterator<Item = MorphKeyRow> + '_ {
        self.layout.morphs.at_vertex(self.source.vertex)
    }
}

impl PartialEq for VertexKey<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.layout, other.layout)
            && (self.source == other.source
                || (self
                    .layout
                    .columns
                    .iter()
                    .all(|column| column.row(self.source) == column.row(other.source))
                    && self.skin_row() == other.skin_row()
                    && self.morph_rows().eq(other.morph_rows())))
    }
}

impl Eq for VertexKey<'_> {}

impl Hash for VertexKey<'_> {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        for column in &self.layout.columns {
            column.row(self.source).hash(hasher);
        }
        self.skin_row().hash(hasher);
        for morph in self.morph_rows() {
            morph.hash(hasher);
        }
    }
}
