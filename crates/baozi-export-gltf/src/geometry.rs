//! Lowers logical meshes to glTF primitives and typed accessors.
//!
//! Corner and face attributes are projected to vertex rows. The buffer writer aligns
//! those rows to four bytes and records the decoded stride as meshopt `byteStride`.

mod deformation;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use baozi_core::{
    AttributeDomain, ColorInterpretation, CustomAttribute, CustomAttributeData, LogicalMesh,
    Positions, Primitive, Scene, TangentBasis, TexcoordValues, TopologyKind,
};
use baozi_postprocess::{PassContext, UnifyAndJoinVertices};
use serde_json::{Map, Value, json};

use super::{
    Builder, CHECK_ROWS, GltfExtensionTarget as Target, VERTEX_BUFFER, adaptation_error,
    any_in_chunks, bounds, extension, invalid, map_in_chunks, object_extras, unit, vector_length,
};
use baozi_export::{ExportContext, ExportError};

const VARIANTS: &str = "KHR_materials_variants";

#[derive(Clone, Copy, Default)]
pub(super) struct MeshVariants {
    rigid: Option<usize>,
    skinned: Option<usize>,
    pub(super) placed: bool,
}

impl MeshVariants {
    pub(super) fn index(self, skinned: bool) -> Option<usize> {
        if skinned { self.skinned } else { self.rigid }
    }
}

pub(super) fn write<'scene>(
    builder: &mut Builder<'scene, '_>,
    scene: &'scene Scene,
) -> Result<(Vec<MeshVariants>, MaterialUses), ExportError> {
    if !scene.material_variants.is_empty() {
        let variants: Vec<_> = scene
            .material_variants
            .iter()
            .enumerate()
            .map(|(index, variant)| {
                builder.ctx.check_cancelled()?;
                let fallback = format!("Variant {}", index + 1);
                builder.entity_object(
                    Some(variant.name.as_deref().unwrap_or(&fallback)),
                    &variant.metadata,
                    "material variant",
                )
            })
            .collect::<Result<_, _>>()?;
        builder.root_extension(VARIANTS, json!({"variants": variants}));
    }
    let mut usage = vec![(false, false); scene.meshes.len()];
    for instance in &scene.mesh_instances {
        builder.ctx.check_cancelled()?;
        let (rigid, skinned) = &mut usage[instance.mesh.index()];
        if instance.skin.is_some() {
            *skinned = true;
        } else {
            *rigid = true;
        }
    }
    let mut meshes = Vec::new();
    let mut materials = MaterialUses::default();
    let mut ids = Vec::with_capacity(scene.meshes.len());
    for (mesh, (rigid, skinned)) in scene.meshes.iter().zip(usage) {
        builder.ctx.check_cancelled()?;
        let mut mapping = MeshVariants {
            placed: rigid || skinned,
            ..MeshVariants::default()
        };
        // Only the variant referenced by skinned nodes carries joint attributes.
        if rigid || !skinned {
            mapping.rigid = write_mesh(builder, &mut meshes, &mut materials, mesh, false, skinned)?;
        }
        if skinned {
            mapping.skinned = write_mesh(builder, &mut meshes, &mut materials, mesh, true, true)?;
        }
        ids.push(mapping);
    }
    builder.array("meshes", meshes);
    Ok((ids, materials))
}

