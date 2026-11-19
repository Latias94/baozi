//! Global schema/reference hooks. Selected interpretation remains in parser contracts.

use baozi_import::ParseContext;

use super::mesh_encoding::{
    MeshAttributeUse, MeshEncodingClass, mesh_attribute_encoding, optional_morph_semantic,
};
use super::schema as s;
use crate::GltfFailure;
use baozi_import::{ImportWorkClass, MeteredVec, ParseResult};
use std::cmp::Ordering;

const KHR_ANIMATION_POINTER: &str = "KHR_animation_pointer";

pub(super) fn validate(ctx: &mut ParseContext<'_, '_>, root: &s::Tables<'_>) -> ParseResult<bool> {
    let (has_quantization, animation_pointer_required) = extensions(ctx, root)?;
    let fail = |reason, ctx: &mut ParseContext<'_, '_>| {
        ctx.format_failure(GltfFailure::invalid_document(reason))
    };
    let reference =
        |id: s::Index, count: usize, ctx: &mut ParseContext<'_, '_>| -> ParseResult<()> {
            let valid = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                id.value() < count
            };
            if valid {
                Ok(())
            } else {
                Err(fail("glTF core reference is out of range", ctx))
            }
        };
    if let Some(id) = root.scene {
        reference(id, root.scenes.len(), ctx)?;
    }
    for scene in &root.scenes {
        for &id in &scene.nodes {
            reference(id, root.nodes.len(), ctx)?;
        }
    }

    for node_index in 0..root.nodes.len() {
        let node = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            &root.nodes[node_index]
        };
        for &id in &node.children {
            reference(id, root.nodes.len(), ctx)?;
        }
        if let Some(id) = node.mesh {
            reference(id, root.meshes.len(), ctx)?;
        }
        if let Some(id) = node.skin {
            reference(id, root.skins.len(), ctx)?;
        }
        if let Some(id) = node.camera {
            reference(id, root.cameras.len(), ctx)?;
        }
    }
    for view in &root.buffer_views {
        reference(view.buffer, root.buffers.len(), ctx)?;
    }
    for index in 0..root.accessors.len() {
        let accessor = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            &root.accessors[index]
        };
        if accessor.count == 0 {
            return Err(ctx.format_failure(GltfFailure::invalid_accessor(
                Some(index),
                "accessor count must be positive",
            )));
        }
        if accessor.buffer_view.is_none() && accessor.byte_offset.is_some() {
            return Err(ctx.format_failure(GltfFailure::invalid_accessor(
                Some(index),
                "accessor without bufferView must not define byteOffset",
            )));
        }
        if let Some(id) = accessor.buffer_view {
            reference(id, root.buffer_views.len(), ctx)?;
        }
        if let Some(sparse) = &accessor.sparse {
            reference(sparse.indices.buffer_view, root.buffer_views.len(), ctx)?;
            reference(sparse.values.buffer_view, root.buffer_views.len(), ctx)?;
        }
    }
    for mesh in &root.meshes {
        for primitive_index in 0..mesh.primitives.len() {
            let primitive = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                &mesh.primitives[primitive_index]
            };
            let attributes = root.attributes(&primitive.attributes);
            for (semantic, id) in attributes.iter() {
                reference(id, root.accessors.len(), ctx)?;
                require_quantization(
                    ctx,
                    root,
                    id,
                    MeshAttributeUse::Base(semantic.clone()),
                    has_quantization,
                )?;
            }
            if let Some(id) = primitive.indices {
                reference(id, root.accessors.len(), ctx)?;
            }
            if let Some(id) = primitive.material {
                reference(id, root.materials.len(), ctx)?;
            }
            if let Some(position) = attributes.get(&s::mesh::Semantic::Positions) {
                let accessor = &root.accessors[position.value()];
                if accessor.min.is_none_or(|bounds| bounds.len != 3)
                    || accessor.max.is_none_or(|bounds| bounds.len != 3)
                {
                    return Err(ctx.format_failure(GltfFailure::invalid_accessor(
                        Some(position.value()),
                        "glTF POSITION accessor requires numeric VEC3 min and max",
                    )));
                }
            }
            if let Some(targets) = &primitive.targets {
                for target_index in 0..targets.len() {
                    let target = {
                        ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                        &targets[target_index]
                    };
                    for (semantic, id) in [
                        (s::mesh::Semantic::Positions, target.positions),
                        (s::mesh::Semantic::Normals, target.normals),
                        (s::mesh::Semantic::Tangents, target.tangents),
                    ] {
                        let Some(id) = id else { continue };
                        reference(id, root.accessors.len(), ctx)?;
                        require_quantization(
                            ctx,
                            root,
                            id,
                            MeshAttributeUse::Morph(semantic),
                            has_quantization,
                        )?;
                    }
                    for (name, id) in &target.other_attributes.0 {
                        reference(*id, root.accessors.len(), ctx)?;
                        let semantic = {
                            ctx.charge_batch([(ImportWorkClass::WorkUnits, name.len() as u64)])?;
                            optional_morph_semantic(name.as_str())
                        };
                        if let Some(semantic) = semantic {
                            require_quantization(
                                ctx,
                                root,
                                *id,
                                MeshAttributeUse::Morph(semantic),
                                has_quantization,
                            )?;
                        }
                    }
                }
            }
        }
    }
    for skin_index in 0..root.skins.len() {
        let skin = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            &root.skins[skin_index]
        };
        for &id in &skin.joints {
            reference(id, root.nodes.len(), ctx)?;
        }
        if let Some(id) = skin.skeleton {
            reference(id, root.nodes.len(), ctx)?;
        }
        if let Some(id) = skin.inverse_bind_matrices {
            reference(id, root.accessors.len(), ctx)?;
        }
    }
    for material_index in 0..root.materials.len() {
        let material = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            &root.materials[material_index]
        };
        for info in [
            &material.pbr_metallic_roughness.base_color_texture,
            &material.pbr_metallic_roughness.metallic_roughness_texture,
            &material.normal_texture,
            &material.occlusion_texture,
            &material.emissive_texture,
        ]
        .into_iter()
        .flatten()
        {
            reference(info.index, root.textures.len(), ctx)?;
        }
    }
    for texture in &root.textures {
        if let Some(id) = texture.source {
            reference(id, root.images.len(), ctx)?;
        }
        if let Some(id) = texture.sampler {
            reference(id, root.samplers.len(), ctx)?;
        }
    }
    for image_index in 0..root.images.len() {
        let image = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            &root.images[image_index]
        };
        if let Some(id) = image.buffer_view {
            reference(id, root.buffer_views.len(), ctx)?;
        }
    }
    let mut has_pointer_target = false;
    for animation_index in 0..root.animations.len() {
        let animation = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            &root.animations[animation_index]
        };
        for sampler in &animation.samplers {
            reference(sampler.input, root.accessors.len(), ctx)?;
            reference(sampler.output, root.accessors.len(), ctx)?;
        }
        for channel in &animation.channels {
            reference(channel.sampler, animation.samplers.len(), ctx)?;
            match channel.target {
                s::animation::Target::Core {
                    node: Some(node),
                    path,
                } => {
                    reference(node, root.nodes.len(), ctx)?;
                    if root.nodes[node.value()].matrix.is_some()
                        && !matches!(path, s::animation::Property::MorphTargetWeights)
                    {
                        return Err(fail(
                            "glTF TRS animation targets a matrix-authored node",
                            ctx,
                        ));
                    }
                }
                s::animation::Target::Core { node: None, .. } => {}
                s::animation::Target::Pointer => has_pointer_target = true,
            }
        }
    }
    if animation_pointer_required {
        return Err(ctx.format_failure(unsupported_required(KHR_ANIMATION_POINTER)));
    }
    if has_pointer_target {
        for name in &root.extensions_used {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            if name.as_str() == KHR_ANIMATION_POINTER {
                return Ok(has_quantization);
            }
        }
        return Err(fail(
            "glTF KHR_animation_pointer must be declared in extensionsUsed",
            ctx,
        ));
    }
    Ok(has_quantization)
}

