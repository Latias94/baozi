//! Resolve actual session resources without synthesizing owner provenance.

use super::*;
use crate::{FormatFailureEvidenceProducer, ParseContext, ParseResult};

pub(crate) fn submit<E: Copy + FormatFailureEvidenceProducer>(
    context: &mut ParseContext<'_, '_>,
    input: SceneAuthoringBatch<'_, E>,
    acquired: &[crate::scope::AuthoringResource<'_>],
) -> ParseResult<()> {
    let profile = input.profile();
    if !profile.resources().is_empty() {
        return if acquired.is_empty() {
            context.publish_scene(input)
        } else {
            Err(context.descriptor_contract_failure("authoring-resource-tables-mixed"))
        };
    }
    let has_resource_images = input
        .appearance()
        .images()
        .iter()
        .any(|image| image.resource().is_some());
    if acquired.is_empty() && !has_resource_images && profile.source_identities().is_empty() {
        return context.publish_scene(input);
    }

    context.poll()?;
    let primary = context.primary_resource_identity()?;
    let mut primary_row = ObservedResourceAuthoring::session_opaque(&primary.value, primary.reason);
    if has_resource_images {
        primary_row = primary_row.with_snapshot_bytes(context.primary_bytes());
    }
    if acquired.is_empty() {
        let resources = [primary_row];
        let completed =
            ProfileAuthoringBatch::new(&resources, profile.source_identities(), profile.metadata())
                .with_source_origins(profile.source_origins());
        return context.publish_scene(input.with_profile(completed));
    }
    let mut resources = context.vec("scene-session-resources");
    context.push(&mut resources, primary_row)?;
    for resource in acquired {
        let mut row = ObservedResourceAuthoring::session_opaque(
            &resource.identity.value,
            resource.identity.reason,
        );
        if has_resource_images {
            row = row.with_snapshot_bytes(resource.snapshot.bytes());
        }
        context.push(&mut resources, row)?;
    }
    let completed = ProfileAuthoringBatch::new(
        resources.as_slice(),
        profile.source_identities(),
        profile.metadata(),
    )
    .with_source_origins(profile.source_origins());
    context.publish_scene(input.with_profile(completed))
}