fn write_mesh<'scene>(
    builder: &mut Builder<'scene, '_>,
    meshes: &mut Vec<Value>,
    materials: &mut MaterialUses,
    mesh: &'scene LogicalMesh,
    skinned: bool,
    has_skin: bool,
) -> Result<Option<usize>, ExportError> {
    let id = meshes.len();
    let target = Target::Mesh(id);
    let mut output =
        builder.host_object(Some(target), mesh.name.as_deref(), &mesh.metadata, "mesh")?;
    let mut primitives = Vec::with_capacity(mesh.primitives.len());
    for primitive in &mesh.primitives {
        builder.ctx.check_cancelled()?;
        let target = Target::Primitive {
            mesh: id,
            primitive: primitives.len(),
        };
        let output = builder.host_object(Some(target), None, &primitive.metadata, "primitive")?;
        if let Some(primitive) = write_primitive(
            builder, output, primitive, mesh, materials, skinned, has_skin,
        )? {
            primitives.push(primitive);
        } else {
            builder.omit_extension_host(target)?;
        }
    }
    if primitives.is_empty() {
        builder
            .ctx
            .warn_loss("gltf.empty_mesh", "glTF does not represent empty meshes")?;
        builder.omit_extension_host(target)?;
        return Ok(None);
    }
    builder.attach_xmp(&mut output, &mesh.metadata, &format!("mesh {id}"))?;
    output.insert("primitives".into(), Value::Array(primitives));
    if !mesh.morph_targets.is_empty() {
        output.insert("weights".into(), json!(mesh.default_morph_weights));
        if mesh
            .morph_targets
            .iter()
            .any(|target| target.name.is_some())
        {
            let names: Vec<_> = mesh
                .morph_targets
                .iter()
                .map(|target| &target.name)
                .collect();
            object_extras(&mut output).insert("targetNames".into(), json!(names));
        }
        if mesh
            .morph_targets
            .iter()
            .any(|target| !target.metadata.is_empty())
        {
            let metadata: Vec<_> = mesh
                .morph_targets
                .iter()
                .map(|target| builder.entity_object(None, &target.metadata, "morph target"))
                .collect::<Result<_, _>>()?;
            if metadata.iter().any(|entry| !entry.is_empty()) {
                object_extras(&mut output)
                    .insert("baoziMorphTargetMetadata".into(), json!(metadata));
            }
        }
    }
    meshes.push(Value::Object(output));
    Ok(Some(id))
}

fn vertex_domains<'a>(
    builder: &mut Builder<'_, '_>,
    primitive: &'a Primitive,
) -> Result<Option<Cow<'a, Primitive>>, ExportError> {
    if primitive.is_vertex_domain() {
        return Ok(Some(Cow::Borrowed(primitive)));
    }
    let domains = primitive
        .normals
        .iter()
        .map(|a| a.domain)
        .chain(primitive.tangents.iter().map(|a| a.domain))
        .chain(primitive.bitangents.iter().map(|a| a.domain))
        .chain(primitive.texcoords.iter().map(|a| a.domain))
        .chain(primitive.colors.iter().map(|a| a.domain))
        .chain(primitive.custom_attributes.iter().map(|a| a.domain));
    use AttributeDomain::{Corner, Face, Vertex};
    if domains
        .into_iter()
        .any(|domain| !matches!(domain, Vertex | Corner | Face))
    {
        builder.ctx.warn_loss(
            "gltf.attribute_domain",
            "glTF omits primitives with unsupported attribute domains",
        )?;
        return Ok(None);
    }
    let passes = PassContext::new().with_cancellation(builder.ctx.cancellation().clone());
    UnifyAndJoinVertices::unify_primitive(primitive, usize::MAX, usize::MAX, &passes)
        .map(|projected| Some(Cow::Owned(projected)))
        .map_err(adaptation_error)
}

