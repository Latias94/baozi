use std::ops::Range;

use baozi_core::{
    AttributeDomain, CustomAttributeData, InfluenceRows, MorphDelta, MorphTargetDeltas, Positions,
    Primitive, TexcoordValues, TopologyKind,
};

use super::topology::{face_width, list_topology, validate_topology};
use crate::{PassContext, PostProcessError};

pub(super) fn reserved<T>(count: usize) -> Result<Vec<T>, PostProcessError> {
    let mut values = Vec::new();
    values.try_reserve_exact(count)?;
    Ok(values)
}

pub(super) fn filled<T: Copy>(count: usize, value: T) -> Result<Vec<T>, PostProcessError> {
    let mut values = reserved(count)?;
    values.resize(count, value);
    Ok(values)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct VertexSource {
    pub vertex: usize,
    pub corner: usize,
    pub face: usize,
}

impl VertexSource {
    pub fn at(self, domain: AttributeDomain) -> usize {
        match domain {
            AttributeDomain::Vertex => self.vertex,
            AttributeDomain::Corner => self.corner,
            AttributeDomain::Face => self.face,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Rows<'a> {
    Contiguous(usize, usize),
    Mapped(&'a [usize]),
    TriangleCorners(&'a [usize]),
    Unified(&'a [VertexSource], AttributeDomain),
}

impl<'a> Rows<'a> {
    pub fn range(range: Range<usize>) -> Self {
        Self::Contiguous(range.start, range.end)
    }

    fn len(self) -> usize {
        match self {
            Self::Contiguous(start, end) => end - start,
            Self::Mapped(rows) => rows.len(),
            Self::TriangleCorners(faces) => faces.len() * 3,
            Self::Unified(sources, _) => sources.len(),
        }
    }

    pub fn iter(self) -> impl ExactSizeIterator<Item = usize> + 'a {
        (0..self.len()).map(move |row| match self {
            Self::Contiguous(start, _) => start + row,
            Self::Mapped(rows) => rows[row],
            Self::TriangleCorners(faces) => faces[row / 3] * 3 + row % 3,
            Self::Unified(sources, domain) => sources[row].at(domain),
        })
    }
}

pub(super) enum VertexMap<'a> {
    Separate {
        vertices: &'a [usize],
        corners: Rows<'a>,
    },
    Unified(&'a [VertexSource]),
}

impl<'a> VertexMap<'a> {
    /// Builds directly from source rows, including when a source vertex has several images.
    pub fn remap(
        &self,
        source: &Primitive,
        faces: Rows<'a>,
        indices: Option<Vec<u32>>,
    ) -> Result<Primitive, PostProcessError> {
        let rows = |domain| match (self, domain) {
            (Self::Unified(sources), _) => Rows::Unified(sources, domain),
            (Self::Separate { vertices, .. }, AttributeDomain::Vertex) => Rows::Mapped(vertices),
            (Self::Separate { corners, .. }, AttributeDomain::Corner) => *corners,
            (Self::Separate { .. }, AttributeDomain::Face) => faces,
        };
        let map_channel = |domain| match self {
            Self::Unified(_) => AttributeDomain::Vertex,
            Self::Separate { .. } => domain,
        };
        let vertices = rows(AttributeDomain::Vertex);
        let mut result = Primitive {
            topology: source.topology,
            material: source.material,
            indices,
            polygon_face_sizes: gather_optional(&source.polygon_face_sizes, faces)?,
            positions: match &source.positions {
                Positions::F32(values) => Positions::F32(gather(values, vertices)?),
                Positions::F64(values) => Positions::F64(gather(values, vertices)?),
            },
            smoothing_groups: gather_optional(&source.smoothing_groups, faces)?,
            influences: source
                .influences
                .as_ref()
                .map(|skin| remap_influences(skin, vertices))
                .transpose()?,
            bounds: source.bounds,
            metadata: source.metadata.clone(),
            ..Primitive::default()
        };
        for (input, output) in [
            (&source.normals, &mut result.normals),
            (&source.bitangents, &mut result.bitangents),
        ] {
            if let Some(input) = input {
                *output = Some(baozi_core::TypedAttribute {
                    domain: map_channel(input.domain),
                    values: gather(&input.values, rows(input.domain))?,
                });
            }
        }
        if let Some(input) = &source.tangents {
            result.tangents = Some(baozi_core::TangentAttribute {
                domain: map_channel(input.domain),
                basis: input.basis,
                values: gather(&input.values, rows(input.domain))?,
            });
        }
        result.texcoords.try_reserve_exact(source.texcoords.len())?;
        for input in &source.texcoords {
            result.texcoords.push(baozi_core::TexcoordChannel {
                name: input.name.clone(),
                domain: map_channel(input.domain),
                values: match &input.values {
                    TexcoordValues::Vec2(values) => {
                        TexcoordValues::Vec2(gather(values, rows(input.domain))?)
                    }
                    TexcoordValues::Vec3(values) => {
                        TexcoordValues::Vec3(gather(values, rows(input.domain))?)
                    }
                },
            });
        }
        result.colors.try_reserve_exact(source.colors.len())?;
        for input in &source.colors {
            result.colors.push(baozi_core::ColorChannel {
                name: input.name.clone(),
                domain: map_channel(input.domain),
                color_space: input.color_space,
                values: gather(&input.values, rows(input.domain))?,
            });
        }
        result
            .custom_attributes
            .try_reserve_exact(source.custom_attributes.len())?;
        for input in &source.custom_attributes {
            let source_rows = rows(input.domain);
            let lanes = input.lanes;
            let data = match &input.data {
                CustomAttributeData::F32(values) => {
                    CustomAttributeData::F32(gather_lanes(values, source_rows, lanes)?)
                }
                CustomAttributeData::F64(values) => {
                    CustomAttributeData::F64(gather_lanes(values, source_rows, lanes)?)
                }
                CustomAttributeData::I32(values) => {
                    CustomAttributeData::I32(gather_lanes(values, source_rows, lanes)?)
                }
                CustomAttributeData::U32(values) => {
                    CustomAttributeData::U32(gather_lanes(values, source_rows, lanes)?)
                }
            };
            result.custom_attributes.push(baozi_core::CustomAttribute {
                name: input.name.clone(),
                domain: map_channel(input.domain),
                data,
                lanes,
            });
        }
        result
            .morph_deltas
            .try_reserve_exact(source.morph_deltas.len())?;
        let morph = |delta: &Option<MorphDelta>| {
            delta
                .as_ref()
                .map(|delta| remap_morph(delta, vertices))
                .transpose()
        };
        for input in &source.morph_deltas {
            result.morph_deltas.push(MorphTargetDeltas {
                positions: morph(&input.positions)?,
                normals: morph(&input.normals)?,
                tangents: morph(&input.tangents)?,
            });
        }
        Ok(result)
    }
}

fn gather<T: Copy>(values: &[T], rows: Rows<'_>) -> Result<Vec<T>, PostProcessError> {
    let mut output = reserved(rows.len())?;
    for row in rows.iter() {
        output.push(*values.get(row).ok_or_else(invalid_row)?);
    }
    Ok(output)
}

fn gather_optional<T: Copy>(
    values: &Option<Vec<T>>,
    rows: Rows<'_>,
) -> Result<Option<Vec<T>>, PostProcessError> {
    values
        .as_ref()
        .map(|values| gather(values, rows))
        .transpose()
}

fn gather_lanes<T: Copy>(
    values: &[T],
    rows: Rows<'_>,
    lanes: usize,
) -> Result<Vec<T>, PostProcessError> {
    let count = rows.len().checked_mul(lanes).ok_or_else(invalid_row)?;
    let mut output = reserved(count)?;
    for row in rows.iter() {
        let start = row.checked_mul(lanes).ok_or_else(invalid_row)?;
        let values = values
            .get(start..)
            .and_then(|tail| tail.get(..lanes))
            .ok_or_else(invalid_row)?;
        output.extend_from_slice(values);
    }
    Ok(output)
}

fn remap_influences(
    skin: &InfluenceRows,
    vertices: Rows<'_>,
) -> Result<InfluenceRows, PostProcessError> {
    let mut output = InfluenceRows {
        offsets: reserved(vertices.len().checked_add(1).ok_or_else(invalid_row)?)?,
        joints: Vec::new(),
        weights: Vec::new(),
    };
    output.offsets.push(0);
    for vertex in vertices.iter() {
        let (joints, weights) = skin.row(vertex).ok_or_else(invalid_row)?;
        let total = output
            .joints
            .len()
            .checked_add(joints.len())
            .ok_or_else(invalid_row)?;
        let offset = u32::try_from(total)
            .map_err(|_| PostProcessError::invalid("remapped skin influence count exceeds u32"))?;
        output.joints.try_reserve(joints.len())?;
        output.weights.try_reserve(weights.len())?;
        output.joints.extend_from_slice(joints);
        output.weights.extend_from_slice(weights);
        output.offsets.push(offset);
    }
    Ok(output)
}

pub(super) fn sparse_row(indices: &[u32], vertex: usize) -> Option<usize> {
    indices.binary_search(&u32::try_from(vertex).ok()?).ok()
}

fn remap_morph(delta: &MorphDelta, vertices: Rows<'_>) -> Result<MorphDelta, PostProcessError> {
    match delta {
        MorphDelta::Dense(values) => Ok(MorphDelta::Dense(gather(values, vertices)?)),
        MorphDelta::Sparse { indices, values } => {
            let mut new_indices = Vec::new();
            let mut new_values = Vec::new();
            if !indices.is_empty() {
                // Walking the images keeps sparse indices sorted even for seams and permutations.
                for (new_index, source) in vertices.iter().enumerate() {
                    if let Some(row) = sparse_row(indices, source) {
                        new_indices.try_reserve(1)?;
                        new_values.try_reserve(1)?;
                        new_indices.push(index32(new_index)?);
                        new_values.push(*values.get(row).ok_or_else(invalid_row)?);
                    }
                }
            }
            Ok(MorphDelta::Sparse {
                indices: new_indices,
                values: new_values,
            })
        }
    }
}

pub(super) fn index32(index: usize) -> Result<u32, PostProcessError> {
    u32::try_from(index).map_err(|_| PostProcessError::invalid("remapped vertex index exceeds u32"))
}

fn invalid_row() -> PostProcessError {
    PostProcessError::invalid("attribute remap references an invalid source row")
}

/// Reusable old-to-new vertex lookup. Truncating releases only slots touched by this chunk.
pub(super) struct VertexOrder {
    slots: Vec<usize>,
    vertices: Vec<usize>,
}

impl VertexOrder {
    pub fn new(vertices: usize) -> Result<Self, PostProcessError> {
        Ok(Self {
            slots: filled(vertices, usize::MAX)?,
            vertices: Vec::new(),
        })
    }

    pub fn vertices(&self) -> &[usize] {
        &self.vertices
    }

    pub fn index(&mut self, source: usize) -> Result<u32, PostProcessError> {
        let slot = self.slots.get_mut(source).ok_or_else(invalid_row)?;
        if *slot == usize::MAX {
            let index = index32(self.vertices.len())?;
            self.vertices.try_reserve(1)?;
            *slot = self.vertices.len();
            self.vertices.push(source);
            return Ok(index);
        }
        index32(*slot)
    }

    pub fn truncate(&mut self, count: usize) {
        for source in self.vertices.drain(count..) {
            self.slots[source] = usize::MAX;
        }
    }
}

pub(super) fn is_strip(topology: TopologyKind) -> bool {
    list_topology(topology) != topology
}

pub(super) fn face_sizes<'a>(
    primitive: &'a Primitive,
    context: &PassContext<'_>,
) -> Result<impl ExactSizeIterator<Item = usize> + 'a, PostProcessError> {
    let invalid =
        || PostProcessError::invalid("inconsistent face sizes or unsupported list topology");
    let polygons = primitive.polygon_face_sizes.as_deref();
    let width = match (primitive.topology, polygons) {
        (TopologyKind::Polygons, _) => {
            validate_topology(primitive, Some(context))?;
            0
        }
        (topology, None) if !is_strip(topology) => face_width(topology),
        _ => return Err(invalid()),
    };
    if width != 0 && !primitive.corner_count().is_multiple_of(width) {
        return Err(invalid());
    }
    Ok((0..primitive.face_count())
        .map(move |face| polygons.map_or(width, |sizes| sizes[face] as usize)))
}
