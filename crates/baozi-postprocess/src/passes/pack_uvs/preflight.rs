use baozi_core::{
    Mat4, Material, MetadataMap, MetadataValue, Primitive, Scene, TextureRole, TopologyKind,
};

use super::{
    PackUvs, UvPackDestination, UvPackScope,
    budget::{Buffer, Groups, Work},
};
use crate::{
    PostProcessError,
    passes::{tangents::TANGENT_SPACE_TEXTURE_ROLES, topology::validate_topology},
};

pub(super) struct Job {
    pub mesh: usize,
    pub primitive: usize,
    pub group: usize,
    pub clear_frame: bool,
}

pub(super) struct Plan<'a> {
    pub jobs: Buffer<'a, Job>,
    pub destination: usize,
}

pub(super) fn plan<'a>(
    scene: &Scene,
    pass: PackUvs,
    work: &'a Work<'_, '_>,
) -> Result<Option<Plan<'a>>, PostProcessError> {
    let mut jobs = work.buffer();
    let mut destination = match pass.destination {
        UvPackDestination::AutoNewSet => None,
        UvPackDestination::NewSet(set) | UvPackDestination::Replace(set) => Some(set),
    };
    let replace = matches!(pass.destination, UvPackDestination::Replace(_));
    for (mesh, geometry) in scene.meshes.iter().enumerate() {
        work.tick(1)?;
        for (primitive, draw) in geometry.primitives.iter().enumerate() {
            work.tick(1)?;
            if !matches!(
                draw.topology,
                TopologyKind::Triangles
                    | TopologyKind::TriangleStrip
                    | TopologyKind::TriangleFan
                    | TopologyKind::Polygons
            ) {
                continue;
            }
            if let Some(sizes) = &draw.polygon_face_sizes {
                work.tick(sizes.len())?;
            }
            validate_topology(draw, Some(work.context))?;
            if draw.corner_count() == 0 {
                continue;
            }
            let set = *destination.get_or_insert(
                u32::try_from(draw.texcoords.len())
                    .map_err(|_| PostProcessError::invalid("UV packing set index exceeds u32"))?,
            );
            if (replace && set as usize >= draw.texcoords.len())
                || (!replace && set as usize != draw.texcoords.len())
            {
                return Err(PostProcessError::invalid(format!(
                    "UV packing has no common safe contiguous destination at set {set} (mesh {mesh}, primitive {primitive})",
                )));
            }
            if draw.texcoord(pass.source_set).is_none() {
                return Err(PostProcessError::invalid(format!(
                    "UV packing source set {} is missing on mesh {mesh}, primitive {primitive}",
                    pass.source_set
                )));
            }
            jobs.push(Job {
                mesh,
                primitive,
                group: 0,
                clear_frame: frame_edit(draw, set, replace, work)?,
            })?;
        }
    }
    if jobs.is_empty() {
        return Ok(None);
    }
    let set = destination.expect("participating primitives choose a destination");
    let mut materials = work.filled(scene.materials.len(), None)?;
    let per_material = pass.scope == UvPackScope::PerMaterial;
    let default_group = scene.materials.len();
    let mut groups = Groups::new(if per_material { default_group + 1 } else { 0 }, work)?;
    let mut used = work.buffer();
    for job in &mut *jobs {
        work.tick(1)?;
        let draw = &scene.meshes[job.mesh].primitives[job.primitive];
        let base = draw.material.map_or(default_group, |id| id.index());
        for id in draw
            .material
            .iter()
            .chain(draw.material_variants.iter().map(|(_, id)| id))
        {
            work.tick(1)?;
            let index = id.index();
            let entry = materials.get_mut(index).ok_or_else(|| {
                PostProcessError::invalid("UV packing references an invalid material ID")
            })?;
            let uses_tangent_frame = match *entry {
                Some(value) => value,
                None => {
                    let material = &scene.materials[index];
                    let value = material_usage(material, set, work)?;
                    *entry = Some(value);
                    if per_material {
                        used.push((name_key(material), index))?;
                    }
                    value
                }
            };
            if job.clear_frame && uses_tangent_frame {
                return Err(PostProcessError::invalid(
                    "UV packing cannot clear a tangent frame used by a base or variant material",
                ));
            }
            if per_material {
                groups.join(base, index);
            }
        }
        if per_material {
            job.group = base;
        }
    }
    if per_material {
        work.sort(&mut used, Ord::cmp)?;
        let mut start = 0;
        for (i, &(key, index)) in used.iter().enumerate() {
            work.tick(1)?;
            if key != used[start].0 {
                start = i;
            }
            for &(_, candidate) in &used[start..i] {
                work.tick(1)?;
                if groups.root(candidate) == groups.root(index) {
                    continue;
                }
                if could_merge(&scene.materials[index], &scene.materials[candidate], work)? {
                    // Every equal candidate before this one was already considered.
                    groups.join(index, candidate);
                    break;
                }
            }
        }
        for job in &mut *jobs {
            work.tick(1)?;
            job.group = groups.root(job.group);
        }
    }
    Ok(Some(Plan {
        jobs,
        destination: set as usize,
    }))
}

