use std::collections::BTreeMap;

use baozi_core::{
    AttributeDomain, InfluenceRows, MorphDelta, Positions, Primitive, TangentAttribute,
    TexcoordValues, TypedAttribute,
};

use crate::ModelError;
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;

use super::{invalid, row};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct VertexKey {
    vertex: u32,
    normal: [u32; 3],
    uv: [u32; 2],
    tangent: Option<[u32; 4]>,
}

#[derive(Clone, Copy)]
struct Vertex {
    source: usize,
    normal: [f32; 3],
    uv: [f32; 2],
    tangent: Option<[f32; 4]>,
}

// Procedural lowering emits one UV set and generates corner tangents from the
// final shading normals. Promote the whole frame after tangent generation so
// a signed UV seam and a custom normal seam can each split a vertex.
pub(crate) fn promote_animated_frames(
    primitive: &mut Primitive,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let Some(normals) = primitive.normals.as_ref() else {
        return Ok(());
    };
    let [uv] = primitive.texcoords.as_slice() else {
        return Err(invalid("animated procedural frames require one UV set"));
    };
    let TexcoordValues::Vec2(uv_values) = &uv.values else {
        return Err(invalid(
            "animated procedural frames require two-component UVs",
        ));
    };
    let corner_count = primitive.corner_count();
    ledger.charge_buffer(
        corner_count,
        size_of::<VertexKey>() + size_of::<Vertex>() + 32 + size_of::<u32>(),
    )?;
    ledger.charge_work(product(
        corner_count,
        1 + corner_count.checked_ilog2().unwrap_or(0) as usize,
    )?)?;
    let mut indices = Vec::with_capacity(corner_count);
    let mut vertices = Vec::new();
    let mut remap = BTreeMap::new();
    let basis = primitive.tangents.as_ref().map(|tangents| tangents.basis);
    for corner in 0..corner_count {
        control.check()?;
        let source = primitive
            .try_vertex_index(corner)
            .ok_or_else(|| invalid("invalid animated procedural vertex index"))?;
        let normal = normals.values[row(normals.domain, corner, source)?];
        let uv = uv_values[row(uv.domain, corner, source)?];
        let tangent = primitive
            .tangents
            .as_ref()
            .map(|attr| Ok(attr.values[row(attr.domain, corner, source)?]))
            .transpose()?;
        let key = VertexKey {
            vertex: u32::try_from(source).map_err(|_| overflow())?,
            normal: normal.map(canonical_bits),
            uv: uv.map(canonical_bits),
            tangent: tangent.map(|t: [f32; 4]| t.map(canonical_bits)),
        };
        let index = u32::try_from(vertices.len()).map_err(|_| overflow())?;
        let mapped = *remap.entry(key).or_insert_with(|| {
            vertices.push(Vertex {
                source,
                normal,
                uv,
                tangent,
            });
            index
        });
        indices.push(mapped);
    }
    ledger.charge_geometry(vertices.len().saturating_sub(primitive.positions.len()), 0)?;
    ledger.charge_buffer(vertices.len(), size_of::<Vertex>() + size_of::<[f64; 3]>())?;
    if let Some(influences) = &primitive.influences {
        primitive.influences = Some(remap_influences(influences, &vertices, ledger, control)?);
    }
    for morph in &mut primitive.morph_deltas {
        for delta in [
            &mut morph.positions,
            &mut morph.normals,
            &mut morph.tangents,
        ]
        .into_iter()
        .flatten()
        {
            *delta = remap_morph(delta, &vertices, ledger, control)?;
        }
    }
    primitive.positions = if let Some(positions) = primitive.positions.as_f32() {
        Positions::F32(vertices.iter().map(|v| positions[v.source]).collect())
    } else {
        Positions::F64(
            vertices
                .iter()
                .map(|v| primitive.positions.get_f64(v.source))
                .collect(),
        )
    };
    primitive.indices = Some(indices);
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vertices.iter().map(|v| v.normal).collect(),
    ));
    primitive.texcoords[0].domain = AttributeDomain::Vertex;
    primitive.texcoords[0].values = TexcoordValues::Vec2(vertices.iter().map(|v| v.uv).collect());
    primitive.tangents = basis.map(|basis| {
        TangentAttribute::new(
            AttributeDomain::Vertex,
            vertices
                .iter()
                .map(|v| v.tangent.expect("one tangent per corner"))
                .collect(),
            basis,
        )
    });
    Ok(())
}

