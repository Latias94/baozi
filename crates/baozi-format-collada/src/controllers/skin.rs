use baozi_core::{InfluenceRows, Mat4};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::geometry::Geometry;
use crate::source::{self, Source};
use crate::xml::{Document, Element};
use crate::{fragment, invalid};

use super::{JointKind, SkinBinding, checkpoint, input, read_source, reference, scalar_lane};

pub(super) fn read<'a>(
    skin: Element<'a>,
    geometry: &Geometry<'a>,
    doc: &'a Document<'a>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(SkinBinding<'a>, Vec<InfluenceRows>), ImportError> {
    let weights = skin
        .child("vertex_weights")
        .ok_or_else(|| invalid("skin is missing vertex_weights"))?;
    let vertex_count = source::number(weights, "count", None)?;
    if vertex_count != geometry.control_point_count {
        return Err(invalid(
            "vertex_weights count does not match the base control point count",
        ));
    }
    let bind_shape = skin
        .child("bind_shape_matrix")
        .map(read_bind_shape)
        .transpose()?
        .unwrap_or(Mat4::IDENTITY);
    let joints = skin
        .child("joints")
        .ok_or_else(|| invalid("skin is missing joints"))?;
    let joint_input = input(joints, "JOINT")?;
    let (joint_source_id, joint_source) = reference(joint_input, doc)?;
    let joint_source = source::read_with(joint_source, budget, ctx, |id| doc.get(id))?;
    let joint_kind = if joint_source.is_idref() {
        JointKind::IdRef
    } else {
        JointKind::Sid
    };
    let count = joint_source.count();
    if count == 0 {
        return Err(invalid("skin palette has no joints"));
    }
    ImportLimits::check_count("COLLADA skin joints", count, ctx.limits().max_nodes)?;
    let bind_shape_index =
        u32::try_from(count).map_err(|_| invalid("skin joint count exceeds u32"))?;
    let joint_lane = scalar_lane(&joint_source, "JOINT")?;
    let mut joint_names = budget.array(count, "COLLADA skin joints")?;
    let mut sorted = budget.array(count, "COLLADA skin joint lookup")?;
    for index in 0..count {
        checkpoint(index, ctx)?;
        let name = joint_source.name_row(index)?[joint_lane];
        joint_names.push(name);
        sorted.push((name, index as u32));
    }
    sorted.sort_unstable_by_key(|&(name, _)| name);
    if sorted.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(invalid("skin palette contains a duplicate joint"));
    }

    let matrices = read_source(input(joints, "INV_BIND_MATRIX")?, doc, budget, ctx)?;
    let matrix_lane = matrices.lane("TRANSFORM")?.unwrap_or(0);
    let matrix_end = matrix_lane.saturating_add(16);
    if matrices.count() != count || matrices.width() < matrix_end {
        return Err(invalid(
            "skin must provide one inverse bind matrix per joint",
        ));
    }
    let mut inverse_bind_matrices = budget.array(count, "COLLADA skin matrices")?;
    for joint in 0..count {
        checkpoint(joint, ctx)?;
        let matrix = affine_matrix(&matrices.float_row(joint)?[matrix_lane..matrix_end])?;
        let combined = matrix * bind_shape;
        if !combined.is_finite() {
            return Err(invalid("combined inverse bind matrix is non-finite"));
        }
        inverse_bind_matrices.push(combined);
    }

    let weight_joint_input = input(weights, "JOINT")?;
    let weight_input = input(weights, "WEIGHT")?;
    let weight_joint_id = fragment(
        weight_joint_input
            .attr("source")
            .ok_or_else(|| invalid("vertex_weights JOINT input is missing source"))?,
    )?;
    let remap = if weight_joint_id == joint_source_id {
        None
    } else {
        let names = read_source(weight_joint_input, doc, budget, ctx)?;
        if names.is_idref() != joint_source.is_idref() {
            return Err(invalid("skin joint sources use different identifier kinds"));
        }
        let mut remap = budget.array(names.count(), "COLLADA skin joint remap")?;
        let lane = scalar_lane(&names, "JOINT")?;
        for index in 0..names.count() {
            checkpoint(index, ctx)?;
            let name = names.name_row(index)?[lane];
            let mapped = sorted
                .binary_search_by_key(&name, |&(name, _)| name)
                .map_err(|_| {
                    invalid(format_args!(
                        "vertex-weight joint {name} is absent from the palette"
                    ))
                })?;
            remap.push(sorted[mapped].1);
        }
        Some(remap)
    };
    let mut max_offset = 0usize;
    for (index, entry) in weights.children_named("input").enumerate() {
        checkpoint(index, ctx)?;
        max_offset = max_offset.max(source::number(entry, "offset", None)?);
    }
    let stride = max_offset
        .checked_add(1)
        .ok_or_else(|| invalid("vertex_weights stride overflow"))?;
    let values = read_source(weight_input, doc, budget, ctx)?;
    if !values.is_float() {
        return Err(invalid("vertex weights require a float_array source"));
    }
    let layout = WeightLayout {
        stride,
        joint_offset: source::number(weight_joint_input, "offset", None)?,
        weight_offset: source::number(weight_input, "offset", None)?,
        bind_shape_index,
        remap: remap.as_deref(),
        value_lane: scalar_lane(&values, "WEIGHT")?,
        values: &values,
    };
    let rows = ControlRows::read(weights, vertex_count, &layout, budget, ctx)?;
    let mut primitives = budget.array(geometry.parts.len(), "COLLADA skin primitive bindings")?;
    let mut uses_bind_shape = false;
    for part in &geometry.parts {
        ctx.check_cancelled()?;
        if part.control_points.len() != part.primitive.positions.len() {
            return Err(invalid("primitive has an invalid control point map"));
        }
        let (projected, uses_joint) =
            rows.project(&part.control_points, bind_shape_index, budget, ctx)?;
        uses_bind_shape |= uses_joint;
        primitives.push(projected);
    }
    Ok((
        SkinBinding {
            joints: joint_names,
            joint_kind,
            inverse_bind_matrices,
            bind_shape_joint: uses_bind_shape.then_some(bind_shape),
        },
        primitives,
    ))
}

