use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    mem::discriminant,
};

use baozi_core::{
    AlphaMode, AttributeDomain, GltfAnimationPointer, GltfPointerHost, Mat4, Material, MetadataMap,
    MetadataValue, Primitive, Scene, TextureRole, TopologyKind,
};

use super::{
    PackUvs, UvPackDestination, UvPackScope,
    budget::{Buffer, Groups, Work},
};
use crate::{
    PostProcessError,
    passes::{
        float_scale::canonical_f32_bits as f32_bits,
        redundant_materials::physics_bits,
        scene_references::animation_pointers,
        tangents::TANGENT_SPACE_TEXTURE_ROLES,
        topology::{checked_vertex, validate_topology},
    },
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
    let animated_anisotropy = collect_animated_anisotropy(scene, work)?;
    let per_material = pass.scope == UvPackScope::PerMaterial;

    // Track only referenced materials so huge scenes with unused materials never exhaust
    // memory or comparison budgets on unreferenced entries.
    let mut material_slots = HashMap::<usize, (usize, bool)>::new();
    let mut referenced_materials = work.buffer::<usize>();
    let mut job_material_pairs = work.buffer::<(usize, usize)>();
    for job in &mut *jobs {
        work.tick(1)?;
        let draw = &scene.meshes[job.mesh].primitives[job.primitive];
        let mut base_slot = None;
        for (idx_in_draw, id) in draw
            .material
            .iter()
            .chain(draw.material_variants.iter().map(|(_, id)| id))
            .enumerate()
        {
            work.tick(1)?;
            let mat_index = id.index();
            let material = scene.materials.get(mat_index).ok_or_else(|| {
                PostProcessError::invalid("UV packing references an invalid material ID")
            })?;
            let (slot, uses_tangent_frame) = if let Some(&cached) = material_slots.get(&mat_index) {
                cached
            } else {
                let slot = referenced_materials.len();
                let uses_tf = material_usage(
                    material,
                    set,
                    animated_anisotropy.contains(&mat_index),
                    work,
                )?;
                referenced_materials.push(mat_index)?;
                material_slots.try_reserve(1)?;
                material_slots.insert(mat_index, (slot, uses_tf));
                (slot, uses_tf)
            };
            if job.clear_frame && uses_tangent_frame {
                return Err(PostProcessError::invalid(
                    "UV packing cannot clear a tangent frame used by a base or variant material",
                ));
            }
            if idx_in_draw == 0 && draw.material.is_some() {
                base_slot = Some(slot);
            }
            if per_material {
                job_material_pairs.push((base_slot.unwrap_or(usize::MAX), slot))?;
            }
        }
        if per_material {
            job.group = base_slot.unwrap_or(usize::MAX);
        }
    }

    if per_material {
        let default_group = referenced_materials.len();
        let mut groups = Groups::new(default_group + 1, work)?;
        for &(base, slot) in &*job_material_pairs {
            work.tick(1)?;
            let left = if base == usize::MAX {
                default_group
            } else {
                base
            };
            groups.join(left, slot);
        }
        // Group structurally identical materials by deterministic fingerprint before
        // unioning with variant groups, keeping one representative per equivalence class.
        let mut buckets = HashMap::<u64, Vec<usize>>::new();
        for (slot, &mat_index) in referenced_materials.iter().enumerate() {
            work.tick(1)?;
            let material = &scene.materials[mat_index];
            let fp = material_fingerprint(material, work)?;
            let reps = buckets.entry(fp).or_default();
            let mut matched = None;
            for &rep_slot in reps.iter() {
                work.tick(1)?;
                let rep_mat = &scene.materials[referenced_materials[rep_slot]];
                if could_merge(material, rep_mat, work)? {
                    matched = Some(rep_slot);
                    break;
                }
            }
            if let Some(rep_slot) = matched {
                groups.join(slot, rep_slot);
            } else {
                reps.try_reserve(1)?;
                reps.push(slot);
            }
        }
        for job in &mut *jobs {
            work.tick(1)?;
            let slot = if job.group == usize::MAX {
                default_group
            } else {
                job.group
            };
            job.group = groups.root(slot);
        }
    }
    Ok(Some(Plan {
        jobs,
        destination: set as usize,
    }))
}

