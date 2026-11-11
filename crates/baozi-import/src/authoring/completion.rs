//! Complete absent authoring domains before the one canonical publication path.
use super::*;
use crate::{ImportWorkClass, MeteredVec, ParseContext, ParseResult, SnapshotDigest};

pub(crate) fn submit(
    context: &mut ParseContext<'_, '_>,
    input: SceneAuthoringBatch<'_>,
    format: &FormatId,
    digest: SnapshotDigest,
    acquired: &[crate::scope::AuthoringResource<'_>],
) -> ParseResult<()> {
    let profile = input.profile();
    let lineage = profile.lineage();
    if !acquired.is_empty() && (!lineage.resources().is_empty() || !profile.snapshots().is_empty())
    {
        return Err(context.descriptor_contract_failure("authoring-resource-tables-mixed"));
    }
    let geometry = input.geometry();
    let deformation = input.deformation();
    let mut logical = context.vec("scene-default-logical-morphs");
    let mut primitives = context.vec("scene-default-primitive-deformation");
    let mut instances = context.vec("scene-default-instance-deformation");
    if deformation.logical_meshes().is_empty() {
        context.resize(
            &mut logical,
            geometry.logical_meshes().len(),
            LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]),
        )?;
    }
    if deformation.primitives().is_empty() {
        context.resize(
            &mut primitives,
            geometry.primitives().len(),
            PrimitiveDeformationAuthoring::new(Presence::Absent, &[]),
        )?;
    }
    if deformation.mesh_instances().is_empty() {
        context.resize(
            &mut instances,
            geometry.mesh_instances().len(),
            MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent),
        )?;
    }
    let deformation = DeformationAuthoringBatch::new(
        deformation.skins(),
        deformation.morph_target_definitions(),
        if logical.is_empty() {
            deformation.logical_meshes()
        } else {
            logical.as_slice()
        },
        if primitives.is_empty() {
            deformation.primitives()
        } else {
            primitives.as_slice()
        },
        if instances.is_empty() {
            deformation.mesh_instances()
        } else {
            instances.as_slice()
        },
    );
    let input = input.with_deformation(deformation);
    let domains = owner_domains(input, context)?;
    let expected = domains
        .iter()
        .try_fold(2_usize, |count, (size, _)| count.checked_add(*size))
        .ok_or_else(|| context.resource_limit_exceeded("scene-owner-count", u64::MAX))?;
    let complete_lineage = !acquired.is_empty() || lineage.owner_provenance().len() < expected;
    let missing_snapshot = input
        .appearance()
        .images()
        .iter()
        .any(|image| image.resource().is_some())
        && (profile.snapshots().is_empty()
            || profile
                .snapshots()
                .contains(&ResourceSnapshotAuthoring::absent()));
    if !complete_lineage && !missing_snapshot {
        return context.publish_scene(input);
    }

    let document = context.primary_resource_identity(digest)?;
    let locator = SourceObjectLocator::indexed(SourceObjectKind::Document, 0);
    let document_index = lineage
        .resources()
        .iter()
        .position(|resource| resource.identity() == &document.value);
    if !complete_lineage && !lineage.resources().is_empty() && document_index.is_none() {
        return context.publish_scene(input);
    }
    let mut resources = context.vec("scene-default-resources");
    context.extend(&mut resources, lineage.resources())?;
    let resource_index = match document_index {
        Some(index) => index,
        None => {
            let index = resources.len();
            context.push(
                &mut resources,
                ObservedResourceAuthoring::session_opaque(&document.value, document.reason),
            )?;
            index
        }
    };
    let resource_id = ResourceIdentityLocalId::new(local_index(context, resource_index)?);
    let mut snapshots = context.vec("scene-default-resource-snapshots");
    if profile.snapshots().is_empty() {
        context.resize(
            &mut snapshots,
            lineage.resources().len(),
            ResourceSnapshotAuthoring::absent(),
        )?;
    } else {
        context.extend(&mut snapshots, profile.snapshots())?;
    }
    if resources.len() > lineage.resources().len() {
        context.push(
            &mut snapshots,
            ResourceSnapshotAuthoring::snapshotted(context.primary_bytes()),
        )?;
    } else if let Some(snapshot) = snapshots.as_mut_slice().get_mut(resource_index)
        && *snapshot == ResourceSnapshotAuthoring::absent()
    {
        *snapshot = ResourceSnapshotAuthoring::snapshotted(context.primary_bytes());
    }
    for resource in acquired {
        context.push(
            &mut resources,
            ObservedResourceAuthoring::session_opaque(
                &resource.identity.value,
                resource.identity.reason,
            ),
        )?;
        context.push(
            &mut snapshots,
            ResourceSnapshotAuthoring::snapshotted(resource.snapshot.bytes()),
        )?;
    }
    let resource_profile = ProfileAuthoringBatch::new(
        LineageAuthoringBatch::new(
            resources.as_slice(),
            lineage.source_identities(),
            lineage.provenance_nodes(),
            lineage.owner_provenance(),
        ),
        profile.metadata(),
    )
    .with_resource_snapshots(snapshots.as_slice());
    if !complete_lineage {
        return context.publish_scene(input.with_profile(resource_profile));
    }
    let mut sources = context.vec("scene-default-source-identities");
    context.extend(&mut sources, lineage.source_identities())?;
    let mut provenance = context.vec("scene-default-provenance");
    context.extend(&mut provenance, lineage.provenance_nodes())?;
    let mut defaults = context.vec("scene-default-resource-provenance");
    let mut primary_provenance = [ProvenanceLocalId::new(0)];
    for (index, (id, digest)) in std::iter::once((resource_id, digest))
        .chain(acquired.iter().enumerate().map(|(index, resource)| {
            (
                ResourceIdentityLocalId::new(index as u32 + 1),
                resource.digest,
            )
        }))
        .enumerate()
    {
        let source_index = match sources.as_slice()[..lineage.source_identities().len()]
            .iter()
            .position(|source| {
                source.resource() == id && source.format() == format && source.locator() == &locator
            }) {
            Some(index) => index,
            None => {
                let index = sources.len();
                context.push(
                    &mut sources,
                    SourceIdentityAuthoring::new(id, format, &locator)
                        .with_content_digest(ContentDigest::sha256(digest.as_bytes())),
                )?;
                index
            }
        };
        let source_id = SourceIdentityLocalId::new(local_index(context, source_index)?);
        let provenance_index = match provenance.as_slice()[..lineage.provenance_nodes().len()]
            .iter()
            .position(
                |node| matches!(node, ProvenanceNodeAuthoring::Source(id) if *id == source_id),
            ) {
            Some(index) => index,
            None => {
                let index = provenance.len();
                context.push(&mut provenance, ProvenanceNodeAuthoring::source(source_id))?;
                index
            }
        };
        let source = [ProvenanceLocalId::new(local_index(
            context,
            provenance_index,
        )?)];
        if index == 0 {
            primary_provenance = source;
        } else {
            context.push(&mut defaults, (id, source))?;
        }
    }
    if existing_references_masked_by_defaults(context, profile, sources.len(), provenance.len())? {
        // Leave producer source/provenance tables unexpanded on rejection. The central validator retains the
        // exact original ID, count and error source instead of accepting a new default at that ID.
        return context.publish_scene(input.with_profile(resource_profile));
    }
    let default_source = &primary_provenance;
    let mut supplied = context.vec("scene-supplied-owner-provenance");
    context.extend(&mut supplied, lineage.owner_provenance())?;
    supplied.try_sort_unstable_by(|a, b| {
        context.charge(ImportWorkClass::WorkUnits, 1)?;
        Ok::<_, crate::ParseFailure>(a.owner().cmp(&b.owner()))
    })?;
    let mut owners = context.vec("scene-completed-owner-provenance");
    context.reserve(
        &mut owners,
        expected
            .checked_add(supplied.len())
            .ok_or_else(|| context.resource_limit_exceeded("scene-owner-count", u64::MAX))?,
    )?;
    let mut next = 0;
    for owner in [ProfileOwner::Scene, ProfileOwner::SyntheticRoot] {
        complete_owner(
            context,
            &mut owners,
            supplied.as_slice(),
            &mut next,
            owner,
            default_source,
        )?;
    }
    for (count, owner) in domains {
        for index in 0..count {
            if index % 256 == 0 {
                context.poll()?;
            }
            let owner = owner(local_index(context, index)?);
            let source = if let ProfileOwner::Image(index) = owner {
                input.appearance().images()[index as usize]
                    .resource()
                    .and_then(|id| {
                        defaults
                            .as_slice()
                            .iter()
                            .find(|(resource, _)| *resource == id)
                    })
                    .map_or(default_source, |(_, source)| source)
            } else {
                default_source
            };
            complete_owner(
                context,
                &mut owners,
                supplied.as_slice(),
                &mut next,
                owner,
                source,
            )?;
        }
    }
    // Preserve invalid/duplicate producer rows for the central semantic validator.
    context.extend(&mut owners, &supplied.as_slice()[next..])?;
    let profile = ProfileAuthoringBatch::new(
        LineageAuthoringBatch::new(
            resources.as_slice(),
            sources.as_slice(),
            provenance.as_slice(),
            owners.as_slice(),
        ),
        profile.metadata(),
    )
    .with_resource_snapshots(snapshots.as_slice());
    context.publish_scene(input.with_profile(profile))
}