fn frame_edit(
    draw: &Primitive,
    set: u32,
    replace: bool,
    work: &Work<'_, '_>,
) -> Result<bool, PostProcessError> {
    let known = draw
        .tangents
        .as_ref()
        .and_then(|attribute| attribute.uv_set());
    if !replace {
        if known == Some(set) {
            return Err(PostProcessError::invalid(format!(
                "UV packing cannot append set {set} referenced by an existing tangent basis"
            )));
        }
        return Ok(false);
    }
    if known.is_some_and(|source| source != set) {
        return Ok(false);
    }
    if known.is_none() && (draw.tangents.is_some() || draw.bitangents.is_some()) {
        return Err(PostProcessError::invalid(
            "UV packing cannot replace UVs with unknown tangent or bitangent UV provenance",
        ));
    }
    for morph in &draw.morph_deltas {
        work.tick(1)?;
        if morph.normals.is_some() || morph.tangents.is_some() {
            return Err(PostProcessError::invalid(
                "UV packing cannot replace UVs with morph normal or tangent deltas",
            ));
        }
    }
    if known.is_some()
        && !draw
            .normals
            .as_ref()
            .is_some_and(|normals| normals.values.len() == draw.domain_len(normals.domain))
    {
        return Err(PostProcessError::invalid(
            "UV packing cannot clear a tangent frame without usable normals for regeneration",
        ));
    }
    Ok(known.is_some())
}

fn material_usage(
    material: &Material,
    set: u32,
    work: &Work<'_, '_>,
) -> Result<bool, PostProcessError> {
    let mut tangent_frame = material
        .anisotropy
        .is_some_and(|factors| factors.strength > 0.0);
    let mut untextured_anisotropy = tangent_frame;
    for binding in &material.bindings {
        work.tick(1)?;
        if binding.uv_set == set {
            return Err(PostProcessError::invalid(format!(
                "UV packing destination set {set} is sampled by a base or variant material texture binding"
            )));
        }
        untextured_anisotropy &= binding.role != TextureRole::Anisotropy;
        tangent_frame |= TANGENT_SPACE_TEXTURE_ROLES.contains(&binding.role);
    }
    if untextured_anisotropy && set == 0 {
        return Err(PostProcessError::invalid(
            "UV packing destination set 0 is used by material anisotropy",
        ));
    }
    if uses_fallback(&material.metadata, set, work)? {
        return Err(PostProcessError::invalid(format!(
            "UV packing destination set {set} is referenced by glTF fallback texture UV metadata"
        )));
    }
    Ok(tangent_frame)
}

fn texcoord(metadata: &MetadataMap) -> Option<u32> {
    match metadata.get("texCoord")? {
        MetadataValue::Int(value) => u32::try_from(*value).ok(),
        MetadataValue::Uint(value) => u32::try_from(*value).ok(),
        MetadataValue::Float(value)
            if (0.0..=f64::from(u32::MAX)).contains(value) && value.fract() == 0.0 =>
        {
            Some(*value as u32)
        }
        _ => None,
    }
}

fn map<'a>(metadata: &'a MetadataMap, key: &str) -> Option<&'a MetadataMap> {
    match metadata.get(key)? {
        MetadataValue::Map(value) => Some(value),
        _ => None,
    }
}