fn write_primitive(
    builder: &mut Builder<'_, '_>,
    mut output: Map<String, Value>,
    primitive: &Primitive,
    mesh: &LogicalMesh,
    materials: &mut MaterialUses,
    skinned: bool,
    has_skin: bool,
) -> Result<Option<Value>, ExportError> {
    if primitive.corner_count() == 0 {
        builder.ctx.warn_loss(
            "gltf.empty_primitive",
            "glTF does not represent empty primitives",
        )?;
        return Ok(None);
    }
    let topology = primitive.topology;
    let Some(mut mode) = topology_mode(builder, topology)? else {
        return Ok(None);
    };
    let Some(projected) = vertex_domains(builder, primitive)? else {
        return Ok(None);
    };
    let primitive = projected.as_ref();
    if primitive.topology != topology {
        let Some(projected_mode) = topology_mode(builder, primitive.topology)? else {
            return Ok(None);
        };
        mode = projected_mode;
    }
    if primitive.smoothing_groups.is_some() {
        builder.ctx.warn_loss(
            "gltf.smoothing_groups",
            "glTF has no smoothing groups; authored normals are preserved",
        )?;
    }
    let mut attributes = Map::new();
    let positions = positions(builder, &primitive.positions)?;
    let mut accessor = builder.vector_rows(&positions, "VEC3", Some(VERTEX_BUFFER))?;
    // Bounds describe the emitted f32 coordinates, which meshopt preserves exactly.
    bounds(builder.ctx, &mut accessor, &positions, false)?;
    attributes.insert("POSITION".into(), json!(builder.accessor(accessor)));

    let mut normals = None;
    if let Some(attribute) = &primitive.normals {
        let values = directions(builder, &attribute.values, "gltf.normal", [0.0, 0.0, 1.0])?;
        // Quantized directions use signed normalized accessors under KHR_mesh_quantization.
        let accessor = builder.direction_rows(&values, "VEC3")?;
        attributes.insert("NORMAL".into(), json!(builder.accessor(accessor)));
        normals = Some(values);
    }
    let mut tangents = None;
    if primitive.tangents.is_some() {
        if let Some(normals) = &normals {
            if let Some(values) = tangents_for(builder, primitive, normals)? {
                let accessor = builder.direction_rows(&values, "VEC4")?;
                attributes.insert("TANGENT".into(), json!(builder.accessor(accessor)));
                tangents = Some(values);
            }
        } else {
            builder
                .ctx
                .warn_loss("gltf.tangent", "glTF requires a normal for each tangent")?;
        }
    }
    if primitive.bitangents.is_some()
        && primitive
            .tangents
            .as_ref()
            .is_none_or(|a| a.basis != TangentBasis::Unknown)
    {
        builder.ctx.warn_loss(
            "gltf.bitangent",
            "glTF derives bitangents from the stored normal and signed tangent",
        )?;
    }
    let uv_sets = write_uvs(builder, primitive, &mut attributes)?;
    write_colors(builder, primitive, &mut attributes)?;
    for attribute in &primitive.custom_attributes {
        let name = custom_name(&attribute.name);
        if attributes.contains_key(&name) {
            builder.ctx.warn_loss(
                "gltf.custom_name",
                format!(
                    "custom attribute name {:?} collides with {name}",
                    attribute.name
                ),
            )?;
            continue;
        }
        if let Some(accessor) = custom(builder, attribute)? {
            attributes.insert(name, json!(builder.accessor(accessor)));
        }
    }
    if skinned {
        deformation::write_weights(builder, primitive, &mut attributes)?;
    } else if !has_skin && primitive.influences.is_some() {
        builder.ctx.warn_loss(
            "gltf.unbound_influences",
            "glTF joint attributes require a skin on the mesh node",
        )?;
    }

    output.insert("attributes".into(), Value::Object(attributes));
    if mode != 4 {
        output.insert("mode".into(), json!(mode));
    }
    if let Some(indices) = &primitive.indices {
        let accessor = builder.index_rows(indices, mode == 4)?;
        output.insert("indices".into(), json!(builder.accessor(accessor)));
    }
    if let Some(material) = primitive.material_for_variant(None) {
        let material = materials.resolve(builder, material.index(), uv_sets)?;
        output.insert("material".into(), json!(material));
    }
    if !primitive.material_variants.is_empty() {
        let mut groups: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        for &(variant, material) in &primitive.material_variants {
            let material = materials.resolve(builder, material.index(), uv_sets)?;
            groups.entry(material).or_default().push(variant.0);
        }
        let mappings: Vec<_> = groups
            .into_iter()
            .map(|(material, variants)| json!({"material": material, "variants": variants}))
            .collect();
        extension(&mut output, VARIANTS, json!({"mappings": mappings}));
    }
    let targets = deformation::morph_targets(
        builder,
        &primitive.morph_deltas,
        &mesh.morph_targets,
        &positions,
        normals.as_deref(),
        tangents.as_deref(),
    )?;
    if !targets.is_empty() {
        output.insert("targets".into(), Value::Array(targets));
    }
    Ok(Some(Value::Object(output)))
}

fn topology_mode(
    builder: &mut Builder<'_, '_>,
    topology: TopologyKind,
) -> Result<Option<u8>, ExportError> {
    Ok(Some(match topology {
        TopologyKind::Points => 0,
        TopologyKind::Lines => 1,
        TopologyKind::LineLoop => 2,
        TopologyKind::LineStrip => 3,
        TopologyKind::Triangles => 4,
        TopologyKind::TriangleStrip => 5,
        TopologyKind::TriangleFan => 6,
        TopologyKind::Polygons => return Err(invalid("polygon was not triangulated")),
        _ => {
            builder.ctx.warn_loss(
                "gltf.topology",
                "glTF omits unsupported primitive topologies",
            )?;
            return Ok(None);
        }
    }))
}

#[derive(Default)]
pub(super) struct MaterialUses(HashMap<(usize, usize), usize>);

