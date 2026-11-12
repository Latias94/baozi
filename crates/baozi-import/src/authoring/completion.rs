//! Resolve actual session resources without synthesizing owner provenance.

use super::*;
use crate::{ParseContext, ParseResult, SnapshotDigest};

pub(crate) fn submit(
    context: &mut ParseContext<'_, '_>,
    input: SceneAuthoringBatch<'_>,
    digest: SnapshotDigest,
    acquired: &[crate::scope::AuthoringResource<'_>],
) -> ParseResult<()> {
    let profile = input.profile();
    let supplied = profile.resources();
    if !acquired.is_empty() && (!supplied.is_empty() || !profile.snapshots().is_empty()) {
        return Err(context.descriptor_contract_failure("authoring-resource-tables-mixed"));
    }
    let has_resource_images = input
        .appearance()
        .images()
        .iter()
        .any(|image| image.resource().is_some());
    let missing_snapshot = has_resource_images && profile.snapshots().is_empty();
    let session_resources = supplied.is_empty()
        && profile.snapshots().is_empty()
        && (!acquired.is_empty() || has_resource_images || !profile.source_identities().is_empty());
    if !session_resources && !missing_snapshot {
        return context.publish_scene(input);
    }

    context.poll()?;
    let mut resources = context.vec("scene-session-resources");
    let mut snapshots = context.vec("scene-session-resource-snapshots");
    // Keep the resource's owned identity alive through synchronous materialization.
    let primary;
    if session_resources {
        primary = context.primary_resource_identity(digest)?;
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
    } else {
        context.resize(
            &mut snapshots,
            supplied.len(),
            ResourceSnapshotAuthoring::absent(),
        )?;
        primary = context.primary_resource_identity(digest)?;
        if let Some(index) = supplied
            .iter()
            .position(|resource| resource.identity() == &primary.value)
            && let Some(snapshot) = snapshots.as_mut_slice().get_mut(index)
            && *snapshot == ResourceSnapshotAuthoring::absent()
        {
            *snapshot = ResourceSnapshotAuthoring::snapshotted(context.primary_bytes());
        }
    }
    let completed = ProfileAuthoringBatch::new(
        if session_resources {
            resources.as_slice()
        } else {
            supplied
        },
        profile.source_identities(),
        profile.metadata(),
    )
    .with_source_origins(profile.source_origins())
    .with_resource_snapshots(snapshots.as_slice());
    context.publish_scene(input.with_profile(completed))
}