type OwnerConstructor = fn(u32) -> ProfileOwner;

fn existing_references_masked_by_defaults(
    context: &mut ParseContext<'_, '_>,
    profile: ProfileAuthoringBatch<'_>,
    completed_sources: usize,
    completed_provenance: usize,
) -> ParseResult<bool> {
    let lineage = profile.lineage();
    if completed_sources > lineage.source_identities().len() {
        let original_limit =
            SourceIdentityLocalId::new(local_index(context, lineage.source_identities().len())?);
        let completed_limit = SourceIdentityLocalId::new(local_index(context, completed_sources)?);
        for nodes in lineage.provenance_nodes().chunks(256) {
            context.poll()?;
            if nodes.iter().any(|node| {
                matches!(node,
                    ProvenanceNodeAuthoring::Source(source)
                        if *source >= original_limit && *source < completed_limit
                )
            }) {
                return Ok(true);
            }
        }
        for entries in profile.metadata().entries().chunks(256) {
            context.poll()?;
            if entries.iter().any(|entry| {
                entry
                    .source()
                    .is_some_and(|source| source >= original_limit && source < completed_limit)
            }) {
                return Ok(true);
            }
        }
    }
    // Operation parents must precede their own unchanged producer node ordinal. Appending tail
    // nodes cannot turn a forward parent into a valid edge, so the central check remains enough.
    if completed_provenance == lineage.provenance_nodes().len() {
        return Ok(false);
    }
    let Ok(count) = u32::try_from(lineage.provenance_nodes().len()) else {
        return Ok(false);
    };
    let original_limit = ProvenanceLocalId::new(count);
    let completed_limit = ProvenanceLocalId::new(local_index(context, completed_provenance)?);
    for (index, owner) in lineage.owner_provenance().iter().enumerate() {
        if index % 256 == 0 {
            context.poll()?;
        }
        for references in owner.provenance().chunks(256) {
            context.poll()?;
            if references
                .iter()
                .any(|reference| *reference >= original_limit && *reference < completed_limit)
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn owner_domains(
    input: SceneAuthoringBatch<'_>,
    context: &mut ParseContext<'_, '_>,
) -> ParseResult<[(usize, OwnerConstructor); 17]> {
    let spatial = input.spatial();
    let appearance = input.appearance();
    let geometry = input.geometry();
    let deformation = input.deformation();
    let mut deltas = 0_usize;
    for primitive in deformation.primitives() {
        context.poll()?;
        for target in primitive.morph_targets() {
            deltas = deltas
                .checked_add(target.deltas().len())
                .ok_or_else(|| context.resource_limit_exceeded("scene-morph-deltas", u64::MAX))?;
        }
    }
    Ok([
        (input.nodes().nodes().len(), |index| {
            ProfileOwner::Node(NodeLocalId::new(index))
        }),
        (spatial.cameras().len(), ProfileOwner::Camera),
        (spatial.lights().len(), ProfileOwner::Light),
        (appearance.images().len(), ProfileOwner::Image),
        (appearance.samplers().len(), ProfileOwner::Sampler),
        (appearance.textures().len(), ProfileOwner::Texture),
        (appearance.bindings().len(), ProfileOwner::TextureBinding),
        (appearance.materials().len(), ProfileOwner::Material),
        (geometry.logical_meshes().len(), ProfileOwner::LogicalMesh),
        (geometry.primitives().len(), ProfileOwner::Primitive),
        (geometry.attributes().len(), ProfileOwner::Attribute),
        (geometry.mesh_instances().len(), ProfileOwner::MeshInstance),
        (deformation.skins().len(), ProfileOwner::Skin),
        (
            deformation.morph_target_definitions().len(),
            ProfileOwner::MorphDefinition,
        ),
        (deltas, ProfileOwner::MorphDelta),
        (
            input.animations().clips().len(),
            ProfileOwner::AnimationClip,
        ),
        (
            input.animations().channels().len(),
            ProfileOwner::AnimationChannel,
        ),
    ])
}

fn local_index(context: &ParseContext<'_, '_>, index: usize) -> ParseResult<u32> {
    u32::try_from(index)
        .map_err(|_| context.resource_limit_exceeded("scene-authoring-index", u64::from(u32::MAX)))
}

fn complete_owner<'s, 'a>(
    context: &mut ParseContext<'s, '_>,
    owners: &mut MeteredVec<'s, OwnerProvenanceAuthoring<'a>>,
    supplied: &[OwnerProvenanceAuthoring<'a>],
    next: &mut usize,
    owner: ProfileOwner,
    default_source: &'a [ProvenanceLocalId],
) -> ParseResult<()> {
    while let Some(row) = supplied.get(*next).filter(|row| row.owner() < owner) {
        context.push(owners, *row)?;
        *next += 1;
    }
    if let Some(row) = supplied.get(*next).filter(|row| row.owner() == owner) {
        context.push(owners, *row)?;
        *next += 1;
    } else {
        context.push(owners, OwnerProvenanceAuthoring::new(owner, default_source))?;
    }
    Ok(())
}