impl MaterialUses {
    pub(super) fn destinations(
        &self,
        ctx: &ExportContext<'_>,
    ) -> Result<BTreeMap<usize, BTreeSet<usize>>, ExportError> {
        let mut destinations: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for (index, (&(source, _), &emitted)) in self.0.iter().enumerate() {
            if index % CHECK_ROWS == 0 {
                ctx.check_cancelled()?;
            }
            destinations.entry(source).or_default().insert(emitted);
        }
        Ok(destinations)
    }

    fn resolve(
        &mut self,
        builder: &mut Builder<'_, '_>,
        material: usize,
        uv_sets: usize,
    ) -> Result<usize, ExportError> {
        let entry = match self.0.entry((material, uv_sets)) {
            std::collections::hash_map::Entry::Occupied(entry) => return Ok(*entry.get()),
            std::collections::hash_map::Entry::Vacant(entry) => entry,
        };
        let materials = builder
            .root
            .get_mut("materials")
            .and_then(Value::as_array_mut)
            .expect("wrote referenced materials");
        let original = materials[material].as_object().expect("material object");
        let id = if has_unbound_textures(original, uv_sets) {
            builder.ctx.warn_loss("gltf.material_uv", format!("material {material} references unavailable texture coordinates; omitted affected textures"))?;
            let mut mapped = original.clone();
            omit_unbound_textures(&mut mapped, uv_sets);
            let index = materials.len();
            builder
                .deferred_metadata
                .clone_material(material, index, &mut mapped);
            materials.push(Value::Object(mapped));
            index
        } else {
            material
        };
        entry.insert(id);
        Ok(id)
    }
}

fn has_unbound_textures(fields: &Map<String, Value>, sets: usize) -> bool {
    fields.iter().any(|(field, entry)| {
        field != "extras"
            && (uses_unavailable_uv(field, entry, sets)
                || entry
                    .as_object()
                    .is_some_and(|nested| has_unbound_textures(nested, sets)))
    })
}

fn omit_unbound_textures(fields: &mut Map<String, Value>, sets: usize) {
    fields.retain(|field, entry| {
        if uses_unavailable_uv(field, entry, sets) {
            return false;
        }
        if field != "extras"
            && let Some(nested) = entry.as_object_mut()
        {
            omit_unbound_textures(nested, sets);
        }
        true
    });
}

fn uses_unavailable_uv(field: &str, entry: &Value, sets: usize) -> bool {
    field.ends_with("Texture")
        && field != "matcapTexture"
        && entry.get("index").is_some()
        && entry
            .pointer("/extensions/KHR_texture_transform/texCoord")
            .or_else(|| entry.get("texCoord"))
            .and_then(Value::as_u64)
            .unwrap_or_default()
            >= sets as u64
}

fn positions<'a>(
    builder: &mut Builder<'_, '_>,
    positions: &'a Positions,
) -> Result<Cow<'a, [[f32; 3]]>, ExportError> {
    let message = match positions {
        Positions::F32(values) => return Ok(Cow::Borrowed(values)),
        Positions::F64(_) => {
            "converted double-precision coordinates to the glTF 32-bit float range"
        }
        _ => "converted an unsupported position encoding to the glTF 32-bit float range",
    };
    builder.ctx.warn_loss("gltf.position_precision", message)?;
    let converted = map_in_chunks(builder.ctx, 0..positions.len(), CHECK_ROWS, |index| {
        positions
            .get_f64(index)
            .map(|component| component.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32)
    })?;
    Ok(Cow::Owned(converted))
}

fn directions<'a>(
    builder: &mut Builder<'_, '_>,
    values: &'a [[f32; 3]],
    code: &'static str,
    fallback: [f32; 3],
) -> Result<Cow<'a, [[f32; 3]]>, ExportError> {
    if !any_in_chunks(builder.ctx, values, CHECK_ROWS, |chunk| {
        chunk.iter().any(|&value| !unit(value))
    })? {
        return Ok(Cow::Borrowed(values));
    }
    builder.ctx.warn_loss(
        code,
        "glTF directions must have unit length; non-unit directions were normalized or replaced",
    )?;
    let converted = map_in_chunks(builder.ctx, values.iter(), CHECK_ROWS, |&value| {
        normalized(value, fallback)
    })?;
    Ok(Cow::Owned(converted))
}

fn normalized(value: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let length = vector_length(value);
    if length == 0.0 {
        fallback
    } else {
        value.map(|lane| (f64::from(lane) / length) as f32)
    }
}