fn canonical_bits(value: f32) -> u32 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

fn remap_influences(
    source: &InfluenceRows,
    vertices: &[Vertex],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<InfluenceRows, ModelError> {
    ledger.charge_buffer(
        vertices.len().checked_add(1).ok_or_else(overflow)?,
        size_of::<u32>(),
    )?;
    let mut result = InfluenceRows::new(vec![0], Vec::new(), Vec::new());
    for vertex in vertices {
        control.check()?;
        let (joints, weights) = source
            .row(vertex.source)
            .ok_or_else(|| invalid("missing animated procedural influence row"))?;
        ledger.charge_work(joints.len())?;
        ledger.charge_buffer(joints.len(), 2 * size_of::<(u32, f32)>())?;
        result.joints.extend_from_slice(joints);
        result.weights.extend_from_slice(weights);
        result
            .offsets
            .push(u32::try_from(result.joints.len()).map_err(|_| overflow())?);
    }
    Ok(result)
}

fn remap_morph(
    delta: &MorphDelta,
    vertices: &[Vertex],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<MorphDelta, ModelError> {
    match delta {
        MorphDelta::Dense(values) => {
            ledger.charge_buffer(vertices.len(), size_of::<[f32; 3]>())?;
            ledger.charge_work(vertices.len())?;
            let mut output = Vec::with_capacity(vertices.len());
            for vertex in vertices {
                control.check()?;
                output.push(
                    *values
                        .get(vertex.source)
                        .ok_or_else(|| invalid("missing animated procedural morph row"))?,
                );
            }
            Ok(MorphDelta::Dense(output))
        }
        MorphDelta::Sparse { indices, values } => {
            ledger.charge_work(product(
                vertices.len(),
                1 + indices.len().checked_ilog2().unwrap_or(0) as usize,
            )?)?;
            let mut out_indices = Vec::new();
            let mut out_values = Vec::new();
            for (index, vertex) in vertices.iter().enumerate() {
                control.check()?;
                if let Ok(row) = indices.binary_search(&(vertex.source as u32)) {
                    ledger.charge_buffer(1, 2 * size_of::<(u32, [f32; 3])>())?;
                    out_indices.push(index as u32);
                    out_values.push(
                        *values
                            .get(row)
                            .ok_or_else(|| invalid("missing animated procedural morph row"))?,
                    );
                }
            }
            Ok(MorphDelta::Sparse {
                indices: out_indices,
                values: out_values,
            })
        }
        _ => Err(invalid("unsupported animated procedural morph encoding")),
    }
}

#[cfg(test)]
mod tests {
    use baozi_core::{MorphTargetDeltas, TexcoordChannel, TopologyKind};

    use super::*;

    #[test]
    fn splitting_a_normal_seam_duplicates_dense_and_sparse_morph_rows() {
        let positions = [
            [0.0_f32; 3],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let mut primitive = Primitive::new(TopologyKind::Triangles, positions.to_vec().into());
        primitive.indices = Some(vec![0, 1, 2, 0, 2, 3]);
        let up = [0.0, 0.0, 1.0];
        let tilted = [0.0, 0.6, 0.8];
        primitive.normals = Some(TypedAttribute::new(
            AttributeDomain::Corner,
            vec![up, up, up, tilted, up, up],
        ));
        primitive.texcoords = vec![TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0; 2]; 4]),
        )];
        let sparse = |indices, values| MorphDelta::Sparse { indices, values };
        primitive.morph_deltas = vec![
            MorphTargetDeltas::default()
                .with_positions(Some(MorphDelta::Dense(positions.to_vec())))
                .with_normals(Some(sparse(vec![0, 2], vec![tilted, up]))),
        ];
        let mut ledger = ModelLedger::new(&Default::default());
        promote_animated_frames(&mut primitive, &mut ledger, CsgControl::default()).unwrap();
        assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2, 3, 2, 4][..]));
        let normals = primitive.normals.unwrap();
        assert_eq!(normals.domain, AttributeDomain::Vertex);
        assert_eq!(normals.values, [up, up, up, tilted, up]);
        assert_eq!(
            primitive.morph_deltas[0].positions,
            Some(MorphDelta::Dense(
                [0, 1, 2, 0, 3].map(|i| positions[i]).to_vec()
            ))
        );
        assert_eq!(
            primitive.morph_deltas[0].normals,
            Some(sparse(vec![0, 2, 3], vec![tilted, up, tilted]))
        );
    }
}