fn collect_animated_anisotropy(
    scene: &Scene,
    work: &Work<'_, '_>,
) -> Result<HashSet<usize>, PostProcessError> {
    let mut animated = HashSet::new();
    for pointer in animation_pointers(scene) {
        work.tick(1)?;
        if pointer.ends_with("/KHR_materials_anisotropy/anisotropyStrength")
            && let Some(GltfPointerHost::Material(id)) =
                GltfAnimationPointer::parse(pointer).map(GltfAnimationPointer::host)
        {
            animated.try_reserve(1)?;
            animated.insert(id.index());
        }
    }
    Ok(animated)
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
    if known.is_some() {
        validate_referenced_normals(draw, work)?;
    }
    Ok(known.is_some())
}

fn validate_referenced_normals(
    draw: &Primitive,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    let Some(normals) = draw.normals.as_ref() else {
        return Err(PostProcessError::invalid(
            "UV packing cannot clear a tangent frame without usable normals for regeneration",
        ));
    };
    if normals.values.len() != draw.domain_len(normals.domain) {
        return Err(PostProcessError::invalid(
            "UV packing cannot clear a tangent frame without usable normals for regeneration",
        ));
    }
    let check_normal = |value: &[f32; 3]| {
        if value.iter().all(|c| c.is_finite()) {
            Ok(())
        } else {
            Err(PostProcessError::invalid(
                "UV packing cannot clear a tangent frame when referenced normals contain non-finite values",
            ))
        }
    };
    match normals.domain {
        AttributeDomain::Vertex => {
            for corner in 0..draw.corner_count() {
                work.tick(1)?;
                let vertex = checked_vertex(draw, corner)?;
                let normal = normals.values.get(vertex).ok_or_else(|| {
                    PostProcessError::invalid(
                        "UV packing cannot clear a tangent frame with out-of-range normal indices",
                    )
                })?;
                check_normal(normal)?;
            }
        }
        AttributeDomain::Corner | AttributeDomain::Face => {
            for normal in &normals.values {
                work.tick(1)?;
                check_normal(normal)?;
            }
        }
        _ => {
            return Err(PostProcessError::invalid(
                "UV packing cannot clear a tangent frame with unsupported normal attribute domain",
            ));
        }
    }
    Ok(())
}

fn material_usage(
    material: &Material,
    set: u32,
    animated_anisotropy: bool,
    work: &Work<'_, '_>,
) -> Result<bool, PostProcessError> {
    let mut tangent_frame = animated_anisotropy
        || material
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

struct Fnv64(u64);

impl Fnv64 {
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }
}

impl Hasher for Fnv64 {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x100000001b3);
        }
    }
}

