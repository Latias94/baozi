use std::collections::HashMap;

use baozi_core::{MaterialId, NodeId};
use baozi_import::{ImportContext, ImportError};
use serde::Deserialize;

use super::{report_corruption, report_warning, sentinel_index};
use crate::schema::{Document, id};
use crate::vrm::{
    VrmExpression, VrmExpressions, VrmMaterialColorBind, VrmMaterialColorKind, VrmMorphTargetBind,
    VrmTextureTransformBind,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RawV0BlendShapeMaster {
    blend_shape_groups: Option<Vec<RawV0BlendShapeGroup>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0BlendShapeGroup {
    name: Option<String>,
    preset_name: Option<String>,
    binds: Option<Vec<RawV0BlendShapeBind>>,
    material_values: Option<Vec<RawV0MaterialValueBind>>,
    is_binary: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0BlendShapeBind {
    #[serde(default, deserialize_with = "sentinel_index")]
    mesh: Option<usize>,
    #[serde(default, deserialize_with = "sentinel_index")]
    index: Option<usize>,
    weight: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0MaterialValueBind {
    material_name: Option<String>,
    property_name: Option<String>,
    target_value: Option<Vec<f32>>,
}

pub(super) fn convert_expressions(
    raw: RawV0BlendShapeMaster,
    doc: &Document,
    mesh_nodes: &HashMap<usize, Vec<usize>>,
    material_names: &HashMap<&str, Vec<usize>>,
    ctx: &mut ImportContext<'_>,
) -> Result<VrmExpressions, ImportError> {
    let mut expressions = VrmExpressions::default();
    for group in raw.blend_shape_groups.unwrap_or_default() {
        ctx.check_cancelled()?;
        let mut expr = VrmExpression::default();
        expr.is_binary = group.is_binary.unwrap_or(false);
        for bind in group.binds.unwrap_or_default() {
            let (Some(mesh_index), Some(target_index)) = (bind.mesh, bind.index) else {
                continue;
            };
            let Some(mesh) = doc.meshes.get(mesh_index) else {
                report_corruption(
                    ctx,
                    format!("VRM blendShape bind mesh {mesh_index} is out of range"),
                )?;
                continue;
            };
            let target_count = mesh.morph_target_count(ctx)?;
            if target_index >= target_count {
                report_corruption(
                    ctx,
                    format!(
                        "VRM blendShape bind morph target {target_index} exceeds mesh {mesh_index} target count {target_count}"
                    ),
                )?;
                continue;
            }
            let raw_weight = bind.weight.unwrap_or(100.0);
            if !raw_weight.is_finite() {
                report_corruption(
                    ctx,
                    format!("VRM blendShape bind weight {raw_weight} must be in [0, 100]"),
                )?;
                continue;
            }
            if !(0.0..=100.0).contains(&raw_weight) {
                report_warning(
                    ctx,
                    format!("VRM blendShape bind weight {raw_weight} must be in [0, 100]"),
                )?;
            }
            let weight = (raw_weight / 100.0).clamp(0.0, 1.0) as f32;
            if let Some(nodes_for_mesh) = mesh_nodes.get(&mesh_index) {
                for &node_index in nodes_for_mesh {
                    expr.morph_target_binds.push(VrmMorphTargetBind::new(
                        NodeId(id(node_index)?),
                        id(target_index)?,
                        weight,
                    ));
                }
            }
        }
        for mat_bind in group.material_values.unwrap_or_default() {
            let (Some(mat_name), Some(prop), Some(values)) = (
                mat_bind.material_name.as_deref(),
                mat_bind.property_name.as_deref(),
                mat_bind.target_value,
            ) else {
                continue;
            };
            if !values.iter().all(|v| v.is_finite()) {
                report_corruption(
                    ctx,
                    format!("VRM blendShape materialValue {prop:?} has non-finite values"),
                )?;
                continue;
            }
            let Some(mat_indices) = material_names.get(mat_name) else {
                continue;
            };
            if prop == "_MainTex_ST" {
                if values.len() >= 4 {
                    let [sx, sy, ox, oy] = [values[0], values[1], values[2], values[3]];
                    let offset = [ox, 1.0 - oy - sy];
                    if offset.iter().all(|v| v.is_finite()) {
                        for &mat_index in mat_indices {
                            expr.texture_transform_binds
                                .push(VrmTextureTransformBind::new(
                                    MaterialId(id(mat_index)?),
                                    [sx, sy],
                                    offset,
                                ));
                        }
                    }
                }
            } else if let Some(kind) = map_v0_material_color_prop(prop)
                && values.len() >= 3
            {
                let rgba = [
                    values[0],
                    values[1],
                    values[2],
                    values.get(3).copied().unwrap_or(1.0),
                ];
                for &mat_index in mat_indices {
                    expr.material_color_binds.push(VrmMaterialColorBind::new(
                        MaterialId(id(mat_index)?),
                        kind,
                        rgba,
                    ));
                }
            }
        }
        if let Some(preset) = group.preset_name.as_deref().and_then(map_v0_preset_name) {
            expressions.preset.insert(preset.into(), expr);
        } else {
            let key = group
                .name
                .filter(|s| !s.is_empty())
                .or(group.preset_name.filter(|s| !s.is_empty()));
            if let Some(key) = key {
                expressions.custom.insert(key, expr);
            }
        }
    }
    Ok(expressions)
}

fn map_v0_preset_name(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "a" => Some("aa"),
        "i" => Some("ih"),
        "u" => Some("ou"),
        "e" => Some("ee"),
        "o" => Some("oh"),
        "joy" => Some("happy"),
        "sorrow" => Some("sad"),
        "fun" => Some("relaxed"),
        "angry" => Some("angry"),
        "blink" => Some("blink"),
        "blink_l" => Some("blinkLeft"),
        "blink_r" => Some("blinkRight"),
        "lookup" => Some("lookUp"),
        "lookdown" => Some("lookDown"),
        "lookleft" => Some("lookLeft"),
        "lookright" => Some("lookRight"),
        "neutral" => Some("neutral"),
        _ => None,
    }
}

fn map_v0_material_color_prop(prop: &str) -> Option<VrmMaterialColorKind> {
    match prop {
        "_Color" => Some(VrmMaterialColorKind::Color),
        "_EmissionColor" => Some(VrmMaterialColorKind::EmissionColor),
        "_ShadeColor" => Some(VrmMaterialColorKind::ShadeColor),
        "_MatCapColor" => Some(VrmMaterialColorKind::MatcapColor),
        "_RimColor" => Some(VrmMaterialColorKind::RimColor),
        "_OutlineColor" => Some(VrmMaterialColorKind::OutlineColor),
        _ => None,
    }
}
