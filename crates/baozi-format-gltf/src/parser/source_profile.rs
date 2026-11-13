//! Selected declarations, direct authored origins, and exact source-owned extras.
use baozi_import::ParseContext;

use super::{
    ContentError, GltfFailure, PreparedDocument, Result, authoring_u32, extras::SourceExtras,
    gltf_parse_error, model::NormalizedGltf, poll_parser_loop, to_u64,
};
use crate::document::schema as json;
use crate::source_map::{SourceEntity, SourceEntityId, SourceEntityKind, SourcePayloadKind};
use baozi_import::ImportWorkClass;
use baozi_import::MeteredVec;
use baozi_import::authoring::{
    AttributeSemantic, ProfileOwner, SourceIdentityLocalId, SourceObjectKind, SourceObjectLocator,
    SourceOriginAuthoring, StructuralSourceObjectLocator,
};

#[cfg(test)]
mod tests;

/// Original glTF ordinals and the primary byte range survive decoder teardown.
pub(super) struct SelectedSource {
    pub(super) id: SourceEntityId,
    pub(super) locator: SourceObjectLocator,
}

pub(super) struct SelectedSourceProfile<'scope> {
    entries: MeteredVec<'scope, SelectedSource>,
    origins: MeteredVec<'scope, SourceOriginAuthoring>,
    extras: MeteredVec<'scope, SourceExtras>,
}

pub(super) const fn entity(
    kind: SourceEntityKind,
    parent_index: Option<usize>,
    source_index: usize,
) -> SourceEntityId {
    SourceEntityId {
        kind,
        parent_index,
        source_index,
    }
}

pub(super) const DOCUMENT: SourceEntityId = entity(SourceEntityKind::Document, None, 0);

impl<'scope> SelectedSourceProfile<'scope> {
    pub(super) fn from_document(
        ctx: &mut ParseContext<'scope, '_>,
        document: &crate::document::Document<'scope>,
        selected: impl Fn(SourceEntityId) -> bool,
    ) -> Result<Self> {
        let mut entries = ctx.vec("gltf-selected-source-identities");
        let mut extras = ctx.vec("gltf-selected-source-extras");
        let primary_len = to_u64(ctx.primary_bytes().len());
        document.visit_source_ids(ctx, |id, ctx| -> Result<()> {
            if !selected(id) {
                return Ok(());
            }
            let source = document.source_entity(id).ok_or_else(|| {
                GltfFailure::internal("typed glTF declaration has no admitted source range")
            })?;
            let locator = source_locator(source, primary_len)?;
            ctx.push(
                &mut entries,
                SelectedSource {
                    id: source.id,
                    locator,
                },
            )?;
            if !document.source_payloads().is_empty() {
                let primary_bytes = ctx.primary_bytes().len();
                let payloads = lookup(ctx, primary_bytes, 2, || {
                    document.source_payloads().payloads_for(source.id)
                })?;
                for payload in payloads {
                    ctx.charge(ImportWorkClass::WorkUnits, 1)?;
                    if payload.kind == SourcePayloadKind::Extras {
                        ctx.push(&mut extras, SourceExtras::new(payload)?)?;
                    }
                }
            }
            Ok(())
        })?;
        // Multiple extras sites can belong to one declaration. Keep their real metadata keys
        // ordered independently of the source map's schema-site enumeration.
        let mut comparisons = 0;
        extras.try_sort_unstable_by(|left, right| -> Result<_> {
            poll_parser_loop(ctx, comparisons)?;
            ctx.charge(ImportWorkClass::WorkUnits, 1)?;
            comparisons += 1;
            Ok(left
                .source
                .cmp(&right.source)
                .then_with(|| left.key.cmp(&right.key)))
        })?;
        ctx.poll()?;
        let profile = Self {
            entries,
            origins: ctx.vec("gltf-selected-source-origins"),
            extras,
        };
        profile.required(ctx, DOCUMENT)?;
        Ok(profile)
    }

    pub(super) fn entries(&self) -> &[SelectedSource] {
        self.entries.as_slice()
    }

    pub(super) fn origins(&self) -> &[SourceOriginAuthoring] {
        self.origins.as_slice()
    }

    pub(super) fn extras(&self) -> &[SourceExtras] {
        self.extras.as_slice()
    }

    fn ordinal(&self, ctx: &mut ParseContext<'_, '_>, id: SourceEntityId) -> Result<usize> {
        lookup(ctx, self.entries.len(), 1, || {
            self.entries
                .as_slice()
                .binary_search_by_key(&id, |source| source.id)
                .ok()
        })?
        .ok_or_else(|| {
            GltfFailure::internal("selected glTF declaration has no admitted source identity")
                .into()
        })
    }

