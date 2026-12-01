use std::collections::HashMap;

use baozi_core::{
    AttributeDomain, LogicalMesh, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Scene,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use super::{MeshSource, MorphBinding, checkpoint, control_point, is_deformer};
use crate::document::Object;
use crate::properties::PropertySet;
use crate::scene::reserve_map;
use crate::{
    copy_string, invalid,
    tree::{Array, ArrayEncoding, FbxNode, FbxProperty, numeric_tokens, push},
};

#[derive(Clone, Copy)]
pub(crate) struct MorphInbetween {
    pub(crate) authored_percent: f64,
    pub(crate) previous: f64,
    pub(crate) full: f64,
    pub(crate) next: Option<f64>,
    pub(crate) extrapolate_rise: bool,
    extrapolate_fall: bool,
}

impl MorphInbetween {
    fn new(authored_percent: f64, index: usize, full_weights: &[f64]) -> Self {
        Self {
            authored_percent,
            previous: index.checked_sub(1).map_or(0.0, |i| full_weights[i]),
            full: full_weights[index],
            next: full_weights.get(index + 1).copied(),
            // Maya/ufbx linearly extrapolate the first interval below 0% and the last past 100%.
            extrapolate_rise: index == 0,
            extrapolate_fall: index == full_weights.len() - 2,
        }
    }

    /// Returns the zero of the active ramp and its signed width in FBX percent units.
    pub(crate) fn ramp(self, reaches: impl Fn(f64) -> bool) -> Option<(f64, f64)> {
        if !self.extrapolate_rise && !reaches(self.previous) {
            None
        } else if let Some(next) = self.next
            && reaches(self.full)
        {
            (!reaches(next) || self.extrapolate_fall).then_some((next, self.full - next))
        } else {
            Some((self.previous, self.full - self.previous))
        }
    }

    pub(crate) fn weight(self, percent: f64) -> f64 {
        self.ramp(|level| percent >= level)
            .map_or(0.0, |(zero, width)| (percent - zero) / width)
    }
}

struct Offset {
    point: u32,
    position: [f32; 3],
    normal: [f32; 3],
}

#[derive(Default)]
struct SparseDelta {
    indices: Vec<u32>,
    values: Vec<[f32; 3]>,
}

impl SparseDelta {
    fn append(
        &mut self,
        vertex: usize,
        value: [f32; 3],
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if value != [0.0; 3] {
            let vertex =
                u32::try_from(vertex).map_err(|_| invalid("shape vertex index exceeds u32"))?;
            push(&mut self.indices, vertex, context)?;
            push(&mut self.values, value, context)?;
        }
        Ok(())
    }

    fn finish(self) -> Option<MorphDelta> {
        (!self.indices.is_empty()).then_some(MorphDelta::Sparse {
            indices: self.indices,
            values: self.values,
        })
    }
}

pub(super) fn read(
    mesh: &MeshSource<'_, '_, '_>,
    object: Object<'_, '_>,
    blender_weights: bool,
    scene: &mut Scene,
    seen: &mut HashMap<i64, ()>,
    bindings: &mut Vec<MorphBinding>,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let mesh_id = mesh.projection.mesh;
    for link in mesh.doc.incoming(object.id) {
        context.check_cancelled()?;
        let Some(channel) = mesh
            .doc
            .object(link.source)
            .filter(|&object| link.property.is_none() && is_deformer(object, "BlendShapeChannel"))
        else {
            continue;
        };
        if seen.contains_key(&channel.id) {
            continue;
        }
        reserve_map(seen, mesh.budget, "FBX blend channel lookup")?;
        seen.insert(channel.id, ());

        let shapes = shapes(mesh, channel, context)?;
        if shapes.is_empty() {
            continue;
        }
        let full_weights = channel
            .element
            .child("FullWeights")
            .map(|node| {
                if shapes.len() == 1 {
                    node.floats(mesh.budget, context)
                } else {
                    thresholds(node, mesh.budget, context)
                }
            })
            .transpose()?
            .unwrap_or_default();
        let (shapes, full_weights, blender_weights) = if shapes.len() == 1
            || monotonic_weights(&full_weights, shapes.len(), context)?
        {
            (shapes.as_slice(), full_weights.as_slice(), blender_weights)
        } else {
            context.recover(
                "fbx.blend_inbetween",
                format!("FBX blend shape channel {} needs one positive, increasing FullWeights threshold per in-between target; retained the primary shape", channel.id),
                None,
            )?;
            let mut primary = shapes.len() - 1;
            let mut largest = f64::NEG_INFINITY;
            for (index, &full) in full_weights.iter().take(shapes.len()).enumerate() {
                checkpoint(index, context)?;
                if full.is_finite() && full >= largest {
                    primary = index;
                    largest = full;
                }
            }
            let full = full_weights
                .get(primary)
                .filter(|&&full| full.is_finite() && full > 0.0);
            (
                &shapes[primary..=primary],
                full.map(std::slice::from_ref).unwrap_or_default(),
                false,
            )
        };

        let template = mesh.doc.template("Deformer", Some("FbxBlendShapeChannel"));
        let properties = PropertySet::new(channel.element, template);
        let weights = if shapes.len() == 1 { full_weights } else { &[] };
        for (index, &shape) in shapes.iter().enumerate() {
            context.check_cancelled()?;
            let Some(offsets) =
                read_offsets(mesh, channel, shape, weights, blender_weights, context)?
            else {
                continue;
            };
            let percent = properties.number("DeformPercent")?.unwrap_or(0.0);
            let target_index = u32::try_from(scene[mesh_id].morph_targets.len())
                .map_err(|_| invalid("morph target index exceeds u32"))?;
            let binding = MorphBinding {
                source: channel.id,
                mesh: mesh_id,
                target_index,
                inbetween: (shapes.len() > 1)
                    .then(|| MorphInbetween::new(percent, index, full_weights)),
            };
            let weight = binding.inbetween.map_or_else(
                || percent / 100.0,
                |basis| basis.weight(basis.authored_percent),
            ) as f32;
            if !weight.is_finite() {
                return Err(invalid("DeformPercent exceeds the finite f32 range"));
            }
            let name = shape.name().or_else(|| {
                channel
                    .name()
                    .map(|name| name.strip_prefix("SubDeformer::").unwrap_or(name))
                    .filter(|name| !name.is_empty())
            });
            project(mesh, &mut scene[mesh_id], channel.id, &offsets, context)?;
            let target = MorphTargetInfo::default()
                .with_name(name.map(|name| copy_string(name, context)).transpose()?);
            push(&mut scene[mesh_id].morph_targets, target, context)?;
            push(&mut scene[mesh_id].default_morph_weights, weight, context)?;
            push(bindings, binding, context)?;
        }
    }
    Ok(())
}

fn shapes<'tree, 'source>(
    mesh: &MeshSource<'_, 'tree, 'source>,
    channel: Object<'_, '_>,
    context: &mut ImportContext<'_>,
) -> Result<Vec<Object<'tree, 'source>>, ImportError> {
    let mut shapes = Vec::new();
    let mut seen = HashMap::new();
    for link in mesh.doc.incoming(channel.id) {
        context.check_cancelled()?;
        let Some(object) = mesh.doc.object(link.source).filter(|object| {
            link.property.is_none() && object.kind() == "Geometry" && object.subtype() == "Shape"
        }) else {
            continue;
        };
        if !seen.contains_key(&object.id) {
            reserve_map(&mut seen, mesh.budget, "FBX blend shape lookup")?;
            seen.insert(object.id, ());
            push(&mut shapes, object, context)?;
        }
    }
    if shapes.is_empty() {
        context.recover(
            "fbx.blend_shape",
            format!("FBX blend shape channel {} has no target shape", channel.id),
            None,
        )?;
    }
    Ok(shapes)
}

fn thresholds(
    node: &FbxNode<'_>,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Vec<f64>, ImportError> {
    // Keep invalid entries in their authored slots so Lenient can find the greatest valid one.
    match node.properties.as_slice() {
        [
            FbxProperty::Array(Array::Binary {
                encoding: encoding @ (ArrayEncoding::F32 | ArrayEncoding::F64),
                count,
                bytes,
                big_endian,
            }),
        ] => {
            if count.checked_mul(encoding.width()) != Some(bytes.len()) {
                return Err(invalid("FullWeights byte count mismatch"));
            }
            let mut weights = budget.array(*count, "FBX in-between thresholds")?;
            for (index, chunk) in bytes.chunks_exact(encoding.width()).enumerate() {
                checkpoint(index, context)?;
                let weight = if *encoding == ArrayEncoding::F32 {
                    let mut bytes: [u8; 4] = chunk
                        .try_into()
                        .map_err(|_| invalid("truncated FullWeights array"))?;
                    if *big_endian {
                        bytes.reverse();
                    }
                    f64::from(f32::from_le_bytes(bytes))
                } else {
                    let mut bytes: [u8; 8] = chunk
                        .try_into()
                        .map_err(|_| invalid("truncated FullWeights array"))?;
                    if *big_endian {
                        bytes.reverse();
                    }
                    f64::from_le_bytes(bytes)
                };
                weights.push(weight);
            }
            Ok(weights)
        }
        [FbxProperty::Array(Array::Ascii { count, numbers })] => {
            let mut weights = budget.array(*count, "FBX in-between thresholds")?;
            for (index, token) in numeric_tokens(numbers).enumerate() {
                checkpoint(index, context)?;
                if weights.len() == *count {
                    return Err(invalid("FullWeights ASCII array count mismatch"));
                }
                let parsed = token.parse::<f64>().ok().filter(|v| v.is_finite());
                weights.push(parsed.unwrap_or(f64::NAN));
            }
            if weights.len() != *count {
                return Err(invalid("FullWeights ASCII array count mismatch"));
            }
            Ok(weights)
        }
        [FbxProperty::Array(_)] => node.floats(budget, context),
        values => {
            let mut weights = budget.array(values.len(), "FBX in-between thresholds")?;
            for index in 0..values.len() {
                checkpoint(index, context)?;
                weights.push(node.number(index).unwrap_or(f64::NAN));
            }
            Ok(weights)
        }
    }
}

fn monotonic_weights(
    weights: &[f64],
    count: usize,
    context: &ImportContext<'_>,
) -> Result<bool, ImportError> {
    if weights.len() != count {
        return Ok(false);
    }
    let mut previous = 0.0;
    for (index, &weight) in weights.iter().enumerate() {
        checkpoint(index, context)?;
        if !weight.is_finite() || weight <= previous {
            return Ok(false);
        }
        previous = weight;
    }
    Ok(true)
}

fn read_offsets(
    mesh: &MeshSource<'_, '_, '_>,
    channel: Object<'_, '_>,
    shape: Object<'_, '_>,
    weights: &[f64],
    blender_weights: bool,
    context: &mut ImportContext<'_>,
) -> Result<Option<Vec<Offset>>, ImportError> {
    let shape = shape.element;
    let points = shape
        .child("Indexes")
        .map(|node| node.integers(mesh.budget, context))
        .transpose()?
        .unwrap_or_default();
    let positions = shape
        .child("Vertices")
        .map(|node| node.floats(mesh.budget, context))
        .transpose()?
        .unwrap_or_default();
    let normals = shape
        .child("Normals")
        .map(|node| node.floats(mesh.budget, context))
        .transpose()?
        .unwrap_or_default();
    if !positions.len().is_multiple_of(3)
        || positions.len() / 3 != points.len()
        || (!normals.is_empty() && normals.len() != positions.len())
    {
        return Err(invalid(
            "shape Indexes, Vertices and Normals have inconsistent lengths",
        ));
    }

    let vertex_weights = blender_weights && weights.len() == points.len() && !weights.is_empty();
    // Normalize the delta to a channel value of 100 so animation and default weights
    // both use the same percent-to-unit conversion, even with a different threshold.
    let scale = match weights {
        _ if vertex_weights => 1.0,
        [] => 1.0,
        &[full] if full != 0.0 => 100.0 / full,
        _ => {
            context.recover(
                "fbx.blend_full_weights",
                format!(
                    "FBX blend shape channel {} has unsupported FullWeights for one target",
                    channel.id
                ),
                None,
            )?;
            return Ok(None);
        }
    };
    let mut offsets = mesh.budget.array(points.len(), "FBX shape offsets")?;
    for (i, source) in points.into_iter().enumerate() {
        checkpoint(i, context)?;
        let point = control_point(source, mesh.projection.control_point_count, "shape Indexes")?;
        let base = i * 3;
        let scale = if vertex_weights {
            weights[i] / 100.0
        } else {
            scale
        };
        let position = delta(&positions[base..base + 3], scale)?;
        let normal = normals
            .get(base..base + 3)
            .map(|values| delta(values, scale))
            .transpose()?
            .unwrap_or_default();
        offsets.push(Offset {
            point,
            position,
            normal,
        });
    }
    context.check_cancelled()?;
    offsets.sort_unstable_by_key(|offset| offset.point);
    for (i, pair) in offsets.windows(2).enumerate() {
        checkpoint(i, context)?;
        if pair[0].point == pair[1].point {
            return Err(invalid("shape has duplicate control point indexes"));
        }
    }
    Ok(Some(offsets))
}

fn delta(values: &[f64], scale: f64) -> Result<[f32; 3], ImportError> {
    let delta = std::array::from_fn(|i| (values[i] * scale) as f32);
    if delta.into_iter().all(f32::is_finite) {
        Ok(delta)
    } else {
        Err(invalid("shape delta exceeds the finite f32 range"))
    }
}

fn project(
    mesh: &MeshSource<'_, '_, '_>,
    target: &mut LogicalMesh,
    channel: i64,
    offsets: &[Offset],
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut missing_vertex_normals = false;
    for (primitive, points) in target
        .primitives
        .iter_mut()
        .zip(&mesh.projection.control_points)
    {
        let vertex_normals = primitive
            .normals
            .as_ref()
            .is_some_and(|normals| normals.domain == AttributeDomain::Vertex);
        let mut positions = SparseDelta::default();
        let mut normals = SparseDelta::default();
        for (vertex, &point) in points.iter().enumerate() {
            checkpoint(vertex, context)?;
            if let Ok(index) = offsets.binary_search_by_key(&point, |offset| offset.point) {
                let offset = &offsets[index];
                positions.append(vertex, offset.position, context)?;
                if vertex_normals {
                    normals.append(vertex, offset.normal, context)?;
                } else {
                    missing_vertex_normals |= offset.normal != [0.0; 3];
                }
            }
        }
        let deltas = MorphTargetDeltas::default()
            .with_positions(positions.finish())
            .with_normals(normals.finish())
            .with_tangents(None);
        push(&mut primitive.morph_deltas, deltas, context)?;
    }
    if missing_vertex_normals {
        context.recover("fbx.blend_normals", format!("FBX blend shape channel {channel} has normal deltas on a primitive without vertex-domain normals"), None)?;
    }
    Ok(())
}
