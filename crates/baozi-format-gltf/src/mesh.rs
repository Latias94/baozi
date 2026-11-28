mod draco;

use std::collections::{BTreeMap, HashSet};
use std::mem::size_of;

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, CustomAttribute, CustomAttributeData,
    InfluenceRows, LogicalMesh, MaterialId, MaterialVariantId, MetadataValue, MorphTargetDeltas,
    MorphTargetInfo, Positions, Primitive, TangentAttribute, TangentBasis, TexcoordChannel,
    TexcoordValues, TopologyKind, TypedAttribute,
};
use baozi_import::{
    Diagnostic, ImportContext, ImportError, ImportErrorKind, ImportLimits, ImportMode, try_reserve,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::accessor::{Accessor, AccessorData, Component, Shape};
use crate::budget::{DecodeBudget, decoded_array};
use crate::draco::DracoDecodedPrimitive;
use crate::integer::{self, Integer};
use crate::resources::Resources;
use crate::schema::{Document, Extensions, extension, id, item};

const VERTEX: AttributeDomain = AttributeDomain::Vertex;
const FLOAT_ROUNDING: f64 = 4.0 * f32::EPSILON as f64;
const MAX_MISSING_TEXCOORD_SETS: usize = 256;
type Attributes = BTreeMap<String, Integer<usize>>;
type AttributeSet<'a> = Vec<(u32, &'a str, usize)>;

#[derive(Deserialize)]
pub(crate) struct RawMesh {
    pub name: Option<String>,
    pub weights: Option<Vec<f32>>,
    pub primitives: Vec<RawPrimitive>,
    extensions: Option<Extensions>,
    extras: Option<Box<RawValue>>,
}

#[cfg(feature = "vrm")]
impl RawMesh {
    pub(crate) fn morph_target_count(&self) -> usize {
        self.primitives
            .iter()
            .filter_map(|primitive| primitive.targets.as_ref().map(Vec::len))
            .max()
            .unwrap_or_default()
    }
}

#[derive(Deserialize)]
pub(crate) struct RawPrimitive {
    attributes: Attributes,
    #[serde(default, deserialize_with = "integer::optional")]
    indices: Option<usize>,
    #[serde(default, deserialize_with = "integer::optional")]
    material: Option<usize>,
    #[serde(default, deserialize_with = "integer::optional")]
    mode: Option<u32>,
    targets: Option<Vec<Attributes>>,
    extensions: Option<Extensions>,
    extras: Option<Box<RawValue>>,
}

impl RawPrimitive {
    pub(crate) fn draco_accessor_ids(
        &self,
    ) -> Result<impl Iterator<Item = usize> + '_, ImportError> {
        let compression = extension::<crate::draco::Compression>(
            self.extensions.as_ref(),
            crate::draco::EXTENSION,
        )?;
        Ok(compression.into_iter().flat_map(|definition| {
            self.indices.into_iter().chain(
                definition
                    .attributes
                    .into_keys()
                    .filter_map(|name| self.attributes.get(&name).map(|index| index.0)),
            )
        }))
    }
}

#[derive(Deserialize)]
struct MaterialVariants {
    mappings: Vec<MaterialMapping>,
}

#[derive(Deserialize)]
struct MaterialMapping {
    material: Integer<usize>,
    variants: Vec<Integer<usize>>,
}

