use std::collections::{HashMap, HashSet};

use baozi_core::{AttributeDomain, InfluenceRows, Primitive, TexcoordValues};

use super::super::float_scale::canonical_f64_bits;
use crate::util::topology::checkpoint;
use crate::{PassContext, PostProcessError};

pub(in crate::passes) struct CoincidentPositions(HashMap<[u64; 3], bool>);

impl CoincidentPositions {
    pub(super) fn collect(
        primitives: &[Primitive],
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
        let mut positions = HashMap::new();
        // Each draw contributes its referenced vertices once, even when draws share a table.
        for (index, primitive) in primitives.iter().enumerate() {
            checkpoint(Some(context), index)?;
            let corners = primitive.corner_count();
            let max_referenced = corners.min(primitive.positions.len());
            positions.try_reserve(max_referenced)?;
            let indexed = primitive.indices.is_some();
            let mut referenced = HashSet::new();
            if indexed {
                referenced.try_reserve(max_referenced)?;
            }
            for corner in 0..corners {
                checkpoint(Some(context), corner)?;
                let Some(vertex) = primitive.try_vertex_index(corner) else {
                    continue;
                };
                if indexed && !referenced.insert(vertex) {
                    continue;
                }
                let position = primitive.positions.get_f64(vertex);
                if position.into_iter().all(f64::is_finite) {
                    positions
                        .entry(position.map(canonical_f64_bits))
                        .and_modify(|shared| *shared = true)
                        .or_insert(false);
                }
            }
        }
        Ok(Self(positions))
    }

    pub(super) fn contains(&self, point: [f64; 3]) -> bool {
        self.0.get(&point.map(canonical_f64_bits)) == Some(&true)
    }
}

/// The corners of both endpoints of an edge, in matching vertex order on the two faces.
pub(super) struct EdgeRows {
    pub(super) faces: [usize; 2],
    pub(super) corners: [[usize; 2]; 2],
}

pub(super) struct Features<'a> {
    streams: Vec<Stream<'a>>,
    groups: Option<&'a [u32]>,
    skin: Option<&'a InfluenceRows>,
}

impl<'a> Features<'a> {
    pub(super) fn new(
        source: &'a Primitive,
        preserve_seams: bool,
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
        let mut features = Self {
            streams: Vec::new(),
            groups: None,
            skin: source.influences.as_ref(),
        };
        if let Some(skin) = features.skin {
            validate_influences(skin, source.positions.len(), context)?;
        }
        if !preserve_seams {
            return Ok(features);
        }
        features.groups = source.smoothing_groups.as_deref();
        if features
            .groups
            .is_some_and(|groups| groups.len() != source.face_count())
        {
            return Err(PostProcessError::invalid(
                "invalid simplify smoothing group count",
            ));
        }
        let mut add = |domain, values| {
            let stream = Stream { domain, values };
            if stream.len() != source.domain_len(domain) {
                return Err(PostProcessError::invalid(
                    "simplify feature attribute length does not match its domain",
                ));
            }
            if domain != AttributeDomain::Vertex {
                features.streams.try_reserve(1)?;
                features.streams.push(stream);
            }
            Ok(())
        };
        for attribute in [&source.normals, &source.bitangents].into_iter().flatten() {
            add(attribute.domain, Values::Vec3(&attribute.values))?;
        }
        if let Some(tangents) = &source.tangents {
            add(tangents.domain, Values::Vec4(&tangents.values))?;
        }
        for (index, channel) in source.texcoords.iter().enumerate() {
            checkpoint(Some(context), index)?;
            let values = match &channel.values {
                TexcoordValues::Vec2(values) => Values::Vec2(values),
                TexcoordValues::Vec3(values) => Values::Vec3(values),
                _ => {
                    return Err(PostProcessError::invalid(
                        "unsupported simplify UV encoding",
                    ));
                }
            };
            add(channel.domain, values)?;
        }
        for (index, channel) in source.colors.iter().enumerate() {
            checkpoint(Some(context), index)?;
            add(channel.domain, Values::Vec4(&channel.values))?;
        }
        Ok(features)
    }

    pub(super) fn has_corner_streams(&self) -> bool {
        self.streams
            .iter()
            .any(|stream| stream.domain == AttributeDomain::Corner)
    }

    pub(super) fn has_face_features(&self) -> bool {
        self.groups.is_some() || !self.streams.is_empty()
    }

