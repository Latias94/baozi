//! Canonical authoring from glTF descriptors and borrowed numerical sources.

use super::{
    Result, accessor::AttributeSource, authoring_u32, gltf_parse_error, model::*, morph,
    poll_parser_loop, source_profile, to_u64, uri,
};
use crate::{FORMAT_ID, GltfFailure};
use baozi_import::ImportWorkClass;
use baozi_import::ParseContext;
use baozi_import::authoring::*;

#[cfg(test)]
mod tests;

pub(super) fn submit<'session>(
    context: &mut ParseContext<'session, '_>,
    model: &NormalizedGltf<'session, '_>,
) -> Result<()> {
    let NormalizedGltf {
        sources: selected_sources,
        appearance: appearance_storage,
        geometry: geometry_storage,
        cameras,
        lights,
        nodes,
        skins,
        instance_deformations,
        buffers,
        external_images,
        animations: animation_storage,
        morphs: morph_storage,
    } = model;
    let origin_resource_count = buffers
        .external_resource_count()
        .checked_add(external_images.values.len())
        .and_then(|count| count.checked_add(1))
        .ok_or_else(|| context.allocation_failure("gltf-profile-resource-count"))?;
    // Each descriptor layer borrows stable outer storage from the preceding layer.
    // Submission borrows the complete descriptor layers for one synchronous call.
    let (
        images,
        bindings,
        materials,
        logical_meshes,
        primitives,
        attributes,
        mesh_instances,
        skin_authoring,
        logical_morphs,
        morph_deltas,
        has_influences,
    ) = {
        let ctx = &mut *context;
        let mut images = ctx.vec("gltf-complete-batch-images");
        ctx.reserve(&mut images, appearance_storage.images.len())?;
        for image_batch in appearance_storage
            .images
            .as_slice()
            .chunks(super::GEOMETRY_POLL_INTERVAL)
        {
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(image_batch.len()))?;
            for image in image_batch {
                let media_type = image
                    .media_type
                    .as_ref()
                    .map_or(Presence::Absent, Presence::Present);
                let authored = match &image.payload {
                    ImagePayloadStorage::Encoded(index) => {
                        let bytes = appearance_storage
                            .encoded_image_payloads
                            .as_slice()
                            .get(*index)
                            .ok_or_else(|| {
                                gltf_parse_error("glTF encoded image payload map is incomplete")
                            })?;
                        ImageAuthoring::encoded(bytes.as_slice(), media_type)
                    }
                    ImagePayloadStorage::SessionResource(resource) => {
                        ImageAuthoring::session_resource(*resource, media_type)
                    }
                };
                images.try_push_reserved(authored)?;
            }
        }

        let mut bindings = ctx.vec("gltf-complete-batch-material-bindings");
        ctx.reserve(&mut bindings, appearance_storage.bindings.len())?;
        for binding_batch in appearance_storage
            .bindings
            .as_slice()
            .chunks(super::GEOMETRY_POLL_INTERVAL)
        {
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(binding_batch.len()))?;
            for binding in binding_batch {
                let authored = MaterialBindingAuthoring::try_from_parts(
                    binding.texture,
                    binding.role,
                    binding.uv_set,
                    binding.channel_mapping,
                    binding.color_interpretation,
                    binding.transform,
                    binding.strength,
                    binding.blend,
                    Some(&binding.source_key),
                )
                .map_err(|_| gltf_parse_error("glTF texture binding semantics are invalid"))?;
                bindings.try_push_reserved(authored)?;
            }
        }

        let mut materials = ctx.vec("gltf-complete-batch-materials");
        ctx.reserve(&mut materials, appearance_storage.materials.len())?;
        for material_batch in appearance_storage
            .materials
            .as_slice()
            .chunks(super::GEOMETRY_POLL_INTERVAL)
        {
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(material_batch.len()))?;
            for material in material_batch {
                let mut authored = MaterialAuthoring::try_from_parts(
                    material.bindings,
                    material.shading_model,
                    material.alpha_mode,
                    material.double_sided,
                    material.factors,
                )
                .map_err(|_| gltf_parse_error("glTF material semantics are invalid"))?;
                if let Some(name) = material.name.as_ref() {
                    authored = authored.with_name(name.as_str());
                }
                materials.try_push_reserved(authored)?;
            }
        }

        let mut logical_meshes = ctx.vec("gltf-complete-batch-logical-meshes");
        let mut primitives = ctx.vec("gltf-complete-batch-primitives");
        let mut attributes = ctx.vec("gltf-complete-batch-attributes");
        let mut has_influences = false;
        let mut primitive_count = 0usize;
        let mut attribute_count = 0usize;
        for mesh_batch in geometry_storage
            .logical_meshes
            .as_slice()
            .chunks(super::GEOMETRY_POLL_INTERVAL)
        {
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(mesh_batch.len()))?;
            for mesh in mesh_batch {
                primitive_count = primitive_count
                    .checked_add(mesh.primitives.len())
                    .ok_or_else(|| ctx.allocation_failure("gltf-complete-batch-primitive-count"))?;
                for primitive_batch in mesh
                    .primitives
                    .as_slice()
                    .chunks(super::GEOMETRY_POLL_INTERVAL)
                {
                    ctx.charge(ImportWorkClass::WorkUnits, to_u64(primitive_batch.len()))?;
                    for primitive in primitive_batch {
                        has_influences |= !primitive.influences.is_empty();
                        attribute_count = attribute_count
                            .checked_add(primitive.attributes.len())
                            .ok_or_else(|| {
                            ctx.allocation_failure("gltf-complete-batch-attribute-count")
                        })?;
                    }
                }
            }
        }
        ctx.reserve(&mut logical_meshes, geometry_storage.logical_meshes.len())?;
        ctx.reserve(&mut primitives, primitive_count)?;
        ctx.reserve(&mut attributes, attribute_count)?;
        for mesh_batch in geometry_storage
            .logical_meshes
            .as_slice()
            .chunks(super::GEOMETRY_POLL_INTERVAL)
        {
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(mesh_batch.len()))?;
            for mesh in mesh_batch {
                let primitive_offset = authoring_u32(
                    ctx,
                    primitives.len(),
                    "gltf-complete-batch-primitive-offset",
                )?;
                for primitive_batch in mesh
                    .primitives
                    .as_slice()
                    .chunks(super::GEOMETRY_POLL_INTERVAL)
                {
                    ctx.charge(ImportWorkClass::WorkUnits, to_u64(primitive_batch.len()))?;
                    for primitive in primitive_batch {
                        let attribute_offset = authoring_u32(
                            ctx,
                            attributes.len(),
                            "gltf-complete-batch-attribute-offset",
                        )?;
                        for attribute_batch in primitive
                            .attributes
                            .as_slice()
                            .chunks(super::GEOMETRY_POLL_INTERVAL)
                        {
                            ctx.charge(ImportWorkClass::WorkUnits, to_u64(attribute_batch.len()))?;
                            for attribute in attribute_batch {
                                let source = geometry_storage
                                    .bindings
                                    .attributes
                                    .as_slice()
                                    .get(attribute.source)
                                    .ok_or_else(|| {
                                        gltf_parse_error(
                                            "glTF attribute binding table is incomplete",
                                        )
                                    })?;
                                let mut authored = match source {
                                    AttributeSource::F32(source) => {
                                        GeometryAttributeAuthoring::f32_source(
                                            attribute.semantic.clone(),
                                            AttributeDomain::Vertex,
                                            attribute.lanes,
                                            attribute.logical_count,
                                            source,
                                        )
                                    }
                                    AttributeSource::U32(source) => {
                                        GeometryAttributeAuthoring::u32_source(
                                            attribute.semantic.clone(),
                                            AttributeDomain::Vertex,
                                            attribute.lanes,
                                            attribute.logical_count,
                                            source,
                                        )
                                    }
                                };
                                if let Some(source_origin) = attribute.source_origin {
                                    authored = authored.with_source_origin(
                                        SourceIdentityLocalId::new(selected_sources.source_index(
                                            ctx,
                                            origin_resource_count,
                                            source_profile::entity(
                                                crate::source_map::SourceEntityKind::Accessor,
                                                None,
                                                source_origin as usize,
                                            ),
                                        )?),
                                    );
                                }
                                if attribute.semantic == AttributeSemantic::Tangent {
                                    // glTF defines bitangent reconstruction without identifying the
                                    // construction algorithm.
                                    authored =
                                        authored.with_tangent_conventions(TangentConventions {
                                            basis: TangentBasisConvention::Unknown,
                                            encoding: TangentHandednessEncoding::SignInW,
                                        });
                                }
                                attributes.try_push_reserved(authored)?;
                            }
                        }
                        let mut authored: GeometryPrimitiveAuthoring<'_, GltfFailure> =
                            GeometryPrimitiveAuthoring::new(
                                primitive.topology,
                                Presence::Absent,
                                primitive.material_assignment,
                                AuthoringRange::new(
                                    attribute_offset,
                                    authoring_u32(
                                        ctx,
                                        primitive.attributes.len(),
                                        "gltf-complete-batch-attribute-count",
                                    )?,
                                ),
                            );
                        if let Some((count, index)) = &primitive.indices {
                            let source = geometry_storage
                                .bindings
                                .indices
                                .as_slice()
                                .get(*index)
                                .ok_or_else(|| {
                                gltf_parse_error("glTF index binding table is incomplete")
                            })?;
                            authored = authored.with_indices_source(*count, source);
                        }
                        primitives.try_push_reserved(authored)?;
                    }
                }
                let mut authored = GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
                    primitive_offset,
                    authoring_u32(
                        ctx,
                        mesh.primitives.len(),
                        "gltf-complete-batch-logical-mesh-primitive-count",
                    )?,
                ));
                if let Some(name) = mesh.name.as_ref() {
                    authored = authored.with_name(name.as_str());
                }
                logical_meshes.try_push_reserved(authored)?;
            }
        }

        let mut mesh_instances = ctx.vec("gltf-complete-batch-mesh-instances");
        ctx.reserve(&mut mesh_instances, nodes.mesh_instances.len())?;
        for instance_batch in nodes
            .mesh_instances
            .as_slice()
            .chunks(super::GEOMETRY_POLL_INTERVAL)
        {
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(instance_batch.len()))?;
            for instance in instance_batch {
                mesh_instances.try_push_reserved(instance.authored)?;
            }
        }

        let mut skin_authoring = ctx.vec("gltf-complete-batch-skins");
        ctx.reserve(&mut skin_authoring, skins.skins.len())?;
        for skin_batch in skins.skins.as_slice().chunks(super::GEOMETRY_POLL_INTERVAL) {
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(skin_batch.len()))?;
            for skin in skin_batch {
                let name = skin
                    .name
                    .as_ref()
                    .map_or(Presence::Absent, |name| Presence::Present(name.as_str()));
                let skeleton_root = skin
                    .skeleton_root
                    .map_or(Presence::Absent, Presence::Present);
                skin_authoring.try_push_reserved(SkinAuthoring::new(
                    name,
                    skin.joints.as_slice(),
                    skin.inverse_bind_matrices.as_slice(),
                    skeleton_root,
                    SkinMatrixSpaces::canonical(),
                ))?;
            }
        }

        let mut logical_morphs = ctx.vec("gltf-complete-batch-logical-morphs");
        if morph_storage.logical_meshes.len() != logical_meshes.len()
            || morph_storage.primitives.len() != primitives.len()
        {
            return Err(gltf_parse_error("glTF morph tables disagree with geometry"));
        }

        if !morph_storage.definitions.is_empty() {
            ctx.reserve(&mut logical_morphs, logical_meshes.len())?;
            for mesh_batch in morph_storage
                .logical_meshes
                .as_slice()
                .chunks(super::GEOMETRY_POLL_INTERVAL)
            {
                ctx.charge(ImportWorkClass::WorkUnits, to_u64(mesh_batch.len()))?;
                for mesh in mesh_batch {
                    logical_morphs.try_push_reserved(LogicalMorphAuthoring::new(
                        mesh.definitions,
                        mesh.weights.as_slice(),
                    ))?;
                }
            }
        }
        let mut morph_deltas = ctx.vec("gltf-complete-batch-morph-deltas");
        ctx.reserve(&mut morph_deltas, morph_storage.deltas.len())?;
        for delta in morph_storage.deltas.as_slice() {
            let authored = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                morph::delta_authoring(delta)
            };
            morph_deltas.try_push_reserved(authored)?;
        }
        (
            images,
            bindings,
            materials,
            logical_meshes,
            primitives,
            attributes,
            mesh_instances,
            skin_authoring,
            logical_morphs,
            morph_deltas,
            has_influences,
        )
    };

    let morph_targets = {
        let ctx = &mut *context;
        let mut morph_targets = ctx.vec("gltf-complete-batch-morph-targets");
        ctx.reserve(&mut morph_targets, morph_storage.targets.len())?;

        for target in morph_storage.targets.as_slice() {
            let authored = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                morph::target_authoring(target, morph_deltas.as_slice())
            };
            morph_targets.try_push_reserved(authored)?;
        }
        morph_targets
    };

    let primitive_deformations = {
        let ctx = &mut *context;
        let mut primitive_deformations = ctx.vec("gltf-complete-batch-primitive-deformations");
        if has_influences || !morph_targets.is_empty() {
            ctx.reserve(&mut primitive_deformations, primitives.len())?;
            for mesh in geometry_storage.logical_meshes.as_slice() {
                for batch in mesh
                    .primitives
                    .as_slice()
                    .chunks(super::GEOMETRY_POLL_INTERVAL)
                {
                    ctx.charge(ImportWorkClass::WorkUnits, to_u64(batch.len()))?;
                    for primitive in batch {
                        let influences = if primitive.influences.is_empty() {
                            Presence::Absent
                        } else {
                            Presence::Present(InfluenceRowsAuthoring::new(
                                primitive.influence_offsets.as_slice(),
                                primitive.influences.as_slice(),
                            ))
                        };
                        let range = morph_storage
                            .primitives
                            .as_slice()
                            .get(primitive_deformations.len())
                            .ok_or_else(|| {
                                gltf_parse_error("glTF primitive morph target range is missing")
                            })?;
                        let targets =
                            morph_targets.as_slice().get(range.clone()).ok_or_else(|| {
                                gltf_parse_error("glTF primitive morph target range is invalid")
                            })?;
                        primitive_deformations.try_push_reserved(
                            PrimitiveDeformationAuthoring::new(influences, targets),
                        )?;
                    }
                }
            }
        }

        primitive_deformations
    };

    let appearance = AppearanceAuthoringBatch::new(
        images.as_slice(),
        appearance_storage.samplers.as_slice(),
        appearance_storage.textures.as_slice(),
        bindings.as_slice(),
        materials.as_slice(),
    );
    let geometry = GeometryAuthoringBatch::new(
        logical_meshes.as_slice(),
        primitives.as_slice(),
        attributes.as_slice(),
        mesh_instances.as_slice(),
    );
    let mesh_instance_deformations = {
        let ctx = &mut *context;
        let mut mesh_instance_deformations = ctx.vec("gltf-complete-batch-instance-deformations");
        let mut has_deformations = false;
        for batch in instance_deformations
            .as_slice()
            .chunks(super::GEOMETRY_POLL_INTERVAL)
        {
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(batch.len()))?;
            if batch.iter().any(|instance| {
                matches!(instance.skin, Presence::Present(_)) || instance.weights.is_some()
            }) {
                has_deformations = true;
                break;
            }
        }
        if has_deformations {
            ctx.reserve(&mut mesh_instance_deformations, instance_deformations.len())?;
            for batch in instance_deformations
                .as_slice()
                .chunks(super::GEOMETRY_POLL_INTERVAL)
            {
                ctx.charge(ImportWorkClass::WorkUnits, to_u64(batch.len()))?;
                for instance in batch {
                    mesh_instance_deformations.try_push_reserved(
                        MeshInstanceDeformationAuthoring::new(
                            instance.skin,
                            instance
                                .weights
                                .as_ref()
                                .map_or(Presence::Absent, |weights| {
                                    Presence::Present(weights.as_slice())
                                }),
                        ),
                    )?;
                }
            }
        }
        mesh_instance_deformations
    };

    let deformation = DeformationAuthoringBatch::new(
        skin_authoring.as_slice(),
        morph_storage.definitions.as_slice(),
        logical_morphs.as_slice(),
        primitive_deformations.as_slice(),
        mesh_instance_deformations.as_slice(),
    );
    // The asset front is +Z; camera-local viewing axes are a separate declaration.
    let scene_space = SceneSpace {
        handedness: Handedness::Right,
        up_axis: Axis::PositiveY,
        front_axis: Axis::PositiveZ,
        unit_scale_to_meters: Some(1.0),
        front_face_winding: FrontFaceWinding::CounterClockwise,
        uv_origin: UvOrigin::UpperLeft,
    };
    let spatial = SpatialAuthoringBatch::new(
        &scene_space,
        cameras.authored.as_slice(),
        lights.authored.as_slice(),
    );
    let authored_nodes = {
        let ctx = &mut *context;
        let mut authored_nodes = ctx.vec("gltf-complete-batch-nodes");
        ctx.reserve(&mut authored_nodes, nodes.nodes.len())?;
        if nodes.names.len() != nodes.nodes.len() {
            return Err(gltf_parse_error(
                "glTF normalized node names are incomplete",
            ));
        }

        for (node, name) in nodes.nodes.as_slice().iter().zip(nodes.names.as_slice()) {
            let node = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                {
                    name.as_ref()
                        .map_or(*node, |name| node.with_name(name.as_str()))
                }
            };
            authored_nodes.try_push_reserved(node)?;
        }
        authored_nodes
    };

    let node_batch = NodeAuthoringBatch::new(
        Presence::Present(nodes.roots.as_slice()),
        authored_nodes.as_slice(),
    );
    let primary_identity = {
        let ctx = &mut *context;
        let argument_0 = ctx.source().as_str();
        uri::profile_identity(ctx, argument_0)
    }?;
    let (resource_count, resources, snapshots, locators) = {
        let ctx = &mut *context;
        let resource_count = buffers
            .external_resource_count()
            .checked_add(external_images.values.len())
            .and_then(|count| count.checked_add(1))
            .ok_or_else(|| ctx.allocation_failure("gltf-profile-resource-count"))?;
        let mut resources = ctx.vec("gltf-complete-batch-resources");
        let mut snapshots = ctx.vec("gltf-complete-batch-resource-snapshots");
        let mut locators = ctx.vec("gltf-complete-batch-source-locators");
        ctx.reserve(&mut resources, resource_count)?;
        ctx.reserve(&mut snapshots, resource_count)?;
        ctx.reserve(&mut locators, resource_count - 1)?;
        resources.try_push_reserved(ObservedResourceAuthoring::session_opaque(
            primary_identity.value(),
            SessionOpaqueReason::CallerLabel,
        ))?;
        snapshots.try_push_reserved(ResourceSnapshotAuthoring::absent())?;
        for (buffer_index, identity) in buffers.external_resources() {
            resources.try_push_reserved(ObservedResourceAuthoring::session_opaque(
                identity,
                SessionOpaqueReason::UnregisteredResolver,
            ))?;
            snapshots.try_push_reserved(ResourceSnapshotAuthoring::absent())?;
            locators.try_push_reserved(SourceObjectLocator::indexed(
                SourceObjectKind::Buffer,
                u64::try_from(buffer_index)
                    .map_err(|_| ctx.allocation_failure("gltf-profile-buffer-locator"))?,
            ))?;
        }
        for resource in external_images.values.as_slice() {
            resources.try_push_reserved(ObservedResourceAuthoring::session_opaque(
                resource.identity.value(),
                SessionOpaqueReason::UnregisteredResolver,
            ))?;
            snapshots.try_push_reserved(ResourceSnapshotAuthoring::snapshotted(
                resource.snapshot.bytes(),
            ))?;
            locators.try_push_reserved(SourceObjectLocator::indexed(
                SourceObjectKind::Image,
                u64::try_from(resource.image_index)
                    .map_err(|_| ctx.allocation_failure("gltf-profile-image-locator"))?,
            ))?;
        }

        (resource_count, resources, snapshots, locators)
    };

    let format = {
        let _ctx = &mut *context;
        FormatId::new(FORMAT_ID)
            .map_err(|_| gltf_parse_error("static glTF format identity is invalid"))
    }?;
    let source_identities = {
        let ctx = &mut *context;
        let mut source_identities = ctx.vec("gltf-complete-batch-source-identities");
        let source_count = resource_count
            .checked_add(selected_sources.entries().len() - 1)
            .ok_or_else(|| ctx.allocation_failure("gltf-profile-source-count"))?;
        ctx.reserve(&mut source_identities, source_count)?;
        let document_locator = &selected_sources
            .required(ctx, source_profile::DOCUMENT)?
            .locator;
        for index in 0..resource_count {
            poll_parser_loop(ctx, index)?;
            ctx.charge(ImportWorkClass::WorkUnits, 1)?;
            let local = authoring_u32(ctx, index, "gltf-profile-source-identity")?;
            let locator = if index == 0 {
                document_locator
            } else {
                locators.as_slice().get(index - 1).ok_or_else(|| {
                    gltf_parse_error("glTF profile source locator table is incomplete")
                })?
            };
            source_identities.try_push_reserved(SourceIdentityAuthoring::new(
                ResourceIdentityLocalId::new(local),
                &format,
                locator,
            ))?;
            #[cfg(test)]
            crate::control_tests::resource_source_completed(index + 1);
        }
        for (index, source) in selected_sources.entries().iter().skip(1).enumerate() {
            poll_parser_loop(ctx, index)?;
            ctx.charge(ImportWorkClass::WorkUnits, 1)?;
            source_identities.try_push_reserved(SourceIdentityAuthoring::new(
                ResourceIdentityLocalId::new(0),
                &format,
                &source.locator,
            ))?;
        }
        source_identities
    };

    let (source_name_key, extras_media_type) = {
        let _ctx = &mut *context;
        let source_name_key = NamespacedName::new("org.baozi.gltf:source-name")
            .map_err(|_| gltf_parse_error("static glTF metadata key is invalid"))?;
        let extras_media_type = ExtensionMediaType::new(super::extras::MEDIA_TYPE)
            .map_err(|_| gltf_parse_error("static glTF extras media type is invalid"))?;
        (source_name_key, extras_media_type)
    };
    let metadata = {
        let ctx = &mut *context;
        let mut metadata = ctx.vec("gltf-complete-batch-metadata");

        for extras in selected_sources.extras() {
            let source_id = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                extras.source
            };
            // Exact payload bytes belong to their original source declaration.
            let source = selected_sources.source_index(ctx, resource_count, source_id)?;
            {
                let value = MetadataAuthoringEntry::for_source(
                    SourceIdentityLocalId::new(source),
                    &extras.key,
                    ExtensionValueRef::Bytes {
                        media_type: &extras_media_type,
                        payload: extras.bytes(ctx)?,
                    },
                );
                ctx.push(&mut metadata, value)
            }?;
        }
        for (index, name) in cameras.names.as_slice().iter().enumerate() {
            if let Some(name) = name {
                {
                    let value = MetadataAuthoringEntry::new(
                        ProfileOwner::Camera(authoring_u32(ctx, index, "gltf-metadata-camera")?),
                        &source_name_key,
                        ExtensionValueRef::String(name.as_str()),
                    );
                    ctx.push(&mut metadata, value)
                }?;
            }
        }
        for (owner, names) in [
            (
                ProfileOwner::Light as fn(u32) -> ProfileOwner,
                lights.names.as_slice(),
            ),
            (
                ProfileOwner::Image as fn(u32) -> ProfileOwner,
                appearance_storage.image_names.as_slice(),
            ),
            (
                ProfileOwner::Sampler as fn(u32) -> ProfileOwner,
                appearance_storage.sampler_names.as_slice(),
            ),
            (
                ProfileOwner::Texture as fn(u32) -> ProfileOwner,
                appearance_storage.texture_names.as_slice(),
            ),
        ] {
            for (index, name) in names.iter().enumerate() {
                let name = {
                    ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                    name.as_ref()
                };
                if let Some(name) = name {
                    {
                        let value = MetadataAuthoringEntry::new(
                            owner(authoring_u32(ctx, index, "gltf-metadata-source-name")?),
                            &source_name_key,
                            ExtensionValueRef::String(name.as_str()),
                        );
                        ctx.push(&mut metadata, value)
                    }?;
                }
            }
        }

        metadata
    };

    let profile = ProfileAuthoringBatch::new(
        resources.as_slice(),
        source_identities.as_slice(),
        MetadataAuthoringBatch::new(metadata.as_slice()),
    )
    .with_source_origins(selected_sources.origins())
    .with_resource_snapshots(snapshots.as_slice());
    let animations = animation_storage.authoring_tables(context)?;
    context.submit_complete(SceneAuthoringBatch::new(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animations.batch(),
        profile,
    ))?;
    Ok(())
}
