use std::{
    collections::{HashMap, hash_map::Entry},
    hash::{Hash, Hasher},
    ops::Range,
};

use baozi_core::{
    AttributeDomain, CustomAttributeData, InfluenceRows, MorphDelta, Positions, Primitive, Scene,
    TexcoordValues,
};

use super::{
    topology::{checked_vertex, checkpoint, lower_strips_with_context},
    vertex_map::{
        Rows, VertexMap, VertexSource, face_sizes, index32, is_strip, reserved, sparse_row,
    },
};
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Promotes corner and face channels to vertices and welds identical vertex tuples.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnifyAndJoinVertices;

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
        for primitive in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
            context.check_cancelled()?;
            join(primitive, context)?;
        }
        Ok(())
    }
}

fn join(primitive: &mut Primitive, context: &PassContext<'_>) -> Result<(), PostProcessError> {
    let layout = KeyLayout::new(primitive)?;
    if layout
        .columns
        .iter()
        .all(|column| column.domain == AttributeDomain::Vertex)
    {
        // An indexed vertex layout needs just one lookup per source vertex, including unused rows.
        let count = primitive.positions.len();
        let mut keys = HashMap::new();
        let mut vertices = Vec::new();
        let mut old_to_new = reserved(count)?;
        for vertex in 0..count {
            checkpoint(Some(context), vertex)?;
            let source = VertexSource {
                vertex,
                corner: 0,
                face: 0,
            };
            let index = intern(&mut keys, &layout, source)?;
            if index as usize == vertices.len() {
                vertices.try_reserve(1)?;
                vertices.push(vertex);
            }
            old_to_new.push(index);
        }
        drop(keys);
        if vertices.len() == count {
            if primitive.indices.is_none() {
                primitive.indices = Some(old_to_new);
            }
        } else {
            let indices = if let Some(indices) = &primitive.indices {
                let mut remapped = reserved(indices.len())?;
                for (corner, &index) in indices.iter().enumerate() {
                    checkpoint(Some(context), corner)?;
                    remapped.push(*old_to_new.get(index as usize).ok_or_else(invalid_layout)?);
                }
                remapped
            } else {
                old_to_new
            };
            *primitive = VertexMap::Separate {
                vertices: &vertices,
                corners: Rows::range(0..primitive.corner_count()),
            }
            .remap(
                primitive,
                Rows::range(0..primitive.face_count()),
                Some(indices),
            )?;
        }
        return Ok(());
    }
    let mut lowered;
    let (source, layout) = if is_strip(primitive.topology) {
        lowered = primitive.clone();
        lower_strips_with_context(&mut lowered, Some(context))?;
        let layout = KeyLayout::new(&lowered)?;
        (&lowered, layout)
    } else {
        (&*primitive, layout)
    };
    let mut keys = HashMap::new();
    let mut vertices = Vec::new();
    let mut indices = reserved(source.corner_count())?;
    let mut corner = 0usize;
    for (face, width) in face_sizes(source, context)?.enumerate() {
        for _ in 0..width {
            checkpoint(Some(context), corner)?;
            let vertex = checked_vertex(source, corner)?;
            let origin = VertexSource {
                vertex,
                corner,
                face,
            };
            let index = intern(&mut keys, &layout, origin)?;
            if index as usize == vertices.len() {
                vertices.try_reserve(1)?;
                vertices.push(origin);
            }
            indices.push(index);
            corner += 1;
        }
    }
    drop(keys);
    let mut result = VertexMap::Unified(&vertices).remap(
        source,
        Rows::range(0..source.face_count()),
        Some(indices),
    )?;
    result.bounds = None;
    *primitive = result;
    Ok(())
}

fn intern<'a>(
    keys: &mut HashMap<VertexKey<'a>, u32>,
    layout: &'a KeyLayout<'a>,
    source: VertexSource,
) -> Result<u32, PostProcessError> {
    let next = keys.len();
    if keys.capacity() == next {
        keys.try_reserve(1)?;
    }
    match keys.entry(VertexKey { layout, source }) {
        Entry::Occupied(entry) => Ok(*entry.get()),
        Entry::Vacant(entry) => Ok(*entry.insert(index32(next)?)),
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

fn key_f32(value: f32) -> u32 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

fn key_f64(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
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
    morphs: Vec<&'a MorphDelta>,
}

impl<'a> KeyLayout<'a> {
    fn new(primitive: &'a Primitive) -> Result<Self, PostProcessError> {
        let vertex = AttributeDomain::Vertex;
        let mut columns = vec![match &primitive.positions {
            Positions::F32(values) => Column::f32(vertex, values),
            Positions::F64(values) => Column {
                domain: vertex,
                lanes: 3,
                values: Scalars::F64(values.as_flattened()),
            },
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
            if column.lanes == 0
                || primitive
                    .domain_len(column.domain)
                    .checked_mul(column.lanes)
                    != Some(actual)
            {
                return Err(invalid_layout());
            }
        }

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
        let mut morphs = Vec::new();
        for target in &primitive.morph_deltas {
            for delta in [&target.positions, &target.normals, &target.tangents]
                .into_iter()
                .flatten()
            {
                let valid = match delta {
                    MorphDelta::Dense(values) => values.len() == count,
                    MorphDelta::Sparse { indices, values } => {
                        indices.len() == values.len()
                            && indices.windows(2).all(|pair| pair[0] < pair[1])
                            && indices.last().is_none_or(|&last| (last as usize) < count)
                    }
                };
                if !valid {
                    return Err(invalid_layout());
                }
                morphs.try_reserve(1)?;
                morphs.push(delta);
            }
        }
        Ok(Self {
            columns,
            skin,
            morphs,
        })
    }
}

/// The hash table borrows the primitive and stores only the representative's coordinates.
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

    fn morph_rows(&self) -> impl Iterator<Item = Option<[u32; 3]>> + '_ {
        self.layout.morphs.iter().map(|delta| {
            let value = match delta {
                MorphDelta::Dense(values) => Some(values[self.source.vertex]),
                MorphDelta::Sparse { indices, values } => {
                    sparse_row(indices, self.source.vertex).map(|row| values[row])
                }
            };
            value.map(|value| value.map(key_f32))
        })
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
