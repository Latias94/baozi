use std::{borrow::Cow, collections::HashMap};

use baozi::{
    ImportLimits,
    scene::{
        ColorInterpretation, LogicalMesh, Material as BaoziMaterial, MaterialId, MeshId,
        MorphDelta, MorphMode, MorphTargetInfo, Primitive, TangentBasis, TexcoordValues,
        TopologyKind,
    },
};
use bevy::{
    asset::{LoadContext, RenderAssetUsages},
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues, morph::MorphAttributes},
    prelude::*,
};

use crate::{BaoziLoadError, labeled};

pub(crate) struct PrimitiveAsset {
    mesh: Handle<Mesh>,
    mirrored: Option<Handle<Mesh>>,
    pub(crate) material: Option<MaterialId>,
    pub(crate) skinned: bool,
    pub(crate) morphed: bool,
}

impl PrimitiveAsset {
    pub(crate) fn mesh(&self, mirrored: bool) -> &Handle<Mesh> {
        self.mirrored
            .as_ref()
            .filter(|_| mirrored)
            .unwrap_or(&self.mesh)
    }
}

#[derive(Clone, Copy, Default)]
struct VariantUsage {
    used: bool,
    mirrored: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Usage {
    has_weights: bool,
    skinned: VariantUsage,
    rigid: VariantUsage,
}

impl Usage {
    pub(crate) fn new(mesh: &LogicalMesh) -> Self {
        Self {
            has_weights: mesh
                .primitives
                .iter()
                .any(|primitive| primitive.influences.is_some()),
            skinned: VariantUsage::default(),
            rigid: VariantUsage::default(),
        }
    }

    pub(crate) fn record(&mut self, skinned: bool, mirrored: bool) {
        let variant = if skinned && self.has_weights {
            &mut self.skinned
        } else {
            &mut self.rigid
        };
        variant.used = true;
        variant.mirrored |= mirrored;
    }
}

pub(crate) struct MeshAssets {
    assets: HashMap<(MeshId, bool), Vec<PrimitiveAsset>>,
    morph_bytes: u64,
    morph_limit: u64,
}

impl MeshAssets {
    pub(crate) fn new(limits: &ImportLimits) -> Self {
        Self {
            assets: HashMap::new(),
            morph_bytes: 0,
            morph_limit: limits.max_image_bytes,
        }
    }