fn require_quantization(
    ctx: &mut ParseContext<'_, '_>,
    root: &s::Tables<'_>,
    id: s::Index,
    usage: MeshAttributeUse,
    has_quantization: bool,
) -> ParseResult<()> {
    let accessor = &root.accessors[id.value()];
    if mesh_attribute_encoding(&usage, accessor.component_type, accessor.normalized).is_some_and(
        |encoding| {
            encoding.class == MeshEncodingClass::Quantization
                && encoding.dimensions.contains(&accessor.type_)
        },
    ) && !has_quantization
    {
        return Err(ctx.format_failure(GltfFailure::invalid_document(format_args!(
            "integer {} accessor requires KHR_mesh_quantization in extensionsUsed and extensionsRequired",
            usage.label(),
        ))));
    }
    Ok(())
}

fn extensions(ctx: &mut ParseContext<'_, '_>, root: &s::Tables<'_>) -> ParseResult<(bool, bool)> {
    let used = sorted_names(ctx, &root.extensions_used, "extensionsUsed")?;
    let required = sorted_names(ctx, &root.extensions_required, "extensionsRequired")?;
    let mut animation_pointer_required = false;
    for &name in required.as_slice() {
        if !contains_name(ctx, used.as_slice(), name)? {
            return Err(
                ctx.format_failure(GltfFailure::invalid_document(format_args!(
                    "required extension {name:?} missing from extensionsUsed"
                ))),
            );
        }
        if !super::is_supported_extension(name) {
            if name == KHR_ANIMATION_POINTER {
                // Its target envelope and core references still need the global checks.
                animation_pointer_required = true;
            } else {
                return Err(ctx.format_failure(unsupported_required(name)));
            }
        }
    }
    let amount = u64::from(usize::BITS) * 2;

    let (has_quantization, required_quantization) = {
        ctx.charge_batch([(ImportWorkClass::WorkUnits, amount)])?;
        {
            let has_quantization = used
                .as_slice()
                .binary_search(&super::KHR_MESH_QUANTIZATION)
                .is_ok();
            let required_quantization = !has_quantization
                || required
                    .as_slice()
                    .binary_search(&super::KHR_MESH_QUANTIZATION)
                    .is_ok();
            (has_quantization, required_quantization)
        }
    };
    if !required_quantization {
        return Err(ctx.format_failure(GltfFailure::invalid_document(
            "KHR_mesh_quantization in extensionsUsed must also be in extensionsRequired",
        )));
    }
    Ok((has_quantization, animation_pointer_required))
}

