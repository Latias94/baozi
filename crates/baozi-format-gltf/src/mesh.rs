//! Decode glTF primitives in their authored topology and vertex order.
//! Accessor counts establish the geometry budget and mesh-wide morph slots
//! before either the serial or parallel path reads vertex data.

mod attributes;
mod draco;
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
mod parallel;

use std::collections::{BTreeMap, HashSet};
use std::mem::size_of;
use std::sync::Arc;

use baozi_core::{
    AttributeDomain, InfluenceRows, LogicalMesh, MaterialId, MaterialVariantId, MetadataValue,
    MorphTargetDeltas, MorphTargetInfo, Positions, Primitive, TangentAttribute, TangentBasis,
    TopologyKind, TypedAttribute,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::{
    Diagnostic, DiagnosticSubject, ImportContext, ImportError, ImportErrorKind, ImportMode,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::accessor::{Accessor, AccessorData, Shape};
use crate::budget::{DecodeBudget, decoded_array};
use crate::draco::{DracoDecodedPrimitive, DracoDecoder};
use crate::integer::{self, Integer};
use crate::options::{GltfOptions, GltfSkinWeightSumPolicy, GltfTangentsWithoutNormals};
use crate::resources::{Buffers, DecodeContext, Resources};
use crate::schema::{Document, Extensions, extension, id, item};

use attributes::{Semantic, attribute_sets};

const VERTEX: AttributeDomain = AttributeDomain::Vertex;
const FLOAT_ROUNDING: f64 = 4.0 * f32::EPSILON as f64;
type Attributes = BTreeMap<String, Integer<usize>>;
type AttributeSet<'a> = Vec<(u32, &'a str, usize)>;

#[derive(Deserialize)]
pub(crate) struct RawMesh {
    pub name: Option<String>,
    pub weights: Option<Vec<f32>>,
    pub primitives: Vec<RawPrimitive>,
    pub(crate) extensions: Option<Extensions>,
    extras: Option<Box<RawValue>>,
}

#[cfg(feature = "vrm")]
impl RawMesh {
    pub(crate) fn morph_target_count(&self, ctx: &ImportContext<'_>) -> Result<usize, ImportError> {
        let mut count = 0;
        for primitive in &self.primitives {
            ctx.check_cancelled()?;
            if let Some(targets) = &primitive.targets {
                count = count.max(targets.len());
            }
        }
        Ok(count)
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
    node: usize,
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

    // Primitives that author targets must agree on their count. Primitives
    // without targets still share the logical mesh's weight indices.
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
    mesh.source_index = crate::provenance::index(index)?;
    mesh.metadata = document.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
    if let Some(packet) = document.xmp.resolve_at(
        raw.extensions.as_ref(),
        format_args!(" on mesh {index}"),
        &mut ctx.for_subject(DiagnosticSubject::Node { node }),
    )? {
        mesh.metadata.insert(crate::xmp::NAME.into(), packet);
    }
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
        mesh.morph_targets
            .push(MorphTargetInfo::default().with_name(name));
    }
    mesh.primitives = budget.array(raw.primitives.len(), "mesh primitives")?;
    let options = ctx.option::<GltfOptions>();
    let decoder = MeshDecode {
        index,
        document,
        buffers: &resources.buffers,
        quantized,
        variant_count,
        target_count,
        tangents_without_normals: options
            .map(|options| options.tangents_without_normals)
            .unwrap_or_default(),
        draco: document.draco_decoder.clone(),
    };
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    if let Some(pool) = ctx.thread_pool()
        && pool.current_num_threads() > 1
        && raw.primitives.len() > 1
    {
        parallel::read(
            &decoder,
            &raw.primitives,
            &mut mesh.primitives,
            budget,
            ctx,
            pool,
        )?;
        return Ok(mesh);
    }
    for (index, primitive) in raw.primitives.iter().enumerate() {
        mesh.primitives
            .push(decoder.primitive(primitive, index, budget, ctx)?);
    }
    Ok(mesh)
}

fn position(raw: &RawPrimitive) -> Result<usize, ImportError> {
    raw.attributes
        .get("POSITION")
        .map(|index| index.0)
        .ok_or_else(|| ImportError::invalid_data("glTF primitive has no POSITION"))
}

struct MeshDecode<'a> {
    index: usize,
    document: &'a Document,
    buffers: &'a Buffers<'a>,
    quantized: bool,
    variant_count: usize,
    target_count: usize,
    tangents_without_normals: GltfTangentsWithoutNormals,
    draco: Option<Arc<dyn DracoDecoder>>,
}

impl MeshDecode<'_> {
    fn primitive(
        &self,
        raw: &RawPrimitive,
        primitive: usize,
        budget: &DecodeBudget,
        ctx: &mut impl DecodeContext,
    ) -> Result<Primitive, ImportError> {
        ctx.check_cancelled()?;
        let position = position(raw)?;
        let reader = MeshReader {
            document: self.document,
            buffers: self.buffers,
            vertices: self.document.accessors[position].count(),
            quantized: self.quantized,
            variant_count: self.variant_count,
            ignore_tangents: self.tangents_without_normals == GltfTangentsWithoutNormals::Ignore
                && !raw.attributes.contains_key("NORMAL"),
            draco_decoder: self.draco.as_deref(),
            draco: None,
            budget,
        };
        let subject = DiagnosticSubject::Primitive {
            mesh: self.index,
            primitive,
        };
        reader.primitive(
            raw,
            position,
            self.target_count,
            &mut ctx.for_subject(subject),
        )
    }
}

