use std::collections::HashMap;

use baozi_core::{
    AttributeDomain, LogicalMesh, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Scene,
};
use baozi_import::{ImportContext, ImportError};

use super::{MeshSource, MorphBinding, checkpoint, control_point, is_deformer};
use crate::document::Object;
use crate::properties::PropertySet;
use crate::scene::reserve_map;
use crate::{copy_string, invalid, tree::push};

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

        let Some(shape) = single_shape(mesh, channel, context)? else {
            continue;
        };
        let Some(offsets) = read_offsets(mesh, channel, shape, blender_weights, context)? else {
            continue;
        };
        let template = mesh.doc.template("Deformer", Some("FbxBlendShapeChannel"));
        let properties = PropertySet::new(channel.element, template);
        let weight = (properties.number("DeformPercent")?.unwrap_or(0.0) / 100.0) as f32;
        if !weight.is_finite() {
            return Err(invalid("DeformPercent exceeds the finite f32 range"));
        }
        let name = shape.name().filter(|name| !name.is_empty()).or_else(|| {
            channel
                .name()
                .map(|name| name.strip_prefix("SubDeformer::").unwrap_or(name))
                .filter(|name| !name.is_empty())
        });
        let target_index = u32::try_from(scene[mesh_id].morph_targets.len())
            .map_err(|_| invalid("morph target index exceeds u32"))?;
        project(mesh, &mut scene[mesh_id], channel.id, &offsets, context)?;
        let target = MorphTargetInfo {
            name: name.map(|name| copy_string(name, context)).transpose()?,
            ..Default::default()
        };
        push(&mut scene[mesh_id].morph_targets, target, context)?;
        push(&mut scene[mesh_id].default_morph_weights, weight, context)?;
        push(
            bindings,
            MorphBinding {
                source: channel.id,
                mesh: mesh_id,
                target_index,
            },
            context,
        )?;
    }
    Ok(())
}

fn single_shape<'tree, 'source>(
    mesh: &MeshSource<'_, 'tree, 'source>,
    channel: Object<'_, '_>,
    context: &mut ImportContext<'_>,
) -> Result<Option<Object<'tree, 'source>>, ImportError> {
    let mut shape: Option<Object<'_, '_>> = None;
    for link in mesh.doc.incoming(channel.id) {
        context.check_cancelled()?;
        let Some(object) = mesh.doc.object(link.source).filter(|object| {
            link.property.is_none() && object.kind() == "Geometry" && object.subtype() == "Shape"
        }) else {
            continue;
        };
        if let Some(selected) = shape {
            if selected.id == object.id {
                continue;
            }
            context.recover(
                "fbx.blend_inbetween",
                format!("FBX blend shape channel {} has in-between targets that require piecewise morph weights", channel.id),
                None,
            )?;
            return Ok(None);
        }
        shape = Some(object);
    }
    if shape.is_none() {
        context.recover(
            "fbx.blend_shape",
            format!("FBX blend shape channel {} has no target shape", channel.id),
            None,
        )?;
    }
    Ok(shape)
}

fn read_offsets(
    mesh: &MeshSource<'_, '_, '_>,
    channel: Object<'_, '_>,
    shape: Object<'_, '_>,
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

    let weights = channel
        .element
        .child("FullWeights")
        .map(|node| node.floats(mesh.budget, context))
        .transpose()?
        .unwrap_or_default();
    let vertex_weights = blender_weights && weights.len() == points.len() && !weights.is_empty();
    // Normalize the delta to a channel value of 100 so animation and default weights
    // both use the same percent-to-unit conversion, even with a different threshold.
    let scale = match weights.as_slice() {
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
        let deltas = MorphTargetDeltas {
            positions: positions.finish(),
            normals: normals.finish(),
            tangents: None,
        };
        push(&mut primitive.morph_deltas, deltas, context)?;
    }
    if missing_vertex_normals {
        context.recover("fbx.blend_normals", format!("FBX blend shape channel {channel} has normal deltas on a primitive without vertex-domain normals"), None)?;
    }
    Ok(())
}