fn material_fingerprint(material: &Material, work: &Work<'_, '_>) -> Result<u64, PostProcessError> {
    work.tick(material.name.as_ref().map_or(1, |n| 1 + n.len() / 32))?;
    let mut h = Fnv64::new();
    material.name.hash(&mut h);
    material.shading_model.hash(&mut h);
    discriminant(&material.alpha_mode).hash(&mut h);
    match material.alpha_mode {
        AlphaMode::Mask { cutoff } => f32_bits(cutoff).hash(&mut h),
        AlphaMode::Blend(mode) => mode.hash(&mut h),
        _ => (),
    }
    material.double_sided.hash(&mut h);
    material
        .pbr_metallic_roughness
        .map(|f| {
            (
                f.base_color.map(f32_bits),
                f32_bits(f.metallic),
                f32_bits(f.roughness),
            )
        })
        .hash(&mut h);
    material
        .pbr_specular_glossiness
        .map(|f| {
            (
                f.diffuse.map(f32_bits),
                f.specular.map(f32_bits),
                f32_bits(f.glossiness),
            )
        })
        .hash(&mut h);
    material
        .legacy
        .map(|f| {
            (
                f.ambient.map(f32_bits),
                f.diffuse.map(f32_bits),
                f.specular.map(f32_bits),
                f.emissive.map(f32_bits),
                f32_bits(f.shininess),
                f32_bits(f.opacity),
                f.optical_density.map(f32_bits),
            )
        })
        .hash(&mut h);
    material.emissive.map(f32_bits).hash(&mut h);
    f32_bits(material.emissive_strength).hash(&mut h);
    material.ior.map(f32_bits).hash(&mut h);
    material.dispersion.map(f32_bits).hash(&mut h);
    material
        .specular
        .map(|f| (f32_bits(f.factor), f.color.map(f32_bits)))
        .hash(&mut h);
    material
        .clearcoat
        .map(|f| (f32_bits(f.factor), f32_bits(f.roughness)))
        .hash(&mut h);
    material
        .transmission
        .map(|f| f32_bits(f.factor))
        .hash(&mut h);
    material
        .diffuse_transmission
        .map(|f| (f32_bits(f.factor), f.color.map(f32_bits)))
        .hash(&mut h);
    material
        .volume
        .map(|f| {
            (
                f32_bits(f.thickness),
                f.attenuation_distance.map(f32_bits),
                f.attenuation_color.map(f32_bits),
            )
        })
        .hash(&mut h);
    material
        .sheen
        .map(|f| (f.color.map(f32_bits), f32_bits(f.roughness)))
        .hash(&mut h);
    material
        .anisotropy
        .map(|f| (f32_bits(f.strength), f32_bits(f.rotation)))
        .hash(&mut h);
    material
        .iridescence
        .map(|f| {
            (
                f32_bits(f.factor),
                f32_bits(f.ior),
                f32_bits(f.thickness_min),
                f32_bits(f.thickness_max),
            )
        })
        .hash(&mut h);
    material
        .toon
        .map(|f| {
            (
                (
                    f.shade_color.map(f32_bits),
                    f32_bits(f.shading_shift),
                    f32_bits(f.shading_toony),
                    f32_bits(f.gi_equalization),
                    f.matcap_color.map(f32_bits),
                    f.rim_color.map(f32_bits),
                    f32_bits(f.rim_fresnel_power),
                    f32_bits(f.rim_lift),
                    f32_bits(f.rim_lighting_mix),
                ),
                (
                    f.outline_width_mode,
                    f32_bits(f.outline_width),
                    f.outline_color.map(f32_bits),
                    f32_bits(f.outline_lighting_mix),
                    f.transparent_with_z_write,
                    f.render_queue_offset,
                    f32_bits(f.uv_animation_scroll_x),
                    f32_bits(f.uv_animation_scroll_y),
                    f32_bits(f.uv_animation_rotation),
                ),
            )
        })
        .hash(&mut h);
    if let Some(physics) = material.physics {
        physics_bits(physics).hash(&mut h);
    }
    material.bindings.len().hash(&mut h);
    for b in &material.bindings {
        work.tick(1)?;
        (
            b.texture,
            b.role,
            b.blend_op,
            b.uv_set,
            b.swizzle,
            b.color_interpretation,
        )
            .hash(&mut h);
        let t = b.transform;
        (
            t.offset.to_array().map(f32_bits),
            f32_bits(t.rotation),
            t.scale.to_array().map(f32_bits),
            t.pivot.to_array().map(f32_bits),
            f32_bits(b.strength),
        )
            .hash(&mut h);
    }
    Ok(h.finish())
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
        || a.physics.map(physics_bits) != b.physics.map(physics_bits)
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
