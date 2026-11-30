use std::{
    collections::{HashMap, hash_map::Entry},
    hash::{BuildHasher, Hash, Hasher},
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
use crate::{PassContext, PostProcessError, PostProcessPass};

const INITIAL_INDEXED_KEYS: usize = 4096;

/// Promotes corner and face channels to vertices and welds identical vertex tuples.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnifyAndJoinVertices;

impl UnifyAndJoinVertices {
    /// Returns one unified primitive without modifying the source.
    /// Checks the exact index count before expanding the topology and stops when adding a
    /// unique vertex would exceed `max_vertices`.
    pub fn unify_primitive(
        source: &Primitive,
        max_vertices: usize,
        max_indices: usize,
        context: &PassContext<'_>,
    ) -> Result<Primitive, PostProcessError> {
        context.check_cancelled()?;
        let mut edit = JoinEdit::default();
        join(source, max_vertices, max_indices, context, &mut edit)?;
        let mut output = edit.replacement.unwrap_or_else(|| source.clone());
        if let Some(indices) = edit.indices {
            output.indices = Some(indices);
        }
        Ok(output)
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
        context.check_cancelled()?;
        let workers = ordered::primitive_workers(context, &scene.meshes, ordered::rows);
        ordered::for_each(
            ordered::primitives(&mut scene.meshes),
            context,
            workers,
            |_, primitive, context, edit| {
                context.check_cancelled()?;
                join(primitive, usize::MAX, usize::MAX, context, edit)
            },
            |primitive, edit| {
                ordered::replace(primitive, edit.replacement);
                if let Some(indices) = edit.indices {
                    primitive.indices = Some(indices);
                }
            },
        )
    }
}

#[derive(Default)]
struct JoinEdit {
    replacement: Option<Primitive>,
    indices: Option<Vec<u32>>,
}

fn join(
    primitive: &Primitive,
    max_vertices: usize,
    max_indices: usize,
    context: &PassContext<'_>,
    edit: &mut JoinEdit,
) -> Result<(), PostProcessError> {
    if primitive
        .smoothing_groups
        .as_ref()
        .is_some_and(|groups| groups.len() != primitive.face_count())
    {
        return Err(PostProcessError::invalid(
            "smoothing group count does not match face count",
        ));
    }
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
    if index_count > max_indices {
        return Err(PostProcessError::invalid(format!(
            "output index limit exceeded ({index_count} needed, {max_indices} available)"
        )));
    }
    if vertex_only {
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
        let mut keys = IndexedKeys::new(primitive, max_vertices)?;
        let mut vertices = Vec::new();
        let mut old_to_new = filled(count, 0)?;
        let mut removed_unused = false;
        let vertex_source = |vertex| VertexSource {
            vertex,
            corner: 0,
            face: 0,
        };
        for (vertex, mapped) in old_to_new.iter_mut().enumerate() {
            checkpoint(Some(context), vertex)?;
            if referenced.as_ref().is_some_and(|used| !used[vertex]) {
                removed_unused = true;
                continue;
            }
            *mapped = keys.intern(&layout, vertex_source(vertex), &vertices, vertex_source)?;
            if *mapped as usize == vertices.len() {
                vertices.try_reserve(1)?;
                vertices.push(vertex);
            }
        }
        drop(keys);
        if vertices.len() == count {
            if primitive.indices.is_none() {
                edit.indices = Some(old_to_new);
            }
        } else {
            let indices = if let Some(indices) = &primitive.indices {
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
            if removed_unused {
                result.bounds = None;
            }
            edit.replacement = Some(result);
        }
        return Ok(());
    }
    let mut lowered;
    let (source, columns) = if lower_strips {
        lowered = primitive.clone();
        lower_strips_with_context(&mut lowered, Some(context))?;
        (&lowered, KeyLayout::columns_for(&lowered)?)
    } else {
        (primitive, columns)
    };
    let faces = face_sizes(source, context)?;
    let layout = KeyLayout::new(source, columns, context)?;
    let mut keys = IndexedKeys::new(source, max_vertices)?;
    let mut vertices = Vec::new();
    let mut indices = reserved(index_count)?;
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
            if index as usize == vertices.len() {
                vertices.try_reserve(1)?;
                vertices.push(origin);
            }
            indices.push(index);
            corner += 1;
        }
    }
    drop(keys);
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

struct IndexedKeys {
    first: HashMap<u64, u32>,
    collisions: HashMap<u64, Vec<u32>>,
    max_vertices: usize,
}

impl IndexedKeys {
    fn new(source: &Primitive, max_vertices: usize) -> Result<Self, PostProcessError> {
        let mut first = HashMap::new();
        if let Some(indices) = &source.indices {
            let seed = source
                .positions
                .len()
                .min(indices.len())
                .min(max_vertices)
                .min(INITIAL_INDEXED_KEYS);
            first.try_reserve(seed)?;
        }
        Ok(Self {
            first,
            collisions: HashMap::new(),
            max_vertices,
        })
    }

    fn intern<T: Copy>(
        &mut self,
        layout: &KeyLayout<'_>,
        source: VertexSource,
        vertices: &[T],
        representative: impl Fn(T) -> VertexSource,
    ) -> Result<u32, PostProcessError> {
        let key = VertexKey { layout, source };
        self.intern_fingerprint(
            self.first.hasher().hash_one(&key),
            vertices.len(),
            |index| {
                key == VertexKey {
                    layout,
                    source: representative(vertices[index as usize]),
                }
            },
        )
    }

    fn intern_fingerprint(
        &mut self,
        fingerprint: u64,
        next: usize,
        equal: impl Fn(u32) -> bool,
    ) -> Result<u32, PostProcessError> {
        let max_vertices = self.max_vertices;
        let full = || {
            PostProcessError::invalid(format!(
                "output vertex limit exceeded (more than {max_vertices} unique vertices)"
            ))
        };
        if next == max_vertices {
            return self
                .first
                .get(&fingerprint)
                .and_then(|&first| self.matching(fingerprint, first, equal))
                .ok_or_else(full);
        }
        if self.first.capacity() == self.first.len() && !self.first.contains_key(&fingerprint) {
            self.first.try_reserve(1)?;
        }
        let first = match self.first.entry(fingerprint) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => return Ok(*entry.insert(index32(next)?)),
        };
        if let Some(index) = self.matching(fingerprint, first, equal) {
            return Ok(index);
        }
        let index = index32(next)?;
        self.collisions.try_reserve(1)?;
        let others = self.collisions.entry(fingerprint).or_default();
        others.try_reserve(1)?;
        others.push(index);
        Ok(index)
    }

    fn matching(&self, fingerprint: u64, first: u32, equal: impl Fn(u32) -> bool) -> Option<u32> {
        if equal(first) {
            return Some(first);
        }
        self.collisions
            .get(&fingerprint)?
            .iter()
            .copied()
            .find(|&index| equal(index))
    }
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
        let mut columns = vec![match &primitive.positions {
            Positions::F32(values) => Column::f32(vertex, values),
            Positions::F64(values) => Column {
                domain: vertex,
                lanes: 3,
                values: Scalars::F64(values.as_flattened()),
            },
            _ => return Err(PostProcessError::invalid("unsupported position encoding")),
        }];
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

#[cfg(test)]
mod tests {
    use super::*;
    use baozi_core::TopologyKind;

    #[test]
    fn welding_distinguishes_colliding_fingerprints_at_the_output_limit() {
        let primitive = Primitive::new(TopologyKind::Points, Vec::<[f32; 3]>::new().into());
        let mut keys = IndexedKeys::new(&primitive, 2).unwrap();
        assert_eq!(keys.intern_fingerprint(42, 0, |_| false).unwrap(), 0);
        assert_eq!(keys.intern_fingerprint(42, 1, |_| false).unwrap(), 1);
        assert_eq!(
            keys.intern_fingerprint(42, 2, |index| index == 1).unwrap(),
            1
        );
        assert!(keys.intern_fingerprint(42, 2, |_| false).is_err());
    }
}