    pub(super) fn required(
        &self,
        ctx: &mut ParseContext<'_, '_>,
        id: SourceEntityId,
    ) -> Result<&SelectedSource> {
        Ok(&self.entries.as_slice()[self.ordinal(ctx, id)?])
    }

    /// Resource identities keep their existing prefix. The document reuses source zero.
    pub(super) fn source_index(
        &self,
        ctx: &mut ParseContext<'_, '_>,
        resource_count: usize,
        id: SourceEntityId,
    ) -> Result<u32> {
        let ordinal = self.ordinal(ctx, id)?;
        if ordinal == 0 {
            return Ok(0);
        }
        resource_count
            .checked_add(ordinal)
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| u32::try_from(index).ok())
            .ok_or_else(|| GltfFailure::internal("glTF source identity count exceeds u32").into())
    }

    pub(super) fn declare_origin(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        resource_count: usize,
        owner: ProfileOwner,
        source: SourceEntityId,
    ) -> Result<()> {
        let source = SourceIdentityLocalId::new(self.source_index(ctx, resource_count, source)?);
        ctx.push(&mut self.origins, SourceOriginAuthoring::new(owner, source))?;
        Ok(())
    }
}

/// Binary search and partition_point perform at most bit_length(len) + 1 comparisons.
/// Charge that bound before entering the bounded, allocation-free standard-library search.
fn lookup<T>(
    ctx: &mut ParseContext<'_, '_>,
    length: usize,
    searches: u64,
    search: impl FnOnce() -> T,
) -> Result<T> {
    let comparisons = u64::from(usize::BITS - length.leading_zeros()) + 1;

    {
        ctx.charge_batch([(ImportWorkClass::WorkUnits, comparisons * searches)])?;
        Ok::<_, ContentError>(search())
    }
}

fn source_locator(source: SourceEntity, primary_len: u64) -> Result<SourceObjectLocator> {
    let kind = match source.id.kind {
        SourceEntityKind::Document => SourceObjectKind::Document,
        SourceEntityKind::Scene => SourceObjectKind::Scene,
        SourceEntityKind::Node => SourceObjectKind::Node,
        SourceEntityKind::Mesh => SourceObjectKind::Mesh,
        SourceEntityKind::Primitive => SourceObjectKind::Primitive,
        SourceEntityKind::Material => SourceObjectKind::Material,
        SourceEntityKind::Texture => SourceObjectKind::Texture,
        SourceEntityKind::Image => SourceObjectKind::Image,
        SourceEntityKind::Sampler => SourceObjectKind::Sampler,
        SourceEntityKind::Skin => SourceObjectKind::Skin,
        SourceEntityKind::Buffer => SourceObjectKind::Buffer,
        SourceEntityKind::BufferView => SourceObjectKind::BufferView,
        SourceEntityKind::Accessor => SourceObjectKind::Accessor,
        SourceEntityKind::Animation => SourceObjectKind::Animation,
        SourceEntityKind::AnimationChannel => SourceObjectKind::AnimationChannel,
        SourceEntityKind::AnimationSampler => SourceObjectKind::AnimationSampler,
        SourceEntityKind::Camera => SourceObjectKind::Camera,
        SourceEntityKind::Light => SourceObjectKind::Light,
    };
    let ordinal = |index| {
        u64::try_from(index).map_err(|_| GltfFailure::internal("glTF source ordinal exceeds u64"))
    };
    let locator = StructuralSourceObjectLocator::new(
        kind,
        source.id.parent_index.map(ordinal).transpose()?,
        ordinal(source.id.source_index)?,
        source.range.byte_offset,
        source.range.byte_length,
    )
    .filter(|locator| locator.byte_range().end <= primary_len)
    .ok_or_else(|| gltf_parse_error("selected glTF source range is outside primary bytes"))?;
    Ok(SourceObjectLocator::Structural(locator))
}