fn tangents_for(
    builder: &mut Builder<'_, '_>,
    primitive: &Primitive,
    normals: &[[f32; 3]],
) -> Result<Option<Vec<[f32; 4]>>, ExportError> {
    let attribute = primitive.tangents.as_ref().expect("tangent attribute");
    let reconstruct_sign = match attribute.basis {
        TangentBasis::Unknown => true,
        TangentBasis::SignInW | TangentBasis::MikkTSpace(_) => false,
        _ => {
            builder
                .ctx
                .warn_loss("gltf.tangent_basis", "glTF omits unsupported tangent bases")?;
            return Ok(None);
        }
    };
    let bitangents = primitive.bitangents.as_ref();
    let mut repaired = false;
    let results = map_in_chunks(
        builder.ctx,
        attribute.values.iter().enumerate(),
        CHECK_ROWS,
        |(row, &[x, y, z, w])| {
            let vector = [x, y, z];
            let normal = baozi_core::Vec3::from(normals[row]);
            let axis = if normal.x.abs() < 0.9 {
                baozi_core::Vec3::new(1.0, 0.0, 0.0)
            } else {
                baozi_core::Vec3::new(0.0, 1.0, 0.0)
            };
            let xyz = if unit(vector) {
                vector
            } else {
                repaired = true;
                normalized(vector, normal.cross(axis).normalize_or_zero().into())
            };
            let mut sign = w;
            if reconstruct_sign {
                sign = if let Some(bitangents) = bitangents {
                    // glTF reconstructs the bitangent as cross(normal, tangent) times w.
                    let implied = normal.cross(xyz.into());
                    let explicit: baozi_core::Vec3 = bitangents.values[row].into();
                    let direction = implied.dot(explicit);
                    repaired |=
                        !unit(bitangents.values[row]) || (direction.abs() - 1.0).abs() > 2.0e-6;
                    if direction < 0.0 { -1.0 } else { 1.0 }
                } else {
                    repaired = true;
                    if w < 0.0 { -1.0 } else { 1.0 }
                };
            }
            [xyz[0], xyz[1], xyz[2], sign]
        },
    )?;
    if repaired {
        builder.ctx.warn_loss(
            "gltf.tangent_basis",
            "glTF requires unit tangents with a signed bitangent basis",
        )?;
    }
    Ok(Some(results))
}

fn write_uvs(
    builder: &mut Builder<'_, '_>,
    primitive: &Primitive,
    attributes: &mut Map<String, Value>,
) -> Result<usize, ExportError> {
    for (set, channel) in primitive.texcoords.iter().enumerate() {
        let values = match &channel.values {
            TexcoordValues::Vec2(values) => Cow::Borrowed(values.as_slice()),
            TexcoordValues::Vec3(values) => {
                if any_in_chunks(builder.ctx, values, CHECK_ROWS, |chunk| {
                    chunk.iter().any(|value| value[2] != 0.0)
                })? {
                    builder.ctx.warn_loss(
                        "gltf.texcoord_lanes",
                        "glTF texture coordinates omit the third component",
                    )?;
                }
                Cow::Owned(map_in_chunks(
                    builder.ctx,
                    values.iter(),
                    CHECK_ROWS,
                    |&[u, v, _]| [u, v],
                )?)
            }
            _ => {
                builder.ctx.warn_loss(
                    "gltf.texcoords",
                    "glTF omits an unsupported texture coordinate layout and later sets to keep indices contiguous",
                )?;
                return Ok(set);
            }
        };
        // Require an exact UNORM round trip for UVs because rounding can change texel selection.
        let accessor = builder.unorm_rows(&values, "VEC2", None)?;
        attributes.insert(format!("TEXCOORD_{set}"), json!(builder.accessor(accessor)));
    }
    Ok(primitive.texcoords.len())
}