fn read_bind_shape(element: Element<'_>) -> Result<Mat4, ImportError> {
    let mut values = [0.0; 16];
    let mut tokens = element.text().split_ascii_whitespace();
    for value in &mut values {
        *value = tokens
            .next()
            .and_then(|token| token.parse().ok())
            .ok_or_else(|| invalid("invalid COLLADA bind_shape_matrix"))?;
    }
    if tokens.next().is_some() {
        return Err(invalid("bind_shape_matrix must contain 16 numbers"));
    }
    affine_matrix(&values)
}

fn affine_matrix(values: &[f64]) -> Result<Mat4, ImportError> {
    // Transpose the authored row-major values into Baozi's column-major storage.
    let matrix = Mat4::from_cols_array_2d(std::array::from_fn(|column| {
        std::array::from_fn(|row| values[row * 4 + column] as f32)
    }));
    if !matrix.is_finite() || !matrix.is_affine() {
        return Err(invalid("skin matrix must be finite and affine"));
    }
    Ok(matrix)
}

struct WeightLayout<'a> {
    stride: usize,
    joint_offset: usize,
    weight_offset: usize,
    bind_shape_index: u32,
    remap: Option<&'a [u32]>,
    value_lane: usize,
    values: &'a Source<'a>,
}

impl WeightLayout<'_> {
    fn joint(&self, index: i32) -> Result<u32, ImportError> {
        if index == -1 {
            return Ok(self.bind_shape_index);
        }
        if let Ok(index) = u32::try_from(index) {
            if let Some(remap) = self.remap {
                if let Some(&mapped) = remap.get(index as usize) {
                    return Ok(mapped);
                }
            } else if index < self.bind_shape_index {
                return Ok(index);
            }
        }
        Err(invalid("vertex weight joint index is outside its accessor"))
    }
}

struct ControlRows {
    offsets: Vec<u32>,
    influences: Vec<(u32, f64)>,
}