/// Keep only actual declaration-to-row relations; generated defaults have no origin.
pub(super) fn associate<'session>(
    ctx: &mut ParseContext<'session, '_>,
    document: &crate::document::Document<'_>,
    prepared: &PreparedDocument<'_, '_>,
    model: &mut NormalizedGltf<'session, '_>,
) -> Result<()> {
    let resource_count = model
        .buffers
        .external_resource_count()
        .checked_add(model.external_images.values.len())
        .and_then(|count| count.checked_add(1))
        .ok_or_else(|| ctx.allocation_failure("gltf-profile-resource-count"))?;
    let profile = &mut model.sources;
    let root = document.tables();
    if let Some(index) = prepared.node_graph.selection_outcome.selected_scene_index() {
        profile.declare_origin(
            ctx,
            resource_count,
            ProfileOwner::Scene,
            entity(SourceEntityKind::Scene, None, index),
        )?;
    }
    for (index, id) in model.nodes.node_ids.as_slice().iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        if let Some(id) = id {
            profile.declare_origin(
                ctx,
                resource_count,
                ProfileOwner::Node(*id),
                entity(SourceEntityKind::Node, None, index),
            )?;
        }
    }
    for (index, id) in model.cameras.camera_ids.as_slice().iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        if let Some(id) = id {
            profile.declare_origin(
                ctx,
                resource_count,
                ProfileOwner::Camera(id.index()),
                entity(SourceEntityKind::Camera, None, index),
            )?;
        }
    }
    for (index, id) in model.lights.light_ids.as_slice().iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        if let Some(id) = id {
            profile.declare_origin(
                ctx,
                resource_count,
                ProfileOwner::Light(id.index()),
                entity(SourceEntityKind::Light, None, index),
            )?;
        }
    }
    for (index, instance) in model.nodes.mesh_instances.as_slice().iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        let owner = ProfileOwner::MeshInstance(authoring_u32(ctx, index, "gltf-source-instance")?);
        profile.declare_origin(
            ctx,
            resource_count,
            owner,
            entity(SourceEntityKind::Node, None, instance.source_node_index),
        )?;
    }
    for (index, id) in model.appearance.image_ids.as_slice().iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        if let Some(id) = id {
            profile.declare_origin(
                ctx,
                resource_count,
                ProfileOwner::Image(id.index()),
                entity(SourceEntityKind::Image, None, index),
            )?;
        }
    }
    for (index, id) in model.appearance.sampler_ids.as_slice().iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        if let Some(id) = id {
            profile.declare_origin(
                ctx,
                resource_count,
                ProfileOwner::Sampler(id.index()),
                entity(SourceEntityKind::Sampler, None, index),
            )?;
        }
    }
    for (index, id) in model.appearance.texture_ids.as_slice().iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        if let Some(id) = id {
            profile.declare_origin(
                ctx,
                resource_count,
                ProfileOwner::Texture(id.index()),
                entity(SourceEntityKind::Texture, None, index),
            )?;
        }
    }
    let mut binding_index = 0;
    for (index, id) in model.appearance.material_ids.as_slice().iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        let Some(id) = id else { continue };
        let source = entity(SourceEntityKind::Material, None, index);
        profile.declare_origin(
            ctx,
            resource_count,
            ProfileOwner::Material(id.index()),
            source,
        )?;
        for (index, _) in prepared
            .material_contracts
            .bindings(ctx, index)?
            .iter()
            .enumerate()
        {
            poll_parser_loop(ctx, index)?;
            let owner = ProfileOwner::TextureBinding(authoring_u32(
                ctx,
                binding_index,
                "gltf-source-binding",
            )?);
            profile.declare_origin(ctx, resource_count, owner, source)?;
            binding_index += 1;
        }
    }
    if binding_index != model.appearance.bindings.len() {
        return Err(gltf_parse_error("glTF binding source map is incomplete"));
    }
    let mut mesh_index = 0;
    let mut primitive_index = 0;
    let mut attribute_index = 0;
    let mut definition_index = 0;
    let mut delta_index = 0;
    for (source_index, id) in model
        .geometry
        .logical_mesh_ids
        .as_slice()
        .iter()
        .enumerate()
    {
        poll_parser_loop(ctx, source_index)?;
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        if id.is_none() {
            continue;
        }
        let mesh = root
            .meshes
            .get(source_index)
            .ok_or_else(|| gltf_parse_error("glTF mesh source is missing"))?;
        let normalized = model
            .geometry
            .logical_meshes
            .as_slice()
            .get(mesh_index)
            .ok_or_else(|| gltf_parse_error("glTF normalized mesh is missing"))?;
        let source = entity(SourceEntityKind::Mesh, None, source_index);
        let owner = ProfileOwner::LogicalMesh(authoring_u32(ctx, mesh_index, "gltf-source-mesh")?);
        profile.declare_origin(ctx, resource_count, owner, source)?;
        mesh_index += 1;
        let width = super::morph::target_count(ctx, source_index, mesh)?;
        for index in 0..width {
            poll_parser_loop(ctx, index)?;
            let owner = ProfileOwner::MorphDefinition(authoring_u32(
                ctx,
                definition_index,
                "gltf-source-morph-definition",
            )?);
            profile.declare_origin(ctx, resource_count, owner, source)?;
            definition_index += 1;
        }
        if mesh.primitives.len() != normalized.primitives.len() {
            return Err(gltf_parse_error("glTF primitive source map is incomplete"));
        }
        for (index, (primitive, normalized)) in mesh
            .primitives
            .iter()
            .zip(normalized.primitives.as_slice())
            .enumerate()
        {
            poll_parser_loop(ctx, index)?;
            let source = entity(SourceEntityKind::Primitive, Some(source_index), index);
            let owner = ProfileOwner::Primitive(authoring_u32(
                ctx,
                primitive_index,
                "gltf-source-primitive",
            )?);
            profile.declare_origin(ctx, resource_count, owner, source)?;
            primitive_index += 1;
            for (index, attribute) in normalized.attributes.as_slice().iter().enumerate() {
                poll_parser_loop(ctx, index)?;
                let semantic = match &attribute.semantic {
                    AttributeSemantic::Position => json::mesh::Semantic::Positions,
                    AttributeSemantic::Normal => json::mesh::Semantic::Normals,
                    AttributeSemantic::Tangent => json::mesh::Semantic::Tangents,
                    AttributeSemantic::Texcoord(set) => json::mesh::Semantic::TexCoords(*set),
                    AttributeSemantic::Color(set) => json::mesh::Semantic::Colors(*set),
                    AttributeSemantic::Custom(name) => json::mesh::Semantic::Custom(name.clone()),
                    _ => {
                        return Err(gltf_parse_error(
                            "glTF attribute source semantic is missing",
                        ));
                    }
                };
                let accessor = lookup(ctx, primitive.attributes.len(), 1, || {
                    primitive.attributes.get(&semantic)
                })?
                .ok_or_else(|| gltf_parse_error("glTF attribute source accessor is missing"))?;
                let owner = ProfileOwner::Attribute(authoring_u32(
                    ctx,
                    attribute_index,
                    "gltf-source-attribute",
                )?);
                profile.declare_origin(
                    ctx,
                    resource_count,
                    owner,
                    entity(SourceEntityKind::Accessor, None, accessor.value()),
                )?;
                attribute_index += 1;
            }
            for (index, target) in primitive.targets.iter().flatten().enumerate() {
                poll_parser_loop(ctx, index)?;
                for accessor in [target.positions, target.normals, target.tangents]
                    .into_iter()
                    .flatten()
                {
                    let owner = ProfileOwner::MorphDelta(authoring_u32(
                        ctx,
                        delta_index,
                        "gltf-source-morph-delta",
                    )?);
                    profile.declare_origin(
                        ctx,
                        resource_count,
                        owner,
                        entity(SourceEntityKind::Accessor, None, accessor.value()),
                    )?;
                    delta_index += 1;
                }
            }
        }
    }
    let mut skin_index = 0;
    for (index, id) in model.skins.skin_ids.as_slice().iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        if id.is_some() {
            let owner = ProfileOwner::Skin(authoring_u32(ctx, skin_index, "gltf-source-skin")?);
            profile.declare_origin(
                ctx,
                resource_count,
                owner,
                entity(SourceEntityKind::Skin, None, index),
            )?;
            skin_index += 1;
        }
    }
    let mut clip_index = 0;
    let mut channel_index = 0;
    let mut source_channel_index = 0;
    for (index, animation) in root.animations.iter().enumerate() {
        poll_parser_loop(ctx, index)?;
        let selected = prepared
            .animation_contracts
            .selected_animations
            .as_slice()
            .get(index)
            .copied()
            .ok_or_else(|| gltf_parse_error("glTF animation source selection is missing"))?;
        if selected {
            let owner = ProfileOwner::AnimationClip(authoring_u32(
                ctx,
                clip_index,
                "gltf-source-animation",
            )?);
            profile.declare_origin(
                ctx,
                resource_count,
                owner,
                entity(SourceEntityKind::Animation, None, index),
            )?;
            clip_index += 1;
        }
        for local_channel in 0..animation.channels.len() {
            poll_parser_loop(ctx, local_channel)?;
            let retained = prepared
                .animation_contracts
                .source_channels
                .as_slice()
                .get(source_channel_index)
                .ok_or_else(|| gltf_parse_error("glTF animation source channel is missing"))?
                .is_retained();
            source_channel_index += 1;
            if selected && retained {
                let owner = ProfileOwner::AnimationChannel(authoring_u32(
                    ctx,
                    channel_index,
                    "gltf-source-animation-channel",
                )?);
                profile.declare_origin(
                    ctx,
                    resource_count,
                    owner,
                    entity(
                        SourceEntityKind::AnimationChannel,
                        Some(index),
                        local_channel,
                    ),
                )?;
                channel_index += 1;
            }
        }
    }
    ctx.poll()?;
    Ok(())
}
