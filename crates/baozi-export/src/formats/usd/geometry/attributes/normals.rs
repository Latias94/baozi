use std::ops::Range;

use baozi_core::{AttributeDomain, LogicalMesh, Primitive, Scene, TopologyKind, TypedAttribute};
use baozi_postprocess::{GenerateNormals, PassContext, PostProcessPass as _};

use crate::{ExportContext, ExportError};

use super::{Part, Prim, Value, append, attribute, attribute_vec, checkpoint, layout};

pub(super) fn write(
    prim: &mut Prim,
    parts: &[Part<'_>],
    points: &[[f32; 3]],
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut generated = Vec::new();
    let domain = if parts.iter().any(|part| part.primitive.normals.is_some()) {
        layout(
            parts,
            "normals",
            |part| part.normals.as_ref().map(|normal| normal.domain),
            true,
            ctx,
        )?
    } else {
        for (index, part) in parts.iter().enumerate() {
            ctx.check_cancelled()?;
            if let Some(normal) = smooth_normals(part, points, ctx)? {
                generated.push((index, normal));
            }
        }
        (!generated.is_empty()).then_some(AttributeDomain::Corner)
    };
    let Some(domain) = domain else {
        return Ok(());
    };
    let fallback = if domain == AttributeDomain::Vertex {
        AttributeDomain::Vertex
    } else {
        AttributeDomain::Face
    };
    let mut generated = generated.into_iter().peekable();
    let mut values = attribute_vec(parts, domain);
    for (index, part) in parts.iter().enumerate() {
        let generated = generated.next_if(|(row, _)| *row == index);
        let primitive = part.primitive;
        let normal = primitive
            .normals
            .as_ref()
            .or(generated.as_ref().map(|(_, normal)| normal));
        append(
            primitive,
            domain,
            normal.map_or(fallback, |normal| normal.domain),
            |row, corners| match normal {
                Some(normal) => Ok(normal.values[row]),
                None if corners.is_empty() => Ok([0.0; 3]),
                None => geometric_normal(part, points, corners, ctx),
            },
            |value| values.push(value),
            ctx,
        )?;
    }
    attribute(prim, "normals", "normal3f[]", Value::Vec3s(values), domain);
    Ok(())
}

fn smooth_normals(
    part: &Part<'_>,
    points: &[[f32; 3]],
    ctx: &ExportContext<'_>,
) -> Result<Option<TypedAttribute<[f32; 3]>>, ExportError> {
    let primitive = part.primitive;
    let Some(indices) = &primitive.indices else {
        return Ok(None);
    };
    if primitive.topology != TopologyKind::Triangles
        || part.faces.len() < 2
        || primitive.smoothing_groups.is_some()
        || primitive
            .morph_deltas
            .iter()
            .any(|target| target.normals.is_some())
    {
        return Ok(None);
    }

    // Run the render preparation normal pass on the geometry it needs, in USD winding.
    let mut source = Primitive::new(TopologyKind::Triangles, primitive.positions.clone());
    source.indices = Some(indices.clone());
    let mut scratch = Scene::new();
    let mesh = scratch.add_mesh(LogicalMesh::new(vec![source]));
    let mut passes = PassContext::new(Some(ctx.cancellation().as_atomic()));
    let result = GenerateNormals::default().run(&mut scratch, &mut passes);
    ctx.check_cancelled()?;
    result.map_err(|error| ExportError::invalid_data(error.to_string()))?;
    let Some(normal) = scratch[mesh].primitives[0].normals.take() else {
        return Ok(None);
    };

    // Keep the implicit USD normals when they already express the rendered surface.
    for (face, samples) in normal.values.as_chunks::<3>().0.iter().enumerate() {
        let start = face * 3;
        let flat = geometric_normal(part, points, start..start + 3, ctx)?;
        if flat != [0.0; 3] && samples.iter().any(|&sample| sample != flat) {
            return Ok(Some(normal));
        }
    }
    Ok(None)
}

fn geometric_normal(
    part: &Part<'_>,
    points: &[[f32; 3]],
    corners: Range<usize>,
    ctx: &ExportContext<'_>,
) -> Result<[f32; 3], ExportError> {
    let point =
        |corner| points[part.point_start + part.primitive.vertex_index(corner)].map(f64::from);
    let [origin_x, origin_y, origin_z] = point(corners.start);
    let mut previous = [0.0; 3];
    let mut normal = [0.0; 3];
    for (row, corner) in corners.enumerate() {
        checkpoint(row, ctx)?;
        let [x, y, z] = point(corner);
        let [current_x, current_y, current_z] = [x - origin_x, y - origin_y, z - origin_z];
        let [previous_x, previous_y, previous_z] = previous;
        normal[0] += previous_y * current_z - previous_z * current_y;
        normal[1] += previous_z * current_x - previous_x * current_z;
        normal[2] += previous_x * current_y - previous_y * current_x;
        previous = [current_x, current_y, current_z];
    }
    let length = normal.iter().map(|value| value * value).sum::<f64>().sqrt();
    Ok(if length > 0.0 {
        normal.map(|value| (value / length) as f32)
    } else {
        [0.0; 3]
    })
}

#[cfg(test)]
mod tests {
    use baozi_core::{LogicalMesh, Primitive, TopologyKind};

    use crate::formats::usd::{
        geometry,
        layer::{Layer, PropertyValue, Value},
    };
    use crate::{ExportContext, ExportMode, ExportOptions};

    #[test]
    fn smooth_normals_respect_creases_and_preserve_flat_parts() {
        let flat = Primitive::new(
            TopologyKind::Triangles,
            vec![[2.0_f32, 0.0, 0.0], [3.0, 0.0, 0.0], [2.0, 1.0, 0.0]].into(),
        );
        let mut fold = Primitive::new(
            TopologyKind::Triangles,
            vec![
                [0.0_f32, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 1.0],
                [0.0, 0.0, -1.0],
            ]
            .into(),
        );
        let options = ExportOptions::new().with_mode(ExportMode::Strict);
        let mut ctx = ExportContext::new("fold.usda", &options, false);
        for (indices, smooth) in [
            (vec![0, 1, 2, 1, 0, 4], false),
            (vec![0, 1, 2, 1, 0, 3, 1, 0, 4], true),
        ] {
            fold.indices = Some(indices);
            let mut layer = Layer::default();
            let prim = layer.add_prim(None, "Mesh", "Mesh");
            let mesh = LogicalMesh::new(vec![flat.clone(), fold.clone()]);
            geometry::write(&mut layer, prim, &mesh, &[], false, &mut ctx).unwrap();
            let normals = layer.prims[prim]
                .properties
                .iter()
                .find(|property| property.name == "normals");
            if !smooth {
                assert!(normals.is_none());
                continue;
            }
            let PropertyValue::Attribute {
                default: Some(Value::Vec3s(values)),
                ..
            } = &normals.unwrap().value
            else {
                panic!("expected explicit corner normals");
            };
            let up = [0.0, 0.0, 1.0];
            let across_fold = [0.0, 1.0 / 5.0_f32.sqrt(), 2.0 / 5.0_f32.sqrt()];
            let slope = [
                0.0,
                std::f32::consts::FRAC_1_SQRT_2,
                std::f32::consts::FRAC_1_SQRT_2,
            ];
            let hard = [0.0, -1.0, 0.0];
            let expected = [
                up,
                up,
                up,
                across_fold,
                across_fold,
                up,
                across_fold,
                across_fold,
                slope,
                hard,
                hard,
                hard,
            ];
            assert_eq!(values.len(), expected.len());
            for (actual, expected) in values.iter().flatten().zip(expected.into_iter().flatten()) {
                assert!((actual - expected).abs() <= f32::EPSILON);
            }
        }
    }
}