    pub(super) fn separates_faces(
        &self,
        rows: &EdgeRows,
        context: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let [left, right] = rows.faces;
        if self
            .groups
            .is_some_and(|groups| groups[left] == 0 || groups[left] != groups[right])
        {
            return Ok(true);
        }
        for (index, stream) in self.streams.iter().enumerate() {
            checkpoint(Some(context), index)?;
            if stream.differs(rows) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn separates_joints(
        &self,
        [left, right]: [usize; 2],
        context: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let Some(skin) = self.skin else {
            return Ok(false);
        };
        let (left_joints, left_weights) = skin.row(left).ok_or_else(invalid_influences)?;
        let (right_joints, right_weights) = skin.row(right).ok_or_else(invalid_influences)?;
        if left_joints.len() != right_joints.len() {
            return Ok(true);
        }
        for (index, ((lj, lw), (rj, rw))) in left_joints
            .iter()
            .zip(left_weights)
            .zip(right_joints.iter().zip(right_weights))
            .enumerate()
        {
            checkpoint(Some(context), index)?;
            if lj != rj || lw != rw {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn validate_influences(
    skin: &InfluenceRows,
    vertices: usize,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if skin.offsets.len().checked_sub(1) != Some(vertices)
        || skin.offsets.first() != Some(&0)
        || skin.offsets.last().map(|&offset| offset as usize) != Some(skin.joints.len())
        || skin.joints.len() != skin.weights.len()
    {
        return Err(invalid_influences());
    }
    for (index, pair) in skin.offsets.windows(2).enumerate() {
        checkpoint(Some(context), index)?;
        if pair[0] > pair[1] {
            return Err(invalid_influences());
        }
    }
    for (index, &weight) in skin.weights.iter().enumerate() {
        checkpoint(Some(context), index)?;
        if !weight.is_finite() || weight < 0.0 {
            return Err(invalid_influences());
        }
    }
    Ok(())
}

fn invalid_influences() -> PostProcessError {
    PostProcessError::invalid("invalid simplify skin influence rows")
}

struct Stream<'a> {
    domain: AttributeDomain,
    values: Values<'a>,
}

enum Values<'a> {
    Vec2(&'a [[f32; 2]]),
    Vec3(&'a [[f32; 3]]),
    Vec4(&'a [[f32; 4]]),
}

impl Stream<'_> {
    fn len(&self) -> usize {
        match self.values {
            Values::Vec2(values) => values.len(),
            Values::Vec3(values) => values.len(),
            Values::Vec4(values) => values.len(),
        }
    }

    fn differs(&self, rows: &EdgeRows) -> bool {
        let equal = |left, right| match self.values {
            Values::Vec2(values) => values[left] == values[right],
            Values::Vec3(values) => values[left] == values[right],
            Values::Vec4(values) => values[left] == values[right],
        };
        match self.domain {
            AttributeDomain::Face => !equal(rows.faces[0], rows.faces[1]),
            AttributeDomain::Corner => rows
                .corners
                .iter()
                .any(|&[left, right]| !equal(left, right)),
            _ => false,
        }
    }
}

/// For a corner that moved to another endpoint, copy its built-in attributes from the
/// receiving chart. Custom corner rows still belong to the surviving face's original corners.
pub(super) fn remap_corner_features(
    source: &Primitive,
    output: &mut Primitive,
    faces: &[usize],
    corner_sources: &[[usize; 3]],
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let mut changed = Vec::new();
    for (index, &face) in faces.iter().enumerate() {
        checkpoint(Some(context), index)?;
        for (slot, original) in corner_sources[face].into_iter().enumerate() {
            if original != 3 * face + slot {
                changed.try_reserve(1)?;
                changed.push((3 * index + slot, original));
            }
        }
    }
    for (source, output) in [
        (&source.normals, &mut output.normals),
        (&source.bitangents, &mut output.bitangents),
    ] {
        if let Some((source, output)) = source.as_ref().zip(output.as_mut()) {
            copy_corners(
                source.domain,
                &source.values,
                &mut output.values,
                &changed,
                context,
            )?;
        }
    }
    if let Some((source, output)) = source.tangents.as_ref().zip(output.tangents.as_mut()) {
        copy_corners(
            source.domain,
            &source.values,
            &mut output.values,
            &changed,
            context,
        )?;
    }
    for (index, (source, output)) in source
        .texcoords
        .iter()
        .zip(&mut output.texcoords)
        .enumerate()
    {
        checkpoint(Some(context), index)?;
        match (&source.values, &mut output.values) {
            (TexcoordValues::Vec2(source_values), TexcoordValues::Vec2(output_values)) => {
                copy_corners(
                    source.domain,
                    source_values,
                    output_values,
                    &changed,
                    context,
                )?;
            }
            (TexcoordValues::Vec3(source_values), TexcoordValues::Vec3(output_values)) => {
                copy_corners(
                    source.domain,
                    source_values,
                    output_values,
                    &changed,
                    context,
                )?;
            }
            _ => {
                return Err(PostProcessError::invalid(
                    "unsupported simplify UV encoding",
                ));
            }
        }
    }
    for (index, (source, output)) in source.colors.iter().zip(&mut output.colors).enumerate() {
        checkpoint(Some(context), index)?;
        copy_corners(
            source.domain,
            &source.values,
            &mut output.values,
            &changed,
            context,
        )?;
    }
    Ok(())
}

fn copy_corners<T: Copy>(
    domain: AttributeDomain,
    source: &[T],
    output: &mut [T],
    changed: &[(usize, usize)],
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if domain == AttributeDomain::Corner {
        for (index, &(to, from)) in changed.iter().enumerate() {
            checkpoint(Some(context), index)?;
            output[to] = source[from];
        }
    }
    Ok(())
}