pub(crate) fn read_mesh(
    document: &Document,
    resources: &Resources<'_>,
    index: usize,
    variant_count: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<LogicalMesh, ImportError> {
    let budget = resources.budget();
    let raw = item(&document.meshes, index, "mesh")?;
    if raw.primitives.is_empty() {
        return Err(ImportError::invalid_data("glTF mesh has no primitives"));
    }
    let quantized = document
        .extensions_required
        .iter()
        .flatten()
        .any(|name| name == "KHR_mesh_quantization");
    if quantized
        != document
            .extensions_used
            .iter()
            .flatten()
            .any(|name| name == "KHR_mesh_quantization")
    {
        return Err(ImportError::invalid_data(
            "KHR_mesh_quantization must be declared in both extension lists",
        ));
    }

    let mut target_count = 0;
    for primitive in &raw.primitives {
        ctx.check_cancelled()?;
        let vertices = item(
            &document.accessors,
            position(primitive)?,
            "position accessor",
        )?
        .count();
        let indices = match primitive.indices {
            Some(index) => item(&document.accessors, index, "index accessor")?.count(),
            None => 0,
        };
        budget.count_geometry(vertices, indices)?;
        if let Some(targets) = &primitive.targets {
            if targets.is_empty() || (target_count != 0 && targets.len() != target_count) {
                return Err(ImportError::invalid_data(
                    "inconsistent glTF morph target counts",
                ));
            }
            target_count = targets.len();
        }
    }

    let mut mesh = LogicalMesh::default();
    mesh.name = raw.name.clone();
    mesh.metadata = document.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
    if let Some(weights) = &raw.weights
        && (weights.len() != target_count || weights.iter().any(|weight| !weight.is_finite()))
    {
        return Err(ImportError::invalid_data("invalid glTF mesh morph weights"));
    }
    mesh.default_morph_weights = budget.array(target_count, "mesh morph weights")?;
    if let Some(weights) = &raw.weights {
        mesh.default_morph_weights.extend_from_slice(weights);
    } else {
        mesh.default_morph_weights.resize(target_count, 0.0);
    }
    let target_names = match mesh.metadata.get("extras") {
        Some(MetadataValue::Map(extras)) => match extras.get("targetNames") {
            Some(MetadataValue::Array(names)) if names.len() == target_count => names.as_slice(),
            _ => &[],
        },
        _ => &[],
    };
    mesh.morph_targets = budget.array(target_count, "mesh morph targets")?;
    for target in 0..target_count {
        let name = match target_names.get(target) {
            Some(MetadataValue::String(name)) => Some(name.clone()),
            _ => None,
        };
        mesh.morph_targets.push(MorphTargetInfo {
            name,
            ..Default::default()
        });
    }
    mesh.primitives = budget.array(raw.primitives.len(), "mesh primitives")?;
    for raw in &raw.primitives {
        ctx.check_cancelled()?;
        let position = position(raw)?;
        let vertices = document.accessors[position].count();
        let reader = MeshReader {
            document,
            resources,
            vertices,
            quantized,
            variant_count,
            draco: None,
            budget,
        };
        mesh.primitives
            .push(reader.primitive(raw, position, target_count, ctx)?);
    }
    Ok(mesh)
}

fn position(raw: &RawPrimitive) -> Result<usize, ImportError> {
    raw.attributes
        .get("POSITION")
        .map(|index| index.0)
        .ok_or_else(|| ImportError::invalid_data("glTF primitive has no POSITION"))
}

#[derive(Clone, Copy)]
enum Semantic {
    Position,
    Normal,
    Tangent,
    Texcoord,
    Color,
    Joints,
    Weights,
    Custom,
}

impl Semantic {
    fn vertex(name: &str) -> Result<Self, ImportError> {
        match name {
            "POSITION" => Ok(Self::Position),
            "NORMAL" => Ok(Self::Normal),
            "TANGENT" => Ok(Self::Tangent),
            _ if name.starts_with('_') => Ok(Self::Custom),
            _ => match name.split_once('_').map(|(prefix, _)| prefix) {
                Some("TEXCOORD") => Ok(Self::Texcoord),
                Some("COLOR") => Ok(Self::Color),
                Some("JOINTS") => Ok(Self::Joints),
                Some("WEIGHTS") => Ok(Self::Weights),
                _ => Err(ImportError::invalid_data(format!(
                    "unknown glTF vertex attribute {name}"
                ))),
            },
        }
    }

    fn accepts(
        self,
        (shape, component, normalized): (Shape, Component, bool),
        quantized: bool,
        morph: bool,
    ) -> bool {
        use Component::*;
        use Shape::*;
        let shape_ok = match self {
            Self::Position | Self::Normal => shape == Vec3,
            Self::Tangent if morph => shape == Vec3,
            Self::Tangent | Self::Joints | Self::Weights => shape == Vec4,
            Self::Texcoord => shape == Vec2,
            Self::Color => matches!(shape, Vec3 | Vec4),
            Self::Custom => true,
        };
        let float = component == F32 && !normalized;
        let signed = matches!(component, I8 | I16);
        let unsigned = matches!(component, U8 | U16);
        shape_ok
            && match self {
                Self::Position => float || (quantized && (signed || (!morph && unsigned))),
                Self::Normal | Self::Tangent => float || (quantized && signed && normalized),
                Self::Texcoord => {
                    float || (unsigned && normalized) || (quantized && (signed || unsigned))
                }
                Self::Color | Self::Weights => float || (unsigned && normalized),
                Self::Joints => unsigned && !normalized,
                Self::Custom => float || signed || unsigned,
            }
    }
}

fn attribute_sets(attributes: &Attributes) -> Result<[AttributeSet<'_>; 4], ImportError> {
    let mut sets: [AttributeSet<'_>; 4] = Default::default();
    for (name, &Integer(accessor)) in attributes {
        let family = match Semantic::vertex(name)? {
            Semantic::Texcoord => 0,
            Semantic::Color => 1,
            Semantic::Joints => 2,
            Semantic::Weights => 3,
            _ => continue,
        };
        let (_, suffix) = name.split_once('_').unwrap_or_default();
        let set = suffix
            .parse::<u32>()
            .ok()
            .filter(|_| {
                suffix.bytes().all(|byte| byte.is_ascii_digit())
                    && (suffix.len() == 1 || !suffix.starts_with('0'))
            })
            .ok_or_else(|| {
                ImportError::invalid_data(format!("invalid glTF attribute set {name}"))
            })?;
        try_reserve(&mut sets[family], 1, "vertex attribute sets")?;
        sets[family].push((set, name, accessor));
    }
    for family in &mut sets {
        family.sort_unstable_by_key(|&(set, _, _)| set);
    }
    for family in &sets[2..] {
        if family
            .iter()
            .enumerate()
            .any(|(ordinal, &(set, _, _))| ordinal != set as usize)
        {
            return Err(ImportError::invalid_data(
                "glTF vertex attribute sets must be contiguous",
            ));
        }
    }
    if sets[2].len() != sets[3].len() {
        return Err(ImportError::invalid_data(
            "glTF JOINTS and WEIGHTS sets must be paired",
        ));
    }
    Ok(sets)
}

struct MeshReader<'a, 'budget> {
    document: &'a Document,
    resources: &'a Resources<'a>,
    vertices: usize,
    quantized: bool,
    variant_count: usize,
    draco: Option<DracoDecodedPrimitive>,
    budget: &'budget DecodeBudget,
}

impl MeshReader<'_, '_> {
    fn vertex_accessor(
        &self,
        index: usize,
        semantic: Semantic,
        morph: bool,
    ) -> Result<&Accessor, ImportError> {
        let accessor = item(&self.document.accessors, index, "vertex accessor")?;
        if accessor.count() != self.vertices
            || !semantic.accepts(accessor.encoding(), self.quantized, morph)
        {
            return Err(ImportError::invalid_data(format!(
                "vertex accessor {index} has the wrong count or encoding"
            )));
        }
        Ok(accessor)
    }

    fn check_position_bounds(
        index: usize,
        accessor: &Accessor,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if !accessor.has_bounds() {
            let message = format!("POSITION accessor {index} is missing min/max");
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data(message));
            }
            ctx.warn(Diagnostic::warning("gltf-position-bounds", message));
        }
        Ok(())
    }

    fn attribute(
        &self,
        name: Option<&str>,
        index: usize,
        semantic: Semantic,
        ctx: &mut ImportContext<'_>,
    ) -> Result<AccessorData<'_>, ImportError> {
        let morph = name.is_none();
        let accessor = self.vertex_accessor(index, semantic, morph)?;
        if morph && matches!(semantic, Semantic::Position) {
            Self::check_position_bounds(index, accessor, ctx)?;
        }
        if let Some(data) = name.and_then(|name| self.draco.as_ref()?.attributes.get(name)) {
            return AccessorData::from_packed(
                self.document,
                self.resources,
                index,
                &data.bytes,
                ctx,
            );
        }
        AccessorData::open(
            self.document,
            self.resources,
            index,
            self.vertices,
            true,
            ctx,
        )
    }

    fn primitive(
        mut self,
        raw: &RawPrimitive,
        position: usize,
        target_count: usize,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Primitive, ImportError> {
        let topology = self.topology(raw)?;
        let [texcoords, colors, joints, weights] = attribute_sets(&raw.attributes)?;
        let accessor = self.vertex_accessor(position, Semantic::Position, false)?;
        Self::check_position_bounds(position, accessor, ctx)?;
        let material_variants = self.material_variants(raw)?;
        self.draco = self.decode_draco(raw, topology, ctx)?;
        let mut result = Primitive::new(
            topology,
            Positions::F32(
                self.attribute(Some("POSITION"), position, Semantic::Position, ctx)?
                    .floats(ctx, self.budget)?,
            ),
        );
        result.material_variants = material_variants;
        if let Some(material) = raw.material {
            item(&self.document.materials, material, "material")?;
            result.material = Some(MaterialId(id(material)?));
        }
        if let Some(index) = raw.indices {
            result.indices = Some(self.indices(index, ctx)?);
        }
        if let Some(&Integer(index)) = raw.attributes.get("NORMAL") {
            result.normals = Some(TypedAttribute {
                domain: VERTEX,
                values: self.directions("NORMAL", index, Semantic::Normal, ctx)?,
            });
        }
        if let Some(&Integer(index)) = raw.attributes.get("TANGENT") {
            if result.normals.is_none() {
                let message = "glTF TANGENT has no matching NORMAL attribute";
                if ctx.mode() == ImportMode::Strict {
                    return Err(ImportError::invalid_data(message));
                }
                ctx.warn(Diagnostic::warning("gltf-tangent-without-normal", message));
            }
            result.tangents = Some(TangentAttribute {
                domain: VERTEX,
                values: self.directions("TANGENT", index, Semantic::Tangent, ctx)?,
                basis: TangentBasis::SignInW,
            });
        }
        result.texcoords = self.texcoords(texcoords, ctx)?;
        result.colors = self.colors(colors, ctx)?;
        let custom = raw
            .attributes
            .iter()
            .filter(|(name, _)| name.starts_with('_'));
        result.custom_attributes = self
            .budget
            .array(custom.clone().count(), "custom vertex attributes")?;
        for (name, &Integer(index)) in custom {
            result
                .custom_attributes
                .push(self.custom(name, index, ctx)?);
        }
        if !joints.is_empty() {
            result.influences = Some(self.influences(&joints, &weights, ctx)?);
        }
        result.morph_deltas = self.morphs(raw, target_count, ctx)?;
        result.metadata = self
            .document
            .metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
        Ok(result)
    }

    fn material_variants(
        &self,
        raw: &RawPrimitive,
    ) -> Result<Vec<(MaterialVariantId, MaterialId)>, ImportError> {
        let Some(variants) =
            extension::<MaterialVariants>(raw.extensions.as_ref(), crate::variants::NAME)?
        else {
            return Ok(Vec::new());
        };
        if variants.mappings.is_empty() {
            return Err(ImportError::invalid_data(
                "KHR_materials_variants requires at least one primitive mapping",
            ));
        }
        let count = variants
            .mappings
            .iter()
            .try_fold(0usize, |count, mapping| {
                if mapping.variants.is_empty() {
                    return Err(ImportError::invalid_data(
                        "KHR_materials_variants mapping has no variants",
                    ));
                }
                count.checked_add(mapping.variants.len()).ok_or_else(|| {
                    ImportError::invalid_data("glTF primitive variant mapping count overflow")
                })
            })?;
        let mut mappings = self.budget.array(count, "primitive material variants")?;
        let mut seen = HashSet::new();
        let capacity = count.min(self.variant_count);
        seen.try_reserve(capacity)
            .map_err(|_| ImportErrorKind::Allocation {
                resource: "primitive material variant IDs",
                additional: capacity,
            })?;
        for mapping in variants.mappings {
            let material = mapping.material.0;
            item(&self.document.materials, material, "variant material")?;
            let material = MaterialId(id(material)?);
            for Integer(variant) in mapping.variants {
                if variant >= self.variant_count {
                    return Err(ImportError::invalid_data(format!(
                        "material variant index {variant} is out of range"
                    )));
                }
                if !seen.insert(variant) {
                    return Err(ImportError::invalid_data(format!(
                        "duplicate material variant {variant} in primitive mappings"
                    )));
                }
                mappings.push((MaterialVariantId(id(variant)?), material));
            }
        }
        Ok(mappings)
    }

    fn texcoords(
        &self,
        sets: AttributeSet<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<TexcoordChannel>, ImportError> {
        let Some(&(highest, _, _)) = sets.last() else {
            return Ok(Vec::new());
        };
        let slots = (highest as usize)
            .checked_add(1)
            .ok_or_else(|| ImportError::invalid_data("glTF texture coordinate set overflow"))?;
        let missing = slots - sets.len();
        ImportLimits::check_count(
            "glTF missing texture coordinate sets",
            missing,
            MAX_MISSING_TEXCOORD_SETS,
        )?;
        let missing_values = missing.checked_mul(self.vertices).ok_or_else(|| {
            ImportError::invalid_data("glTF missing texture coordinate data size overflow")
        })?;
        self.budget.charge_arrays(&[
            (slots, size_of::<TexcoordChannel>()),
            (missing_values, size_of::<[f32; 2]>()),
        ])?;
        let mut channels = decoded_array(slots, "texture coordinate sets")?;
        for (set, name, index) in sets {
            while channels.len() < set as usize {
                ctx.check_cancelled()?;
                let mut values = decoded_array(self.vertices, "missing texture coordinates")?;
                values.resize(self.vertices, [0.0; 2]);
                channels.push(TexcoordChannel {
                    name: None,
                    domain: VERTEX,
                    values: TexcoordValues::Vec2(values),
                });
            }
            channels.push(TexcoordChannel {
                name: Some(name.to_owned()),
                domain: VERTEX,
                values: TexcoordValues::Vec2(
                    self.attribute(Some(name), index, Semantic::Texcoord, ctx)?
                        .floats(ctx, self.budget)?,
                ),
            });
        }
        Ok(channels)
    }

    fn colors(
        &self,
        sets: AttributeSet<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<ColorChannel>, ImportError> {
        let mut channels = self.budget.array(sets.len(), "color sets")?;
        for (set, name, index) in sets {
            let colors = self.attribute(Some(name), index, Semantic::Color, ctx)?;
            let allow_noise = ctx.mode() == ImportMode::Lenient
                && self.document.accessors[index].encoding().1 == Component::F32;
            let mut values = self.budget.array(self.vertices, "vertex colors")?;
            let mut adjusted = false;
            colors.for_each(ctx, |_, row| {
                let mut color = [
                    row[0] as f32,
                    row[1] as f32,
                    row[2] as f32,
                    row.get(3).copied().unwrap_or(1.0) as f32,
                ];
                if row.iter().any(|value| !(0.0..=1.0).contains(value)) {
                    let allowed = -FLOAT_ROUNDING..=1.0 + FLOAT_ROUNDING;
                    if !allow_noise || row.iter().any(|value| !allowed.contains(value)) {
                        return Err(ImportError::invalid_data(
                            "glTF vertex color is outside [0, 1]",
                        ));
                    }
                    color = color.map(|value| value.clamp(0.0, 1.0));
                    adjusted = true;
                }
                values.push(color);
                Ok(())
            })?;
            if adjusted {
                ctx.warn(Diagnostic::warning(
                    "gltf-color-range",
                    format!("clamped rounded glTF COLOR_{set} values to [0, 1]"),
                ));
            }
            channels.push(ColorChannel {
                name: Some(name.to_owned()),
                domain: VERTEX,
                color_space: ColorInterpretation::LinearColor,
                values,
            });
        }
        Ok(channels)
    }

    fn topology(&self, raw: &RawPrimitive) -> Result<TopologyKind, ImportError> {
        use TopologyKind::*;
        let count = match raw.indices {
            Some(index) => item(&self.document.accessors, index, "index accessor")?.count(),
            None => self.vertices,
        };
        let (topology, valid) = match raw.mode.unwrap_or(4) {
            0 => (Points, true),
            1 => (Lines, count % 2 == 0),
            2 => (LineLoop, count >= 2),
            3 => (LineStrip, count >= 2),
            4 => (Triangles, count % 3 == 0),
            5 => (TriangleStrip, count >= 3),
            6 => (TriangleFan, count >= 3),
            _ => return Err(ImportError::invalid_data("invalid glTF primitive mode")),
        };
        if !valid || count == 0 || self.vertices == 0 {
            return Err(ImportError::invalid_data(
                "glTF primitive has an invalid vertex or index count for its mode",
            ));
        }
        Ok(topology)
    }

    fn index_accessor(&self, index: usize) -> Result<(&Accessor, u32), ImportError> {
        let accessor = item(&self.document.accessors, index, "index accessor")?;
        let (shape, component, normalized) = accessor.encoding();
        let Some(restart) = component
            .unsigned_max()
            .filter(|_| shape == Shape::Scalar && !normalized)
        else {
            return Err(ImportError::invalid_data("invalid glTF index encoding"));
        };
        Ok((accessor, restart))
    }

    fn indices(&self, index: usize, ctx: &mut ImportContext<'_>) -> Result<Vec<u32>, ImportError> {
        let (accessor, restart) = self.index_accessor(index)?;
        let data = match self
            .draco
            .as_ref()
            .and_then(|output| output.indices.as_ref())
        {
            Some(data) => {
                AccessorData::from_packed(self.document, self.resources, index, &data.bytes, ctx)?
            }
            None => AccessorData::open(
                self.document,
                self.resources,
                index,
                accessor.count(),
                false,
                ctx,
            )?,
        };
        let mut indices = self.budget.array(accessor.count(), "primitive indices")?;
        data.for_each(ctx, |_, row| {
            let index = row[0] as u32;
            if index == restart || index as usize >= self.vertices {
                return Err(ImportError::invalid_data(format!(
                    "glTF vertex index {index} is out of range or a restart value"
                )));
            }
            indices.push(index);
            Ok(())
        })?;
        Ok(indices)
    }

    fn directions<const N: usize>(
        &self,
        name: &str,
        index: usize,
        semantic: Semantic,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<[f32; N]>, ImportError> {
        let data = self.attribute(Some(name), index, semantic, ctx)?;
        let component = self.document.accessors[index].encoding().1;
        let tolerance = FLOAT_ROUNDING
            + component
                .normalization_divisor()
                .map_or(0.0, |divisor| 3.0_f64.sqrt() / (2.0 * divisor));
        let strict = ctx.mode() == ImportMode::Strict;
        let mut adjusted = false;
        let mut values = self.budget.array(self.vertices, "vertex directions")?;
        data.for_each(ctx, |_, row| {
            if row.get(3).is_some_and(|&sign| sign != -1.0 && sign != 1.0) {
                return Err(ImportError::invalid_data(
                    "glTF tangent sign must be -1 or 1",
                ));
            }
            let length = row[..3]
                .iter()
                .map(|value| value * value)
                .sum::<f64>()
                .sqrt();
            let error = (length - 1.0).abs();
            let mut value = std::array::from_fn(|lane| row[lane] as f32);
            if length == 0.0 || error > tolerance {
                if strict {
                    return Err(ImportError::invalid_data(format!(
                        "glTF direction accessor {index} has a non-unit direction"
                    )));
                }
                adjusted = true;
                if length > 0.0 {
                    for (axis, lane) in value[..3].iter_mut().zip(row) {
                        *axis = (lane / length) as f32;
                    }
                }
            }
            values.push(value);
            Ok(())
        })?;
        if adjusted {
            ctx.warn(Diagnostic::warning(
                "gltf-direction-length",
                format!("glTF direction accessor {index} contains zero or non-unit directions"),
            ));
        }
        Ok(values)
    }

    fn custom(
        &self,
        name: &str,
        index: usize,
        ctx: &mut ImportContext<'_>,
    ) -> Result<CustomAttribute, ImportError> {
        let data = self.attribute(Some(name), index, Semantic::Custom, ctx)?;
        let (shape, component, normalized) = self.document.accessors[index].encoding();
        let lanes = shape.lanes();
        let count = self
            .vertices
            .checked_mul(lanes)
            .ok_or_else(|| ImportError::invalid_data("custom attribute size overflow"))?;
        let data = match (component, normalized) {
            (Component::F32, _) | (_, true) => {
                CustomAttributeData::F32(flat_values(&data, count, self.budget, ctx, |value| {
                    value as f32
                })?)
            }
            (Component::I8 | Component::I16, false) => {
                CustomAttributeData::I32(flat_values(&data, count, self.budget, ctx, |value| {
                    value as i32
                })?)
            }
            _ => CustomAttributeData::U32(flat_values(&data, count, self.budget, ctx, |value| {
                value as u32
            })?),
        };
        Ok(CustomAttribute {
            name: format!("gltf:{name}"),
            domain: VERTEX,
            data,
            lanes,
        })
    }

    fn morphs(
        &self,
        raw: &RawPrimitive,
        count: usize,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<MorphTargetDeltas>, ImportError> {
        let mut targets = self.budget.array(count, "primitive morph targets")?;
        for target in raw.targets.iter().flatten() {
            let mut deltas = MorphTargetDeltas::default();
            for (name, &Integer(index)) in target {
                let (semantic, out) = match name.as_str() {
                    "POSITION" => (Semantic::Position, &mut deltas.positions),
                    "NORMAL" => (Semantic::Normal, &mut deltas.normals),
                    "TANGENT" => (Semantic::Tangent, &mut deltas.tangents),
                    _ if name.starts_with('_') && ctx.mode() == ImportMode::Lenient => {
                        ctx.warn(Diagnostic::warning(
                            "gltf-morph-custom",
                            format!("ignored custom glTF morph semantic {name}"),
                        ));
                        continue;
                    }
                    _ => {
                        return Err(ImportError::invalid_data(format!(
                            "unsupported glTF morph semantic {name}"
                        )));
                    }
                };
                if !raw.attributes.contains_key(name) {
                    return Err(ImportError::invalid_data(format!(
                        "glTF morph semantic {name} has no base attribute"
                    )));
                }
                *out = Some(
                    self.attribute(None, index, semantic, ctx)?
                        .morph_delta(ctx, self.budget)?,
                );
            }
            targets.push(deltas);
        }
        targets.resize_with(count, MorphTargetDeltas::default);
        Ok(targets)
    }

    fn influences(
        &self,
        joint_sets: &AttributeSet<'_>,
        weight_sets: &AttributeSet<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<InfluenceRows, ImportError> {
        let row_width = joint_sets
            .len()
            .checked_mul(4)
            .ok_or_else(|| ImportError::invalid_data("influence row size overflow"))?;
        let count = self
            .vertices
            .checked_mul(row_width)
            .filter(|&count| u32::try_from(count).is_ok())
            .ok_or_else(|| ImportError::invalid_data("influence cells exceed CSR capacity"))?;
        let mut sets = Vec::new();
        try_reserve(&mut sets, joint_sets.len(), "influence sets")?;
        let mut tolerance = FLOAT_ROUNDING;
        for (&(_, joint_name, joint), &(_, weight_name, weight)) in
            joint_sets.iter().zip(weight_sets)
        {
            let joints = self.attribute(Some(joint_name), joint, Semantic::Joints, ctx)?;
            let weights = self.attribute(Some(weight_name), weight, Semantic::Weights, ctx)?;
            let component = self.document.accessors[weight].encoding().1;
            tolerance += component
                .normalization_divisor()
                .map_or(0.0, |divisor| 2.0 / divisor);
            sets.push((joints, weights));
        }
        let offset_count = self
            .vertices
            .checked_add(1)
            .ok_or_else(|| ImportError::invalid_data("influence offset count overflow"))?;
        self.budget.charge_arrays(&[
            (count, size_of::<u32>()),
            (count, size_of::<f32>()),
            (offset_count, size_of::<u32>()),
        ])?;
        let mut joints = decoded_array(count, "skin joints")?;
        let mut weights = decoded_array(count, "skin weights")?;
        let mut offsets = decoded_array(offset_count, "skin row offsets")?;
        joints.resize(count, 0);
        weights.resize(count, 0.0);
        for (set, (joint_data, weight_data)) in sets.iter().enumerate() {
            let start = set * 4;
            joint_data.for_each(ctx, |row, lanes| {
                let cell = row * row_width + start;
                for (joint, &lane) in joints[cell..cell + 4].iter_mut().zip(lanes) {
                    *joint = lane as u32;
                }
                Ok(())
            })?;
            weight_data.for_each(ctx, |row, lanes| {
                let cell = row * row_width + start;
                for (weight, &lane) in weights[cell..cell + 4].iter_mut().zip(lanes) {
                    *weight = lane as f32;
                }
                Ok(())
            })?;
        }
        let mut seen = HashSet::new();
        let unique_capacity = row_width.min(usize::from(u16::MAX) + 1);
        seen.try_reserve(unique_capacity)
            .map_err(|_| ImportErrorKind::Allocation {
                resource: "active skin joints",
                additional: unique_capacity,
            })?;
        let strict = ctx.mode() == ImportMode::Strict;
        let mut corrected = 0;
        offsets.push(0);
        for (row, (joints, weights)) in joints
            .chunks_exact_mut(row_width)
            .zip(weights.chunks_exact_mut(row_width))
            .enumerate()
        {
            if row % 4096 == 0 {
                ctx.check_cancelled()?;
            }
            seen.clear();
            let mut sum = 0.0;
            for (joint, &weight) in joints.iter_mut().zip(weights.iter()) {
                if !(0.0..=1.0).contains(&weight) || (weight > 0.0 && !seen.insert(*joint)) {
                    return Err(ImportError::invalid_data(
                        "invalid glTF skin weight or duplicate active joint",
                    ));
                }
                if weight == 0.0 {
                    *joint = 0;
                }
                sum += f64::from(weight);
            }
            let error = (sum - 1.0).abs();
            if sum == 0.0 || (strict && error > tolerance) {
                return Err(ImportError::invalid_data(format!(
                    "glTF skin weights at vertex {row} do not sum to one"
                )));
            }
            if error > FLOAT_ROUNDING {
                for weight in weights {
                    *weight = (f64::from(*weight) / sum) as f32;
                }
                corrected += 1;
            }
            offsets.push(((row + 1) * row_width) as u32);
        }
        if !strict && corrected != 0 {
            ctx.warn(Diagnostic::warning(
                "gltf-skin-weight-rounding",
                format!("normalized glTF skin weights on {corrected} vertices"),
            ));
        }
        Ok(InfluenceRows {
            offsets,
            joints,
            weights,
        })
    }
}

fn flat_values<T>(
    data: &AccessorData<'_>,
    count: usize,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
    convert: impl Fn(f64) -> T,
) -> Result<Vec<T>, ImportError> {
    let mut values = budget.array(count, "custom attribute values")?;
    data.for_each(ctx, |_, row| {
        values.extend(row.iter().copied().map(&convert));
        Ok(())
    })?;
    Ok(values)
}