struct MeshReader<'a, 'budget> {
    document: &'a Document,
    buffers: &'a Buffers<'a>,
    vertices: usize,
    quantized: bool,
    variant_count: usize,
    ignore_tangents: bool,
    draco_decoder: Option<&'a dyn DracoDecoder>,
    draco: Option<DracoDecodedPrimitive>,
    budget: &'budget DecodeBudget,
}

impl MeshReader<'_, '_> {
    fn primitive(
        mut self,
        raw: &RawPrimitive,
        position: usize,
        target_count: usize,
        ctx: &mut impl DecodeContext,
    ) -> Result<Primitive, ImportError> {
        let topology = self.topology(raw)?;
        let [texcoords, colors, joints, weights] = attribute_sets(&raw.attributes)?;
        let accessor = self.vertex_accessor(position, Semantic::Position, false)?;
        Self::check_position_bounds(position, accessor, ctx)?;
        let material_variants = self.material_variants(raw)?;
        // Without a decoder, optional Draco can fall back only if the core
        // accessors can supply the data independently of the compressed view.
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
            if self.ignore_tangents {
                self.vertex_accessor(index, Semantic::Tangent, false)?;
                if self
                    .draco
                    .as_ref()
                    .is_none_or(|decoded| !decoded.attributes.contains_key("TANGENT"))
                {
                    AccessorData::validate_layout(self.document, index, true)?;
                }
            } else {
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

    fn topology(&self, raw: &RawPrimitive) -> Result<TopologyKind, ImportError> {
        use TopologyKind::*;
        // Mode arity applies to the draw stream, so indexed primitives use
        // index count here even if some vertices are never referenced.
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

    fn indices(&self, index: usize, ctx: &mut impl DecodeContext) -> Result<Vec<u32>, ImportError> {
        let (accessor, restart) = self.index_accessor(index)?;
        let data = match self
            .draco
            .as_ref()
            .and_then(|output| output.indices.as_ref())
        {
            Some(data) => AccessorData::from_packed(self.buffers, index, &data.bytes, ctx)?,
            None => AccessorData::open(self.buffers, index, accessor.count(), false, ctx)?,
        };
        let mut indices = self.budget.array(accessor.count(), "primitive indices")?;
        data.for_each(ctx, |_, row| {
            let index = row[0] as u32;
            // The component's all-ones value is reserved for primitive restart
            // even if it would otherwise fall within the vertex range.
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

    fn morphs(
        &self,
        raw: &RawPrimitive,
        count: usize,
        ctx: &mut impl DecodeContext,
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
                if self.ignore_tangents && matches!(semantic, Semantic::Tangent) {
                    self.vertex_accessor(index, semantic, true)?;
                    AccessorData::validate_layout(self.document, index, true)?;
                    continue;
                }
                *out = Some(
                    self.attribute(None, index, semantic, ctx)?
                        .morph_delta(ctx, self.budget)?,
                );
            }
            targets.push(deltas);
        }
        // Empty deltas keep every primitive aligned with the mesh's weight tracks.
        targets.resize_with(count, MorphTargetDeltas::default);
        Ok(targets)
    }

    fn influences(
        &self,
        joint_sets: &AttributeSet<'_>,
        weight_sets: &AttributeSet<'_>,
        ctx: &mut impl DecodeContext,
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
        let mut encoding_tolerance = FLOAT_ROUNDING;
        for (&(_, joint_name, joint), &(_, weight_name, weight)) in
            joint_sets.iter().zip(weight_sets)
        {
            let joints = self.attribute(Some(joint_name), joint, Semantic::Joints, ctx)?;
            let weights = self.attribute(Some(weight_name), weight, Semantic::Weights, ctx)?;
            let divisor = self.document.accessors[weight]
                .encoding()
                .1
                .normalization_divisor();
            // Four independently rounded lanes can bias the sum by two
            // quantization steps, and that error bound accumulates across sets.
            encoding_tolerance += divisor.map_or(0.0, |divisor| 2.0 / divisor);
            sets.push((joints, weights, divisor));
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
        for (set, (joint_data, weight_data, _)) in sets.iter().enumerate() {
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
        use GltfSkinWeightSumPolicy::{EncodingAware, Fixed, KhronosValidator};
        let policy = if strict {
            ctx.strict_tolerances().skin_weight_sum
        } else {
            EncodingAware
        };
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
            let (check_sum, tolerance) = match policy {
                EncodingAware => (sum, encoding_tolerance),
                Fixed(tolerance) => (sum, tolerance),
                KhronosValidator => (
                    validator_weight_sum(weights, sets.iter().map(|(_, _, divisor)| *divisor)),
                    2e-7 * seen.len() as f64,
                ),
            };
            let error = (check_sum - 1.0).abs();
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
        if corrected != 0 && (!strict || policy != EncodingAware) {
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

fn validator_weight_sum(
    weights: &[f32],
    divisors: impl Iterator<Item = Option<f64>> + Clone,
) -> f64 {
    let (sets, _) = weights.as_chunks::<4>();
    let mut sum = 0.0;
    for lane in 0..4 {
        for (set, divisor) in sets.iter().zip(divisors.clone()) {
            let weight = f64::from(set[lane]);
            // U8 and U16 codes round-trip through the stored weights. Reconstruct the
            // normalized double before addition, then narrow the running total to F32.
            let weight = divisor.map_or(weight, |divisor| {
                (weight * divisor).round() * divisor.recip()
            });
            sum = f64::from((sum + weight) as f32);
        }
    }
    sum
}
