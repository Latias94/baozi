use std::collections::HashMap;

use baozi::{
    ImportLimits,
    scene::{
        ColorInterpretation, LogicalMesh, MeshId, MorphDelta, MorphMode, Primitive, TangentBasis,
        TexcoordValues, TopologyKind,
    },
};
use bevy::{
    asset::{LoadContext, RenderAssetUsages},
    mesh::{
        Indices, PrimitiveTopology, VertexAttributeValues,
        morph::{MorphAttributes, MorphTargetImage},
    },
    prelude::*,
};

use crate::{BaoziLoadError, labeled};

pub(crate) struct PrimitiveAsset {
    pub(crate) mesh: Handle<Mesh>,
    pub(crate) skinned: bool,
    pub(crate) morphed: bool,
}

pub(crate) struct MeshAssets {
    assets: HashMap<(MeshId, bool), Vec<PrimitiveAsset>>,
    morph_bytes: u64,
    morph_limit: u64,
    restore_authored_uv_signs: bool,
}

impl MeshAssets {
    pub(crate) fn new(limits: &ImportLimits, restore_authored_uv_signs: bool) -> Self {
        Self {
            assets: HashMap::new(),
            morph_bytes: 0,
            morph_limit: limits.max_image_bytes,
            restore_authored_uv_signs,
        }
    }

    pub(crate) fn get(
        &mut self,
        id: MeshId,
        logical: &LogicalMesh,
        skinned: bool,
        context: &mut LoadContext<'_>,
    ) -> Result<&[PrimitiveAsset], BaoziLoadError> {
        let has_weights = logical
            .primitives
            .iter()
            .any(|primitive| primitive.influences.is_some());
        let skinned = skinned && has_weights;
        let entry = match self.assets.entry((id, skinned)) {
            std::collections::hash_map::Entry::Occupied(entry) => return Ok(entry.into_mut()),
            std::collections::hash_map::Entry::Vacant(entry) => entry,
        };
        let mut assets = Vec::with_capacity(logical.primitives.len());
        for (index, primitive) in logical.primitives.iter().enumerate() {
            let suffix = if has_weights && !skinned {
                "/Rigid"
            } else {
                ""
            };
            let label = format!("Mesh{}/Primitive{index}{suffix}", id.index());
            let use_skin = skinned && primitive.influences.is_some();
            let mut mesh = project(primitive, use_skin, self.restore_authored_uv_signs)
                .map_err(|reason| BaoziLoadError::Projection(format!("{label}: {reason}")))?;
            let morphed = !primitive.positions.is_empty()
                && primitive.morph_deltas.iter().any(|delta| {
                    delta.positions.is_some() || delta.normals.is_some() || delta.tangents.is_some()
                });
            if morphed {
                let vertices = primitive.positions.len() as u64;
                let count = logical.morph_targets.len() as u64;
                let maximum_layer = vertices * MorphAttributes::COMPONENT_COUNT as u64 + 2047;
                self.morph_bytes = self.morph_bytes.saturating_add(maximum_layer * count * 4);
                ImportLimits::check_bytes(
                    "Bevy morph texture bytes",
                    self.morph_bytes,
                    self.morph_limit,
                )?;
                let morph = morph_image(logical, primitive)?;
                mesh.set_morph_targets(labeled(context, format!("{label}/MorphTargets"), morph));
                mesh.set_morph_target_names(
                    logical
                        .morph_targets
                        .iter()
                        .enumerate()
                        .map(|(index, target)| {
                            target
                                .name
                                .clone()
                                .unwrap_or_else(|| format!("Target{index}"))
                        })
                        .collect(),
                );
            }
            assets.push(PrimitiveAsset {
                mesh: labeled(context, label, mesh),
                skinned: use_skin,
                morphed,
            });
        }
        Ok(entry.insert(assets))
    }
}

