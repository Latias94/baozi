use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use baozi_core::{
    AttributeDomain, ColorInterpretation, CustomAttribute, CustomAttributeData, InfluenceRows,
    LogicalMesh, MorphDelta, MorphMode, Positions, Primitive, Scene, TangentBasis, TexcoordValues,
    TopologyKind,
};
use baozi_postprocess::{PassContext, PostProcessPass, UnifyAndJoinVertices};
use serde_json::{Map, Value, json};

use super::{
    Builder, CHECK_ROWS, GltfExtensionTarget as Target, VERTEX_BUFFER, adaptation_error,
    any_in_chunks, bounds, extension, invalid, map_in_chunks, object_extras, unit,
};
use crate::{ExportContext, ExportError};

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
) -> Result<Vec<MeshVariants>, ExportError> {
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
        if rigid || !skinned {
            mapping.rigid = write_mesh(builder, &mut meshes, &mut materials, mesh, false, skinned)?;
        }
        if skinned {
            mapping.skinned = write_mesh(builder, &mut meshes, &mut materials, mesh, true, true)?;
        }
        ids.push(mapping);
    }
    builder.array("meshes", meshes);
    Ok(ids)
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
    let mut scratch = Scene {
        meshes: vec![LogicalMesh::new(vec![primitive.clone()])],
        ..Default::default()
    };
    let mut passes = PassContext::new(Some(builder.ctx.cancellation().as_atomic()));
    UnifyAndJoinVertices
        .run(&mut scratch, &mut passes)
        .map_err(adaptation_error)?;
    Ok(Some(Cow::Owned(
        scratch.meshes.remove(0).primitives.remove(0),
    )))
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
    bounds(builder.ctx, &mut accessor, &positions, false)?;
    attributes.insert("POSITION".into(), json!(builder.accessor(accessor)));

    let mut normals = None;
    if let Some(attribute) = &primitive.normals {
        let values = directions(builder, &attribute.values, "gltf.normal", [0.0, 0.0, 1.0])?;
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
        write_weights(builder, primitive, &mut attributes)?;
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
    let mut targets = Vec::new();
    for (target, info) in primitive.morph_deltas.iter().zip(&mesh.morph_targets) {
        let mut attributes = Map::new();
        for (name, delta) in [
            ("POSITION", &target.positions),
            ("NORMAL", &target.normals),
            ("TANGENT", &target.tangents),
        ] {
            let Some(delta) = delta else { continue };
            if (name == "NORMAL" && normals.is_none()) || (name == "TANGENT" && tangents.is_none())
            {
                continue;
            }
            let base = |index: usize| match name {
                "POSITION" => positions[index],
                "NORMAL" => normals.as_ref().expect("normal base")[index],
                _ => tangents.as_ref().expect("tangent base")[index][..3]
                    .try_into()
                    .expect("three tangent lanes"),
            };
            if let Some(index) = write_morph(
                builder,
                delta,
                positions.len(),
                info.mode,
                base,
                name == "POSITION",
            )? {
                attributes.insert(name.into(), json!(index));
            }
        }
        if attributes.is_empty() {
            // A glTF morph target object must specify at least one attribute.
            let mut zeros =
                json!({"componentType": 5126, "count": positions.len(), "type": "VEC3"});
            bounds::<3>(builder.ctx, &mut zeros, &[], true)?;
            attributes.insert("POSITION".into(), json!(builder.accessor(zeros)));
        }
        targets.push(Value::Object(attributes));
    }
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
struct MaterialUses(HashMap<(usize, usize), usize>);

impl MaterialUses {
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
    let length = value
        .iter()
        .map(|&lane| f64::from(lane).powi(2))
        .sum::<f64>()
        .sqrt();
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
        TangentBasis::SignInW | TangentBasis::MikkTSpace | TangentBasis::MikkTSpaceUv(_) => false,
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

fn write_weights(
    builder: &mut Builder<'_, '_>,
    primitive: &Primitive,
    attributes: &mut Map<String, Value>,
) -> Result<(), ExportError> {
    let rows = primitive.influences.as_ref();
    if rows.is_none() {
        builder.ctx.warn_loss("gltf.missing_skin_weights", "glTF requires skin weights on every primitive of a skinned mesh; assigned missing weights to joint zero")?;
    }
    let vertices = primitive.positions.len();
    let mut offsets = Vec::with_capacity(vertices + 1);
    let mut influences = Vec::new();
    let mut combined = Vec::<(u16, f64)>::new();
    let mut max_count = 0;
    let mut repair = false;
    let mut seen = HashMap::new();
    offsets.push(0);
    for vertex in 0..vertices {
        builder.ctx.check_cancelled()?;
        let (joints, weights) = rows
            .and_then(|rows: &InfluenceRows| rows.row(vertex))
            .unwrap_or_default();
        combined.clear();
        seen.clear();
        for (&joint, &weight) in joints
            .iter()
            .zip(weights)
            .filter(|&(_, &weight)| weight > 0.0)
        {
            let Ok(joint) = u16::try_from(joint) else {
                builder.ctx.warn_loss("gltf.skin_joint_range", "glTF joint attributes are limited to 16-bit indices; omitted larger influences")?;
                continue;
            };
            if let Some(&index) = seen.get(&joint) {
                let value: &mut (u16, f64) = &mut combined[index];
                value.1 += f64::from(weight);
            } else {
                seen.insert(joint, combined.len());
                combined.push((joint, f64::from(weight)));
            }
        }
        if combined.is_empty() {
            repair |= rows.is_some();
            combined.push((0, 1.0));
        }
        let sum: f64 = combined.iter().map(|&(_, weight)| weight).sum();
        if (sum - 1.0).abs() > 4.0 * f64::from(f32::EPSILON) {
            builder.ctx.warn_loss(
                "gltf.skin_weight_sum",
                "glTF skin weights must sum to one; normalized the affected rows",
            )?;
        }
        influences.extend(combined.iter().map(|&(joint, weight)| {
            let normalized = (weight / sum) as f32;
            (if normalized != 0.0 { joint } else { 0 }, normalized)
        }));
        max_count = max_count.max(combined.len());
        offsets.push(influences.len());
    }
    if repair {
        builder.ctx.warn_loss(
            "gltf.empty_skin_weights",
            "glTF needs a nonzero weight sum; assigned unweighted vertices to joint zero",
        )?;
    }
    let sets = max_count.div_ceil(4);
    let byte_count = vertices
        .checked_mul(24)
        .and_then(|size| size.checked_mul(sets));
    if byte_count
        .and_then(|size| size.checked_add(builder.bin.len()))
        .is_none_or(|size| u32::try_from(size).is_err())
    {
        return Err(invalid(
            "glTF skin attributes exceed the 32-bit buffer range",
        ));
    }
    for set in 0..sets {
        let rows = offsets.windows(2).flat_map(|offset| {
            let row = &influences[offset[0]..offset[1]];
            (set * 4..set * 4 + 4).map(|lane| row.get(lane).copied().unwrap_or_default())
        });
        let joints = builder.write_view(vertices * 8, Some(VERTEX_BUFFER), None, |bin, ctx| {
            for (index, (joint, _)) in rows.clone().enumerate() {
                if index % 1024 == 0 {
                    ctx.check_cancelled()?;
                }
                bin.extend_from_slice(&joint.to_le_bytes());
            }
            Ok(())
        })?;
        let weights =
            builder.write_view(vertices * 16, Some(VERTEX_BUFFER), None, |bin, ctx| {
                for (index, (_, weight)) in rows.enumerate() {
                    if index % 1024 == 0 {
                        ctx.check_cancelled()?;
                    }
                    bin.extend_from_slice(&weight.to_le_bytes());
                }
                Ok(())
            })?;
        for (semantic, view, component) in [("JOINTS", joints, 5123), ("WEIGHTS", weights, 5126)] {
            let accessor = builder.accessor(json!({"bufferView": view, "componentType": component, "count": vertices, "type": "VEC4"}));
            attributes.insert(format!("{semantic}_{set}"), json!(accessor));
        }
    }
    Ok(())
}

fn write_morph(
    builder: &mut Builder<'_, '_>,
    delta: &MorphDelta,
    vertices: usize,
    mode: MorphMode,
    base: impl Fn(usize) -> [f32; 3],
    with_bounds: bool,
) -> Result<Option<usize>, ExportError> {
    let absolute = match mode {
        MorphMode::Relative => false,
        MorphMode::Absolute => true,
        _ => {
            builder.ctx.warn_loss(
                "gltf.morph_mode",
                "glTF omits morph deltas with an unsupported mode",
            )?;
            return Ok(None);
        }
    };
    let mut rounded = false;
    let mut relative = |index: usize, row: [f32; 3]| {
        let base = base(index);
        std::array::from_fn(|lane| {
            let value = row[lane] - base[lane];
            rounded |= f64::from(value) + f64::from(base[lane]) != f64::from(row[lane]);
            value.clamp(-f32::MAX, f32::MAX)
        })
    };
    let mut accessor = match delta {
        MorphDelta::Dense(values) => {
            let values = if !absolute {
                Cow::Borrowed(values.as_slice())
            } else {
                Cow::Owned(map_in_chunks(
                    builder.ctx,
                    values.iter().enumerate(),
                    CHECK_ROWS,
                    |(index, &value)| relative(index, value),
                )?)
            };
            let mut accessor = builder.f32_rows(&values, "VEC3", Some(VERTEX_BUFFER))?;
            if with_bounds {
                bounds(builder.ctx, &mut accessor, &values, false)?;
            }
            accessor
        }
        MorphDelta::Sparse { indices, values } => {
            let mut accessor = json!({"componentType": 5126, "count": vertices, "type": "VEC3"});
            let values = if !absolute {
                Cow::Borrowed(values.as_slice())
            } else {
                Cow::Owned(map_in_chunks(
                    builder.ctx,
                    indices.iter().zip(values),
                    CHECK_ROWS,
                    |(&index, &value)| relative(index as usize, value),
                )?)
            };
            if !indices.is_empty() {
                let index_bytes = builder.write_view(
                    indices
                        .len()
                        .checked_mul(4)
                        .ok_or_else(|| invalid("glTF sparse indices exceed addressable memory"))?,
                    None,
                    None,
                    |output, ctx| {
                        for chunk in indices.chunks(CHECK_ROWS) {
                            ctx.check_cancelled()?;
                            for index in chunk {
                                output.extend_from_slice(&index.to_le_bytes());
                            }
                        }
                        Ok(())
                    },
                )?;
                let value_accessor = builder.f32_rows(&values, "VEC3", None)?;
                accessor["sparse"] = json!({"count": indices.len(), "indices": {"bufferView": index_bytes, "componentType": 5125}, "values": {"bufferView": value_accessor["bufferView"]}});
            }
            if with_bounds {
                bounds(
                    builder.ctx,
                    &mut accessor,
                    &values,
                    indices.len() < vertices,
                )?;
            }
            accessor
        }
        _ => {
            builder.ctx.warn_loss(
                "gltf.morph_delta",
                "glTF omits unsupported morph delta encodings",
            )?;
            return Ok(None);
        }
    };
    if rounded {
        builder.ctx.warn_loss(
            "gltf.morph_precision",
            "an absolute morph target was rounded to a relative 32-bit offset",
        )?;
    }
    // An all-zero target uses the implicit zero initialization of an accessor.
    if with_bounds && accessor.get("min").is_none() {
        bounds::<3>(builder.ctx, &mut accessor, &[], true)?;
    }
    Ok(Some(builder.accessor(accessor)))
}

#[cfg(test)]
mod tests {
    use super::super::{GltfCompression, RegisteredExtensions};
    use super::*;
    use crate::{ExportErrorKind, ExportOptions};

    #[test]
    fn absolute_morph_preprocessing_stops_before_next_chunk() {
        let options = ExportOptions::new();
        let mut ctx = ExportContext::new("morph.glb", &options, false);
        let mut builder = Builder::new(
            &mut ctx,
            GltfCompression::None,
            RegisteredExtensions::default(),
        );
        let vertices = CHECK_ROWS + 1;
        let delta = MorphDelta::Dense(vec![[1.0, 0.0, 0.0]; vertices]);

        let error = write_morph(
            &mut builder,
            &delta,
            vertices,
            MorphMode::Absolute,
            |index| {
                assert!(
                    index < CHECK_ROWS,
                    "conversion continued past the cancelled chunk"
                );
                if index == 0 {
                    options.cancellation().cancel();
                }
                [0.0; 3]
            },
            true,
        )
        .unwrap_err();
        assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
        assert!(builder.bin.is_empty());
    }
}
