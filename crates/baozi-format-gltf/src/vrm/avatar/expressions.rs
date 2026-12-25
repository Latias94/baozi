use std::{
    collections::{BTreeMap, HashMap},
    mem::size_of,
};

use baozi_core::{MaterialId, MetadataMap, MetadataValue, NodeId};
use baozi_import::{ImportError, util::alloc::try_reserve_map};
use serde::Deserialize;

use super::super::{
    Reader, VrmExpression, VrmExpressionOverride, VrmExpressions, VrmMaterialColorBind,
    VrmMaterialColorKind, VrmMorphTargetBind, VrmTextureTransformBind,
    value::{
        PayloadScratch, RawEntries, custom_entries, finite_array, named_entries, remove_keys,
        take_object, unit_f32,
    },
};
use crate::{integer, schema::item};

const VRM1_PRESET_EXPRESSIONS: &[&str] = &[
    "happy",
    "angry",
    "sad",
    "relaxed",
    "surprised",
    "aa",
    "ih",
    "ou",
    "ee",
    "oh",
    "blink",
    "blinkLeft",
    "blinkRight",
    "lookUp",
    "lookDown",
    "lookLeft",
    "lookRight",
    "neutral",
];

#[derive(Deserialize)]
#[serde(rename = "VrmExpressions")]
pub(super) struct RawExpressions {
    #[serde(default, deserialize_with = "named_entries")]
    preset: RawEntries<RawExpression>,
    #[serde(default, deserialize_with = "custom_entries")]
    custom: RawEntries<RawExpression>,
}

impl RawExpressions {
    pub(super) fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmExpressions, ImportError> {
        let mut preset_metadata = take_object(&mut metadata, "preset");
        let mut custom_metadata = take_object(&mut metadata, "custom");
        let mut morph_target_counts = HashMap::new();
        let mut expressions = VrmExpressions::default();
        expressions.preset = convert_group(
            self.preset,
            &mut preset_metadata,
            reader,
            scratch,
            &mut morph_target_counts,
            false,
        )?;
        expressions.custom = convert_group(
            self.custom,
            &mut custom_metadata,
            reader,
            scratch,
            &mut morph_target_counts,
            true,
        )?;
        if !preset_metadata.is_empty() {
            metadata.insert("preset".into(), MetadataValue::Map(preset_metadata));
        }
        scratch.retain_metadata(&metadata, reader.ctx)?;
        expressions.metadata = metadata;
        Ok(expressions)
    }
}

fn convert_group(
    entries: RawEntries<RawExpression>,
    metadata: &mut MetadataMap,
    reader: &Reader<'_, '_>,
    scratch: &mut PayloadScratch,
    morph_target_counts: &mut HashMap<usize, usize>,
    is_custom: bool,
) -> Result<BTreeMap<String, VrmExpression>, ImportError> {
    reader
        .budget
        .charge_arrays(&[(entries.len(), size_of::<(String, VrmExpression)>())])?;
    let mut expressions = BTreeMap::new();
    for (name, raw) in entries.into_rows() {
        reader.ctx.check_cancelled()?;
        let entry_meta = take_object(metadata, &name);
        let target_name = if is_custom && VRM1_PRESET_EXPRESSIONS.contains(&name.as_str()) {
            reader.recover(
                "vrm.expression_custom_reserved_name",
                format!("VRMC_vrm expressions.custom must not use reserved preset name {name:?}"),
            )?;
            let mut suffix = 0usize;
            loop {
                let candidate = if suffix == 0 {
                    format!("{name}_custom")
                } else {
                    format!("{name}_custom_{suffix}")
                };
                if !expressions.contains_key(&candidate)
                    && !VRM1_PRESET_EXPRESSIONS.contains(&candidate.as_str())
                {
                    break candidate;
                }
                suffix += 1;
            }
        } else {
            name
        };
        scratch.retain(&[(target_name.capacity(), 1)])?;
        let expression = raw.convert(entry_meta, reader, scratch, morph_target_counts)?;
        expressions.insert(target_name, expression);
    }
    Ok(expressions)
}

#[derive(Deserialize)]
#[serde(rename = "VrmExpression", rename_all = "camelCase")]
struct RawExpression {
    #[serde(default)]
    morph_target_binds: Option<Vec<RawMorphTargetBind>>,
    #[serde(default)]
    material_color_binds: Option<Vec<RawMaterialColorBind>>,
    #[serde(default)]
    texture_transform_binds: Option<Vec<RawTextureTransformBind>>,
    #[serde(default)]
    is_binary: bool,
    #[serde(default)]
    override_blink: RawExpressionOverride,
    #[serde(default)]
    override_look_at: RawExpressionOverride,
    #[serde(default)]
    override_mouth: RawExpressionOverride,
}

