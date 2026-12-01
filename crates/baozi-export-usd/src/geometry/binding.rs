use std::collections::BTreeMap;
use std::ops::Range;

use baozi_export::{ExportContext, ExportError};

use super::super::layer::{Layer, Value};
use super::{Part, checkpoint, index};

const BINDING_API: &str = "MaterialBindingAPI";

pub(super) fn write(
    layer: &mut Layer,
    mesh: usize,
    parts: &[Part<'_>],
    paths: &[String],
    face_count: usize,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut bindings: BTreeMap<usize, Vec<Range<usize>>> = BTreeMap::new();
    let mut bound_faces = 0;
    for (row, part) in parts.iter().enumerate() {
        checkpoint(row, ctx)?;
        let Some(material) = part.primitive.material else {
            continue;
        };
        let material_index = material.index();
        if paths.get(material_index).is_none_or(String::is_empty) {
            ctx.warn_loss(
                "usd.material_binding",
                format!("mesh material {} has no projected OpenUSD path", material.0),
            )?;
            continue;
        }
        if part.faces.is_empty() {
            ctx.warn_loss(
                "usd.material_binding",
                "an OpenUSD face binding cannot address a primitive without faces",
            )?;
            continue;
        }
        bound_faces += part.faces.len();
        bindings
            .entry(material_index)
            .or_default()
            .push(part.faces.clone());
    }

    let Some((&first, _)) = bindings.first_key_value() else {
        return Ok(());
    };
    let mesh_prim = &mut layer.prims[mesh];
    mesh_prim.apply_schema(BINDING_API);
    if bindings.len() == 1 && bound_faces == face_count {
        mesh_prim.relationship("material:binding", vec![paths[first].clone()]);
        return Ok(());
    }
    let family_type = if bound_faces == face_count {
        "partition"
    } else {
        "nonOverlapping"
    };
    mesh_prim.uniform(
        "subsetFamily:materialBind:familyType",
        "token",
        Value::Token(family_type.into()),
    );
    for (material, ranges) in bindings {
        ctx.check_cancelled()?;
        let mut faces = Vec::new();
        for face in ranges.into_iter().flatten() {
            checkpoint(faces.len(), ctx)?;
            faces.push(index(face)?);
        }
        let subset = layer.add_prim(
            Some(mesh),
            format!("MaterialSubset_{material}"),
            "GeomSubset",
        );
        let subset = &mut layer.prims[subset];
        subset.apply_schema(BINDING_API);
        subset.uniform("elementType", "token", Value::Token("face".into()));
        subset.uniform("familyName", "token", Value::Token("materialBind".into()));
        subset.attribute("indices", "int[]", Value::Ints(faces));
        subset.relationship("material:binding", vec![paths[material].clone()]);
    }
    Ok(())
}