impl ControlRows {
    fn read(
        element: Element<'_>,
        count: usize,
        layout: &WeightLayout<'_>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let counts = element.child("vcount").map_or("", Element::text);
        if count > counts.len() {
            return Err(invalid(
                "vcount has fewer rows than vertex_weights declares",
            ));
        }
        let mut offsets =
            budget.array(offset_count(count)?, "COLLADA control point weight offsets")?;
        offsets.push(0u32);
        let mut total = 0u32;
        let mut counts = counts.split_ascii_whitespace();
        for vertex in 0..count {
            checkpoint(vertex, ctx)?;
            let size: u32 = counts
                .next()
                .and_then(|count| count.parse().ok())
                .ok_or_else(|| invalid("invalid COLLADA vcount entry"))?;
            total = total
                .checked_add(size)
                .ok_or_else(|| invalid("vcount influence total exceeds u32"))?;
            offsets.push(total);
        }
        if counts.next().is_some() {
            return Err(invalid("vcount has more rows than vertex_weights declares"));
        }

        let values = element.child("v").map_or("", Element::text);
        let token_count = (total as usize)
            .checked_mul(layout.stride)
            .filter(|&count| count <= values.len())
            .ok_or_else(|| invalid("v is shorter than the vcount and input stride require"))?;
        let mut tokens = values.split_ascii_whitespace();
        let mut influences = budget.array(total as usize, "COLLADA control point weights")?;
        let mut influence = 0;
        let mut token_index = 0;
        for (vertex, end) in offsets[1..].iter_mut().enumerate() {
            checkpoint(vertex, ctx)?;
            let first = influences.len();
            let mut max = 0.0_f64;
            while influence < *end {
                let (mut joint, mut weight) = (0, 0);
                for offset in 0..layout.stride {
                    checkpoint(token_index, ctx)?;
                    let index: i32 = tokens
                        .next()
                        .and_then(|token| token.parse().ok())
                        .ok_or_else(|| invalid("invalid or missing index in COLLADA v"))?;
                    if offset == layout.joint_offset {
                        joint = index;
                    }
                    if offset == layout.weight_offset {
                        weight = index;
                    }
                    token_index += 1;
                }
                let joint = layout.joint(joint)?;
                let weight_index = usize::try_from(weight)
                    .map_err(|_| invalid("negative COLLADA vertex weight index"))?;
                let weight = layout.values.float_row(weight_index)?[layout.value_lane];
                if weight < 0.0 {
                    return Err(invalid("negative COLLADA vertex weight"));
                }
                if weight > 0.0 {
                    max = max.max(weight);
                    influences.push((joint, weight));
                }
                influence += 1;
            }
            if max > 0.0 {
                normalize(&mut influences[first..], max, ctx)?;
            }
            *end = influences.len() as u32;
        }
        debug_assert_eq!(token_index, token_count);
        if tokens.next().is_some() {
            return Err(invalid(
                "v has extra indices after its vertex weight tuples",
            ));
        }
        Ok(Self {
            offsets,
            influences,
        })
    }

    fn row(&self, point: u32) -> Result<&[(u32, f64)], ImportError> {
        let &[first, end] = self
            .offsets
            .get(point as usize..)
            .and_then(<[_]>::first_chunk::<2>)
            .ok_or_else(|| invalid("control point is outside the skin weight rows"))?;
        Ok(&self.influences[first as usize..end as usize])
    }

    fn project(
        &self,
        control_points: &[u32],
        bind_shape_index: u32,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(InfluenceRows, bool), ImportError> {
        let mut total = 0u32;
        for (vertex, &point) in control_points.iter().enumerate() {
            checkpoint(vertex, ctx)?;
            total = total
                .checked_add(self.row(point)?.len() as u32)
                .ok_or_else(|| invalid("primitive influence total exceeds u32"))?;
        }
        let mut offsets = budget.array(
            offset_count(control_points.len())?,
            "COLLADA influence offsets",
        )?;
        let mut joints = budget.array(total as usize, "COLLADA influence joints")?;
        let mut weights = budget.array(total as usize, "COLLADA influence weights")?;
        let mut uses_bind_shape = false;
        offsets.push(0);
        for (vertex, &point) in control_points.iter().enumerate() {
            checkpoint(vertex, ctx)?;
            for &(joint, weight) in self.row(point)? {
                checkpoint(joints.len(), ctx)?;
                uses_bind_shape |= joint == bind_shape_index;
                joints.push(joint);
                weights.push(weight as f32);
            }
            offsets.push(joints.len() as u32);
        }
        Ok((
            InfluenceRows::new(offsets, joints, weights),
            uses_bind_shape,
        ))
    }
}

fn offset_count(vertices: usize) -> Result<usize, ImportError> {
    vertices
        .checked_add(1)
        .ok_or_else(|| invalid("weight offset count overflow"))
}

fn normalize(row: &mut [(u32, f64)], max: f64, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    // Scale before summing so large finite input weights cannot overflow the row sum.
    let mut sum = 0.0;
    for (index, (_, weight)) in row.iter_mut().enumerate() {
        checkpoint(index, ctx)?;
        *weight /= max;
        sum += *weight;
    }
    for (index, (_, weight)) in row.iter_mut().enumerate() {
        checkpoint(index, ctx)?;
        *weight /= sum;
    }
    Ok(())
}