impl RawExpression {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
        morph_target_counts: &mut HashMap<usize, usize>,
    ) -> Result<VrmExpression, ImportError> {
        let morph_binds = reader.check_nonempty_opt(
            self.morph_target_binds,
            "vrm.avatar_empty_array",
            "VRMC_vrm expression morphTargetBinds",
        )?;
        let color_binds = reader.check_nonempty_opt(
            self.material_color_binds,
            "vrm.avatar_empty_array",
            "VRMC_vrm expression materialColorBinds",
        )?;
        let uv_binds = reader.check_nonempty_opt(
            self.texture_transform_binds,
            "vrm.avatar_empty_array",
            "VRMC_vrm expression textureTransformBinds",
        )?;
        let mut expression = VrmExpression::default();
        expression.morph_target_binds = reader.rows(
            morph_binds,
            &mut metadata,
            "morphTargetBinds",
            |raw, metadata| raw.convert(metadata, reader, scratch, morph_target_counts),
        )?;
        expression.material_color_binds = reader.rows(
            color_binds,
            &mut metadata,
            "materialColorBinds",
            |raw, metadata| raw.convert(metadata, reader, scratch),
        )?;
        expression.texture_transform_binds = reader.rows(
            uv_binds,
            &mut metadata,
            "textureTransformBinds",
            |raw, metadata| raw.convert(metadata, reader, scratch),
        )?;
        expression.is_binary = self.is_binary;
        expression.override_blink = self.override_blink.into();
        expression.override_look_at = self.override_look_at.into();
        expression.override_mouth = self.override_mouth.into();
        remove_keys(
            &mut metadata,
            &[
                "isBinary",
                "overrideBlink",
                "overrideLookAt",
                "overrideMouth",
            ],
        );
        scratch.retain_metadata(&metadata, reader.ctx)?;
        expression.metadata = metadata;
        Ok(expression)
    }
}

#[derive(Default, Deserialize)]
#[serde(rename = "VrmExpressionOverride", rename_all = "camelCase")]
enum RawExpressionOverride {
    #[default]
    None,
    Block,
    Blend,
}

impl From<RawExpressionOverride> for VrmExpressionOverride {
    fn from(raw: RawExpressionOverride) -> Self {
        match raw {
            RawExpressionOverride::None => Self::None,
            RawExpressionOverride::Block => Self::Block,
            RawExpressionOverride::Blend => Self::Blend,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmMorphTargetBind")]
struct RawMorphTargetBind {
    #[serde(deserialize_with = "integer::deserialize")]
    node: u32,
    #[serde(deserialize_with = "integer::deserialize")]
    index: u32,
    #[serde(deserialize_with = "unit_f32")]
    weight: f32,
}

impl RawMorphTargetBind {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
        morph_target_counts: &mut HashMap<usize, usize>,
    ) -> Result<VrmMorphTargetBind, ImportError> {
        let source_node = item(&reader.doc.nodes, self.node as usize, "VRM node")?;
        let mesh_index = source_node
            .mesh
            .ok_or_else(|| ImportError::invalid_data("VRM morph target node has no mesh"))?;
        let target_count = if let Some(&count) = morph_target_counts.get(&mesh_index) {
            count
        } else {
            let mesh = item(&reader.doc.meshes, mesh_index, "VRM morph target mesh")?;
            let count = mesh.morph_target_count(reader.ctx)?;
            reader
                .budget
                .charge_arrays(&[(1, size_of::<(usize, usize)>())])?;
            try_reserve_map(morph_target_counts, 1, "VRM morph target counts")?;
            morph_target_counts.insert(mesh_index, count);
            count
        };
        if self.index as usize >= target_count {
            return Err(ImportError::invalid_data(format!(
                "VRM morph target index {} is out of range for node {}",
                self.index, self.node,
            )));
        }
        remove_keys(&mut metadata, &["node", "index", "weight"]);
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut bind = VrmMorphTargetBind::new(NodeId(self.node), self.index, self.weight);
        bind.metadata = metadata;
        Ok(bind)
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmMaterialColorBind", rename_all = "camelCase")]
struct RawMaterialColorBind {
    #[serde(deserialize_with = "integer::deserialize")]
    material: u32,
    #[serde(rename = "type")]
    kind: RawMaterialColorKind,
    #[serde(deserialize_with = "finite_array")]
    target_value: [f32; 4],
}

impl RawMaterialColorBind {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmMaterialColorBind, ImportError> {
        remove_keys(&mut metadata, &["material", "type", "targetValue"]);
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut bind = VrmMaterialColorBind::new(
            MaterialId(self.material),
            self.kind.into(),
            self.target_value,
        );
        bind.metadata = metadata;
        Ok(bind)
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmMaterialColorKind", rename_all = "camelCase")]
enum RawMaterialColorKind {
    Color,
    EmissionColor,
    ShadeColor,
    MatcapColor,
    RimColor,
    OutlineColor,
}

impl From<RawMaterialColorKind> for VrmMaterialColorKind {
    fn from(raw: RawMaterialColorKind) -> Self {
        match raw {
            RawMaterialColorKind::Color => Self::Color,
            RawMaterialColorKind::EmissionColor => Self::EmissionColor,
            RawMaterialColorKind::ShadeColor => Self::ShadeColor,
            RawMaterialColorKind::MatcapColor => Self::MatcapColor,
            RawMaterialColorKind::RimColor => Self::RimColor,
            RawMaterialColorKind::OutlineColor => Self::OutlineColor,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmTextureTransformBind")]
struct RawTextureTransformBind {
    #[serde(deserialize_with = "integer::deserialize")]
    material: u32,
    #[serde(default = "unit_uv_scale", deserialize_with = "finite_array")]
    scale: [f32; 2],
    #[serde(default, deserialize_with = "finite_array")]
    offset: [f32; 2],
}

impl RawTextureTransformBind {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmTextureTransformBind, ImportError> {
        remove_keys(&mut metadata, &["material", "scale", "offset"]);
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut bind =
            VrmTextureTransformBind::new(MaterialId(self.material), self.scale, self.offset);
        bind.metadata = metadata;
        Ok(bind)
    }
}

fn unit_uv_scale() -> [f32; 2] {
    [1.0; 2]
}
