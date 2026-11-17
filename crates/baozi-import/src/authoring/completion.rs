//! Resolve actual session resources without synthesizing owner provenance.

use super::*;
use crate::{FormatFailureEvidenceProducer, ParseContext, ParseResult};

pub(crate) fn submit<E: Copy + FormatFailureEvidenceProducer>(
    context: &mut ParseContext<'_, '_>,
    input: SceneAuthoringBatch<'_, E>,
    acquired: &[crate::scope::AuthoringResource<'_>],
) -> ParseResult<()> {
    let profile = input.profile();
    if !acquired.is_empty() && (!profile.resources().is_empty() || !profile.snapshots().is_empty())
    {
        return Err(context.descriptor_contract_failure("authoring-resource-tables-mixed"));
    }
    let has_resource_images = input
        .appearance()
        .images()
        .iter()
        .any(|image| image.resource().is_some());
    let session_resources = profile.resources().is_empty()
        && profile.snapshots().is_empty()
        && (!acquired.is_empty() || has_resource_images || !profile.source_identities().is_empty());
    if !session_resources {
        return context.publish_scene(input);
    }

    context.poll()?;
    let primary = context.primary_resource_identity()?;
    if acquired.is_empty() {
        let resources = [ObservedResourceAuthoring::session_opaque(
            &primary.value,
            primary.reason,
        )];
        let snapshots = [ResourceSnapshotAuthoring::snapshotted(
            context.primary_bytes(),
        )];
        let completed =
            ProfileAuthoringBatch::new(&resources, profile.source_identities(), profile.metadata())
                .with_source_origins(profile.source_origins())
                .with_resource_snapshots(&snapshots);
        return context.publish_scene(input.with_profile(completed));
    }
    let mut resources = context.vec("scene-session-resources");
    let mut snapshots = context.vec("scene-session-resource-snapshots");
    context.push(
        &mut resources,
        ObservedResourceAuthoring::session_opaque(&primary.value, primary.reason),
    )?;
    context.push(
        &mut snapshots,
        ResourceSnapshotAuthoring::snapshotted(context.primary_bytes()),
    )?;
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
    let completed = ProfileAuthoringBatch::new(
        resources.as_slice(),
        profile.source_identities(),
        profile.metadata(),
    )
    .with_source_origins(profile.source_origins())
    .with_resource_snapshots(snapshots.as_slice());
    context.publish_scene(input.with_profile(completed))
}