fn project(
    primitive: &Primitive,
    skinned: bool,
    restore_authored_uv_signs: bool,
) -> Result<Mesh, &'static str> {
    if !primitive.is_vertex_domain() {
        return Err("GPU preparation did not produce vertex-domain attributes");
    }
    let topology = match primitive.topology {
        TopologyKind::Points => PrimitiveTopology::PointList,
        TopologyKind::Lines => PrimitiveTopology::LineList,
        TopologyKind::LineStrip | TopologyKind::LineLoop => PrimitiveTopology::LineStrip,
        TopologyKind::Triangles => PrimitiveTopology::TriangleList,
        TopologyKind::TriangleStrip => PrimitiveTopology::TriangleStrip,
        _ => return Err("GPU preparation left a topology Bevy does not support"),
    };
    let positions = primitive
        .positions
        .as_f32()
        .ok_or("positions were not narrowed to f32")?;
    let mut mesh = Mesh::new(topology, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.to_vec());
    if primitive.topology == TopologyKind::LineLoop && primitive.corner_count() >= 2 {
        let mut indices = Vec::with_capacity(primitive.corner_count() + 1);
        match &primitive.indices {
            Some(source) => indices.extend_from_slice(source),
            None => {
                let count = u32::try_from(positions.len()).map_err(|_| "too many loop vertices")?;
                indices.extend(0..count);
            }
        }
        indices.push(indices[0]);
        mesh.insert_indices(Indices::U32(indices));
    } else if let Some(indices) = &primitive.indices {
        mesh.insert_indices(Indices::U32(indices.clone()));
    }
    if let Some(normals) = &primitive.normals {
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals.values.clone());
    }
    if let Some(tangents) = &primitive.tangents {
        let negate = match tangents.basis {
            TangentBasis::SignInW => Some(restore_authored_uv_signs),
            TangentBasis::MikkTSpace | TangentBasis::MikkTSpaceUv(_) => Some(true),
            _ => None,
        };
        if let Some(negate) = negate {
            let mut values = tangents.values.clone();
            if negate {
                for row in &mut values {
                    row[3] = -row[3];
                }
            }
            mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, values);
        }
    }
    for (attribute, uv) in [Mesh::ATTRIBUTE_UV_0, Mesh::ATTRIBUTE_UV_1]
        .into_iter()
        .zip(&primitive.texcoords)
    {
        let values = match &uv.values {
            TexcoordValues::Vec2(values) => values.clone(),
            TexcoordValues::Vec3(values) => values.iter().map(|&[u, v, _]| [u, v]).collect(),
            _ => return Err("unknown UV format"),
        };
        mesh.insert_attribute(attribute, values);
    }
    if let Some(colors) = primitive.primary_color() {
        let mut values = colors.clone().into_rgba_f32();
        if colors.color_space == ColorInterpretation::SrgbColor {
            for [red, green, blue, _] in &mut values {
                [*red, *green, *blue] =
                    ColorInterpretation::srgb_to_linear_rgb([*red, *green, *blue]);
            }
        }
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, values);
    }
    if skinned {
        let influences = primitive
            .influences
            .as_ref()
            .ok_or("missing skin weights")?;
        let mut joints = Vec::with_capacity(positions.len());
        let mut weights = Vec::with_capacity(positions.len());
        for vertex in 0..positions.len() {
            let (row_joints, row_weights) =
                influences.row(vertex).ok_or("invalid skin weight row")?;
            if row_joints.len() > 4 || !row_weights.iter().any(|&weight| weight > 0.0) {
                return Err(
                    "Bevy requires one to four skin influences with positive total weight per vertex",
                );
            }
            let mut indices = [0_u16; 4];
            let mut values = [0.0; 4];
            for (slot, (&joint, &weight)) in row_joints.iter().zip(row_weights).enumerate() {
                indices[slot] =
                    u16::try_from(joint).map_err(|_| "joint index does not fit in u16")?;
                values[slot] = weight;
            }
            joints.push(indices);
            weights.push(values);
        }
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(joints),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
    }
    Ok(mesh)
}

fn morph_image(logical: &LogicalMesh, primitive: &Primitive) -> Result<Image, BaoziLoadError> {
    let targets = logical
        .morph_targets
        .iter()
        .zip(&primitive.morph_deltas)
        .map(|(info, deltas)| {
            let absolute = info.mode == MorphMode::Absolute;
            let mut positions = delta_values(deltas.positions.as_ref());
            let mut normals = delta_values(deltas.normals.as_ref());
            let mut tangents = delta_values(deltas.tangents.as_ref());
            (0..primitive.positions.len()).map(move |vertex| {
                let position = positions(vertex).map_or(Vec3::ZERO, |value| {
                    let base = if absolute {
                        primitive.positions.get_f32(vertex)
                    } else {
                        [0.0; 3]
                    };
                    Vec3::from_array(value) - Vec3::from_array(base)
                });
                let normal = normals(vertex).map_or(Vec3::ZERO, |value| {
                    let base = if absolute {
                        primitive.normals.as_ref().unwrap().values[vertex]
                    } else {
                        [0.0; 3]
                    };
                    Vec3::from_array(value) - Vec3::from_array(base)
                });
                let tangent = tangents(vertex).map_or(Vec3::ZERO, |value| {
                    let base = if absolute {
                        Vec4::from_array(primitive.tangents.as_ref().unwrap().values[vertex])
                            .truncate()
                    } else {
                        Vec3::ZERO
                    };
                    Vec3::from_array(value) - base
                });
                MorphAttributes::new(position, normal, tangent)
            })
        });
    Ok(MorphTargetImage::new(
        targets,
        primitive.positions.len(),
        RenderAssetUsages::default(),
    )?
    .0)
}

fn delta_values(delta: Option<&MorphDelta>) -> impl FnMut(usize) -> Option<[f32; 3]> + '_ {
    let mut cursor = 0;
    move |vertex| match delta {
        Some(MorphDelta::Dense(values)) => Some(values[vertex]),
        Some(MorphDelta::Sparse { indices, values })
            if indices.get(cursor) == Some(&(vertex as u32)) =>
        {
            cursor += 1;
            Some(values[cursor - 1])
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use baozi::scene::{AttributeDomain, Positions, TangentAttribute};

    use super::*;

    #[test]
    fn authored_signs_stay_unchanged_and_unknown_tangents_are_omitted() {
        let mut primitive = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.0; 3]]));
        let value = [1.0, 0.0, 0.0, -1.0];
        primitive.tangents = Some(TangentAttribute::new(
            AttributeDomain::Vertex,
            vec![value],
            TangentBasis::SignInW,
        ));
        let mesh = project(&primitive, false, false).unwrap();
        let Some(VertexAttributeValues::Float32x4(tangents)) =
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
        else {
            panic!("expected the authored tangent");
        };
        assert_eq!(tangents.as_slice(), [value]);

        let tangents = primitive.tangents.as_mut().unwrap();
        tangents.values[0][3] = 0.0;
        tangents.basis = TangentBasis::Unknown;
        assert!(
            project(&primitive, false, false)
                .unwrap()
                .attribute(Mesh::ATTRIBUTE_TANGENT)
                .is_none()
        );
    }
}