fn unsupported_required(name: &str) -> GltfFailure {
    GltfFailure::unsupported(
        "required-extension",
        format_args!("glTF required extension {name:?} is not supported"),
    )
}

fn contains_name(ctx: &mut ParseContext<'_, '_>, names: &[&str], name: &str) -> ParseResult<bool> {
    (|| {
        let mut left = 0;
        let mut right = names.len();
        while left < right {
            let middle = left + (right - left) / 2;
            match compare_names(ctx, names[middle], name)? {
                Ordering::Less => left = middle + 1,
                Ordering::Greater => right = middle,
                Ordering::Equal => return Ok(true),
            }
        }
        Ok(false)
    })()
}

fn sorted_names<'scope, 'document>(
    ctx: &mut ParseContext<'scope, '_>,
    names: &'document [s::Text<'_>],
    field: &'static str,
) -> ParseResult<MeteredVec<'scope, &'document str>> {
    let mut sorted = ctx.vec("gltf-document-extension-names");
    ctx.reserve(&mut sorted, names.len())?;

    for (index, name) in names.iter().enumerate() {
        let name = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            name.as_str()
        };
        if name.is_empty() {
            return Err(
                ctx.format_failure(GltfFailure::invalid_document(format_args!(
                    "glTF {field} entry {index} has an empty extension name"
                ))),
            );
        }
        sorted.try_push_reserved(name)?;
    }
    if sorted.len() > 1 {
        {
            let mut comparisons = 0usize;
            sorted.try_sort_unstable_by(|a, b| -> ParseResult<_> {
                if comparisons.is_multiple_of(baozi_import::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS) {
                    ctx.poll()?;
                }
                let ordering = compare_names(ctx, a, b)?;
                comparisons += 1;
                Ok(ordering)
            })?;
        };
    }
    for pair in sorted.as_slice().windows(2) {
        let ordering = { compare_names(ctx, pair[0], pair[1]) }?;
        if ordering == Ordering::Equal {
            return Err(
                ctx.format_failure(GltfFailure::invalid_document(format_args!(
                    "glTF {field} contains duplicate extension {:?}",
                    pair[1]
                ))),
            );
        }
    }
    Ok(sorted)
}

fn compare_names(ctx: &mut ParseContext<'_, '_>, left: &str, right: &str) -> ParseResult<Ordering> {
    const CHUNK: usize = crate::parser::BYTE_POLL_INTERVAL / 2;
    let shared = left.len().min(right.len());
    for start in (0..shared).step_by(CHUNK) {
        let end = (start + CHUNK).min(shared);
        ctx.charge(ImportWorkClass::WorkUnits, (end - start) as u64)?;
        for index in start..end {
            let ordering = left.as_bytes()[index].cmp(&right.as_bytes()[index]);
            #[cfg(test)]
            crate::control_tests::extension_pair_completed(index + 1);
            if ordering != Ordering::Equal {
                return Ok(ordering);
            }
        }
    }
    ctx.charge(ImportWorkClass::WorkUnits, 1)?;
    Ok(left.len().cmp(&right.len()))
}