    pub(crate) fn get(
        &mut self,
        id: MeshId,
        logical: &mut LogicalMesh,
        usage: Usage,
        skinned: bool,
        materials: &[BaoziMaterial],
        context: &mut LoadContext<'_>,
    ) -> Result<&[PrimitiveAsset], BaoziLoadError> {
        let skinned = skinned && usage.has_weights;
        let want_mirrored = if skinned { usage.skinned } else { usage.rigid }.mirrored;
        let keep_source =
            usage.rigid.used && usage.skinned.used && !self.assets.contains_key(&(id, !skinned));
        let entry = match self.assets.entry((id, skinned)) {
            std::collections::hash_map::Entry::Occupied(entry) => return Ok(entry.into_mut()),
            std::collections::hash_map::Entry::Vacant(entry) => entry,
        };
        let (borrowed, owned) = if keep_source {
            (logical.primitives.as_slice(), Vec::new())
        } else {
            (&[][..], std::mem::take(&mut logical.primitives))
        };
        let mut assets = Vec::with_capacity(borrowed.len() + owned.len());
        let primitives = borrowed
            .iter()
            .map(Cow::Borrowed)
            .chain(owned.into_iter().map(Cow::Owned));
        for (index, primitive) in primitives.enumerate() {
            let suffix = if usage.has_weights && !skinned {
                "/Rigid"
            } else {
                ""
            };
            let label = format!("Mesh{}/Primitive{index}{suffix}", id.index());
            let use_skin = skinned && primitive.influences.is_some();
            let material = primitive.material;
            let mirror = want_mirrored
                && !use_skin
                && primitive.topology == TopologyKind::Triangles
                && material.is_none_or(|id| !materials[id.index()].double_sided);
            let morphed = !primitive.positions.is_empty()
                && primitive.morph_deltas.iter().any(|delta| {
                    delta.positions.is_some() || delta.normals.is_some() || delta.tangents.is_some()
                });
            let morphs = if morphed {
                let count = primitive
                    .positions
                    .len()
                    .checked_mul(logical.morph_targets.len())
                    .ok_or_else(|| BaoziLoadError::Projection("too many morph deltas".into()))?;
                let copies = if mirror { 2 } else { 1 };
                self.morph_bytes = self.morph_bytes.saturating_add(
                    (count as u64).saturating_mul(size_of::<MorphAttributes>() as u64 * copies),
                );
                ImportLimits::check_bytes(
                    "Bevy morph target bytes",
                    self.morph_bytes,
                    self.morph_limit,
                )?;
                Some(morph_targets(&logical.morph_targets, &primitive, count)?)
            } else {
                None
            };
            let mut mesh = project(primitive, use_skin)
                .map_err(|reason| BaoziLoadError::Projection(format!("{label}: {reason}")))?;
            if let Some(morphs) = morphs {
                mesh.set_morph_targets(morphs);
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
            let mirrored = if mirror {
                let reversed = reverse_triangles(mesh.clone())
                    .map_err(|reason| BaoziLoadError::Projection(format!("{label}: {reason}")))?;
                Some(labeled(context, format!("{label}/Mirrored"), reversed))
            } else {
                None
            };
            assets.push(PrimitiveAsset {
                mesh: labeled(context, label, mesh),
                mirrored,
                material,
                skinned: use_skin,
                morphed,
            });
        }
        Ok(entry.insert(assets))
    }
}

fn reverse_triangles(mut mesh: Mesh) -> Result<Mesh, &'static str> {
    if mesh.indices().is_none() {
        let vertex_count = u32::try_from(mesh.count_vertices()).map_err(|_| "too many vertices")?;
        mesh.insert_indices(Indices::U32((0..vertex_count).collect()));
    }
    mesh.with_inverted_winding()
        .map_err(|_| "could not reverse triangle winding")
}

fn project(primitive: Cow<'_, Primitive>, skinned: bool) -> Result<Mesh, &'static str> {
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
    let corners = primitive.corner_count();
    let vertex_count = primitive.positions.len();
    if primitive.positions.as_f32().is_none() {
        return Err("positions were not narrowed to f32");
    }
    let mut mesh = Mesh::new(topology, RenderAssetUsages::default());
    if skinned {
        insert_skin_weights(&mut mesh, &primitive)?;
    }
    let primitive = match primitive {
        Cow::Owned(primitive) => primitive,
        Cow::Borrowed(source) => {
            let mut primitive = Primitive::new(source.topology, source.positions.clone());
            primitive.indices = source.indices.clone();
            primitive.normals = source.normals.clone();
            primitive.tangents = source
                .tangents
                .as_ref()
                .filter(|value| signed_tangent(value.basis))
                .cloned();
            primitive
                .texcoords
                .extend(source.texcoords.iter().take(2).cloned());
            primitive.colors.extend(source.primary_color().cloned());
            primitive
        }
    };
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, primitive.positions.into_f32_vec());
    if primitive.topology == TopologyKind::LineLoop && corners >= 2 {
        let mut indices = match primitive.indices {
            Some(source) => source,
            None => {
                (0..u32::try_from(vertex_count).map_err(|_| "too many loop vertices")?).collect()
            }
        };
        indices.push(indices[0]);
        mesh.insert_indices(Indices::U32(indices));
    } else if let Some(indices) = primitive.indices {
        mesh.insert_indices(Indices::U32(indices));
    }
    if let Some(normals) = primitive.normals {
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals.into_values());
    }
    if let Some(tangents) = primitive.tangents
        && signed_tangent(tangents.basis)
    {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents.into_values());
    }
    for (attribute, uv) in [Mesh::ATTRIBUTE_UV_0, Mesh::ATTRIBUTE_UV_1]
        .into_iter()
        .zip(primitive.texcoords)
    {
        let values = match uv.values {
            TexcoordValues::Vec2(values) => values,
            TexcoordValues::Vec3(values) => values.into_iter().map(|[u, v, _]| [u, v]).collect(),
            _ => return Err("unknown UV format"),
        };
        mesh.insert_attribute(attribute, values);
    }
    if let Some(colors) = primitive.colors.into_iter().next() {
        let color_space = colors.color_space;
        let mut values = colors.into_rgba_f32();
        if color_space == ColorInterpretation::SrgbColor {
            for [red, green, blue, _] in &mut values {
                [*red, *green, *blue] =
                    ColorInterpretation::srgb_to_linear_rgb([*red, *green, *blue]);
            }
        }
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, values);
    }
    Ok(mesh)
}

fn signed_tangent(basis: TangentBasis) -> bool {
    matches!(basis, TangentBasis::SignInW | TangentBasis::MikkTSpace(_))
}

fn insert_skin_weights(mesh: &mut Mesh, primitive: &Primitive) -> Result<(), &'static str> {
    let influences = primitive
        .influences
        .as_ref()
        .ok_or("missing skin weights")?;
    let vertex_count = primitive.positions.len();
    let mut joints = Vec::with_capacity(vertex_count);
    let mut weights = Vec::with_capacity(vertex_count);
    for vertex in 0..vertex_count {
        let (row_joints, row_weights) = influences.row(vertex).ok_or("invalid skin weight row")?;
        if row_joints.len() > 4 || !row_weights.iter().any(|&weight| weight > 0.0) {
            return Err(
                "Bevy requires one to four skin influences with positive total weight per vertex",
            );
        }
        let mut indices = [0_u16; 4];
        let mut values = [0.0; 4];
        for (slot, (&joint, &weight)) in row_joints.iter().zip(row_weights).enumerate() {
            indices[slot] = u16::try_from(joint).map_err(|_| "joint index does not fit in u16")?;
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
    Ok(())
}

fn morph_targets(
    targets: &[MorphTargetInfo],
    primitive: &Primitive,
    count: usize,
) -> Result<Vec<MorphAttributes>, BaoziLoadError> {
    let targets = targets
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
    let mut attributes = Vec::new();
    attributes.try_reserve_exact(count).map_err(|error| {
        BaoziLoadError::Projection(format!("could not allocate morph targets: {error}"))
    })?;
    attributes.extend(targets.flatten());
    Ok(attributes)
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
        let mesh = project(Cow::Borrowed(&primitive), false).unwrap();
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
            project(Cow::Owned(primitive), false)
                .unwrap()
                .attribute(Mesh::ATTRIBUTE_TANGENT)
                .is_none()
        );
    }
}