fn write_colors(
    builder: &mut Builder<'_, '_>,
    primitive: &Primitive,
    attributes: &mut Map<String, Value>,
) -> Result<(), ExportError> {
    for (set, channel) in primitive.colors.iter().enumerate() {
        if !matches!(
            channel.color_space,
            ColorInterpretation::LinearColor | ColorInterpretation::SrgbColor
        ) || any_in_chunks(builder.ctx, &channel.values, CHECK_ROWS, |chunk| {
            chunk
                .iter()
                .flatten()
                .any(|value| !(0.0..=1.0).contains(value))
        })? {
            builder
                .ctx
                .warn_loss("gltf.color", "glTF vertex colors are linear RGBA in [0, 1]")?;
        }
        // Linearize sRGB color channels and preserve linear alpha coverage.
        let values: Vec<[f32; 4]> =
            map_in_chunks(builder.ctx, channel.values.iter(), CHECK_ROWS, |sample| {
                std::array::from_fn(|lane| {
                    let value = sample[lane].clamp(0.0, 1.0);
                    if lane < 3 && channel.color_space == ColorInterpretation::SrgbColor {
                        ColorInterpretation::srgb_to_linear_channel(value)
                    } else {
                        value
                    }
                })
            })?;
        let accessor = builder.unorm_rows(&values, "VEC4", Some("vertex colors"))?;
        attributes.insert(format!("COLOR_{set}"), json!(builder.accessor(accessor)));
    }
    Ok(())
}

fn custom_name(name: &str) -> String {
    if let Some(imported) = name
        .strip_prefix("gltf:")
        .filter(|name| name.starts_with('_'))
    {
        return imported.to_owned();
    }
    format!("_{name}")
}

fn custom(
    builder: &mut Builder<'_, '_>,
    attribute: &CustomAttribute,
) -> Result<Option<Value>, ExportError> {
    let kind = match attribute.lanes {
        1 => "SCALAR",
        2 => "VEC2",
        3 => "VEC3",
        4 => "VEC4",
        9 => "MAT3",
        16 => "MAT4",
        _ => {
            builder.ctx.warn_loss(
                "gltf.custom_shape",
                format!(
                    "glTF cannot encode custom attribute {:?} with {} lanes",
                    attribute.name, attribute.lanes
                ),
            )?;
            return Ok(None);
        }
    };
    let lanes = attribute.lanes;
    let chunk_size = lanes * CHECK_ROWS;
    let vertex = Some(VERTEX_BUFFER);
    // Narrow integer rows only when every value fits. Matrix rows use floats,
    // which align each column to a four-byte boundary.
    let accessor = match &attribute.data {
        CustomAttributeData::F32(values) => {
            builder.rows(values, lanes, kind, 5126, vertex, f32::to_le_bytes)?
        }
        CustomAttributeData::I32(values)
            if lanes <= 4
                && !any_in_chunks(builder.ctx, values, chunk_size, |chunk| {
                    chunk.iter().any(|&value| i16::try_from(value).is_err())
                })? =>
        {
            builder.rows(values, lanes, kind, 5122, vertex, |value| {
                (value as i16).to_le_bytes()
            })?
        }
        CustomAttributeData::U32(values)
            if lanes <= 4
                && !any_in_chunks(builder.ctx, values, chunk_size, |chunk| {
                    chunk.iter().any(|&value| u16::try_from(value).is_err())
                })? =>
        {
            builder.rows(values, lanes, kind, 5123, vertex, |value| {
                (value as u16).to_le_bytes()
            })?
        }
        data => {
            let (values, rounded) = match data {
                CustomAttributeData::F64(values) => custom_floats(builder.ctx, values, chunk_size)?,
                CustomAttributeData::I32(values) => custom_floats(builder.ctx, values, chunk_size)?,
                CustomAttributeData::U32(values) => custom_floats(builder.ctx, values, chunk_size)?,
                CustomAttributeData::F32(_) => unreachable!(),
                _ => {
                    builder.ctx.warn_loss(
                        "gltf.custom_type",
                        format!(
                            "glTF omits custom attribute {:?} with an unsupported scalar type",
                            attribute.name
                        ),
                    )?;
                    return Ok(None);
                }
            };
            if rounded || !matches!(data, CustomAttributeData::F64(_)) {
                builder.ctx.warn_loss(
                    "gltf.custom_precision",
                    format!(
                        "glTF encodes custom attribute {:?} as 32-bit floats",
                        attribute.name
                    ),
                )?;
            }
            builder.rows(&values, lanes, kind, 5126, vertex, f32::to_le_bytes)?
        }
    };
    Ok(Some(accessor))
}

fn custom_floats<T: Copy + Into<f64>>(
    ctx: &ExportContext<'_>,
    values: &[T],
    chunk_size: usize,
) -> Result<(Vec<f32>, bool), ExportError> {
    let mut rounded = false;
    let converted = map_in_chunks(ctx, values.iter(), chunk_size, |&source| {
        let source = source.into();
        let value = source.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32;
        rounded |= f64::from(value) != source;
        value
    })?;
    Ok((converted, rounded))
}