fn uses_fallback(
    metadata: &MetadataMap,
    set: u32,
    work: &Work<'_, '_>,
) -> Result<bool, PostProcessError> {
    // Imported texture info lives on the root or under a PBR/extension group. MToon can
    // retain the raw texture-info extensions object. An omitted core texCoord defaults to 0.
    let slot_uses_set = |slot: &MetadataMap| {
        texcoord(slot) == Some(set)
            || (texcoord(slot).is_none()
                && set == 0
                && map(slot, "KHR_texture_transform")
                    .or_else(|| map(map(slot, "extensions")?, "KHR_texture_transform"))
                    .and_then(texcoord)
                    .is_some())
    };
    for (name, value) in metadata {
        work.tick(1)?;
        let MetadataValue::Map(child) = value else {
            continue;
        };
        if name.ends_with("Texture") && slot_uses_set(child) {
            return Ok(true);
        }
        if name == "pbrMetallicRoughness" || name.starts_with("KHR_") || name.starts_with("VRMC_") {
            for (field, value) in child {
                work.tick(1)?;
                if field.ends_with("Texture")
                    && let MetadataValue::Map(slot) = value
                    && slot_uses_set(slot)
                {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

fn name_key(material: &Material) -> (usize, [u8; 32]) {
    let bytes = material.name.as_deref().unwrap_or_default().as_bytes();
    let mut prefix = [0; 32];
    let len = bytes.len().min(prefix.len());
    prefix[..len].copy_from_slice(&bytes[..len]);
    (bytes.len(), prefix)
}

// These checks are a subset of RemoveRedundantMaterials' structural key. Additional authored
// metadata and source provenance cannot split an atlas whose materials might later be merged.
fn could_merge(a: &Material, b: &Material, work: &Work<'_, '_>) -> Result<bool, PostProcessError> {
    if a.shading_model != b.shading_model
        || a.alpha_mode != b.alpha_mode
        || a.double_sided != b.double_sided
        || a.pbr_metallic_roughness != b.pbr_metallic_roughness
        || a.pbr_specular_glossiness != b.pbr_specular_glossiness
        || a.legacy != b.legacy
        || a.emissive != b.emissive
        || a.emissive_strength != b.emissive_strength
        || a.ior != b.ior
        || a.dispersion != b.dispersion
        || a.specular != b.specular
        || a.clearcoat != b.clearcoat
        || a.transmission != b.transmission
        || a.diffuse_transmission != b.diffuse_transmission
        || a.volume != b.volume
        || a.sheen != b.sheen
        || a.anisotropy != b.anisotropy
        || a.iridescence != b.iridescence
        || a.toon != b.toon
        || a.bindings.len() != b.bindings.len()
    {
        return Ok(false);
    }
    work.tick(a.name.as_ref().map_or(1, |name| 1 + name.len() / 32))?;
    if a.name != b.name {
        return Ok(false);
    }
    for (a, b) in a.bindings.iter().zip(&b.bindings) {
        work.tick(1)?;
        if a != b {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn has_nonuniform_placement(
    scene: &Scene,
    jobs: &[Job],
    work: &Work<'_, '_>,
) -> Result<bool, PostProcessError> {
    for instance in &scene.mesh_instances {
        work.tick(1)?;
        if jobs
            .binary_search_by_key(&instance.mesh.index(), |job| job.mesh)
            .is_err()
        {
            continue;
        }
        // Accumulate the authored hierarchy without allocating traversal storage for unrelated nodes.
        let mut world = Mat4::IDENTITY;
        let mut next = Some(instance.node);
        let mut remaining = scene.nodes.len();
        while let Some(id) = next {
            work.tick(1)?;
            let node = scene
                .nodes
                .get(id.index())
                .filter(|_| remaining != 0)
                .ok_or_else(|| {
                    PostProcessError::invalid(
                        "UV packing encountered an invalid instance node hierarchy",
                    )
                })?;
            remaining -= 1;
            world = node.transform.to_matrix() * world;
            next = node.parent;
        }
        if let Some(locals) = &instance.instance_transforms {
            for local in locals {
                work.tick(1)?;
                if nonuniform(world * local.to_matrix()) {
                    return Ok(true);
                }
            }
        } else if nonuniform(world) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn nonuniform(matrix: Mat4) -> bool {
    let [x, y, z, _] = matrix.columns.map(|[x, y, z, _]| [x, y, z].map(f64::from));
    let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let squared = [dot(x, x), dot(y, y), dot(z, z)];
    let tolerance = squared.into_iter().fold(0.0, f64::max) * 1e-5;
    !matrix.is_finite()
        || [
            squared[0] - squared[1],
            squared[0] - squared[2],
            dot(x, y),
            dot(x, z),
            dot(y, z),
        ]
        .into_iter()
        .any(|value| value.abs() > tolerance)
}
