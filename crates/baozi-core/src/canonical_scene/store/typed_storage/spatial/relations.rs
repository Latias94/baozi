//! Placement coverage over actual node rows and actual spatial declarations.

use crate::canonical_scene::store::typed_storage::NodeStorage;
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;

use super::{SpatialRelationError, SpatialStorage};

/// Authored node visits and declaration closure; counter initialization is separate.
pub(in crate::canonical_scene::store) fn spatial_relation_work(
    nodes: &NodeStorage,
    spatial: &SpatialStorage,
) -> Option<u64> {
    u64::try_from(nodes.nodes.len().checked_sub(1)?)
        .ok()?
        .checked_add(u64::try_from(spatial.cameras.len()).ok()?)?
        .checked_add(u64::try_from(spatial.lights.len()).ok()?)
}

/// The caller admits/initializes counter scratch on the original metered control first.
/// False denotes a missing action or impossible private storage/scratch state.
/// Multiple placements are legal; only a declaration without any placement is semantic failure.
pub(in crate::canonical_scene::store) fn validate_placement_relations<
    C: TypedStorageValidationControl,
>(
    nodes: &NodeStorage,
    spatial: &SpatialStorage,
    camera_placements: &mut [u32],
    light_placements: &mut [u32],
    control: &mut C,
) -> Result<Result<bool, SpatialRelationError>, C::Error> {
    if nodes.nodes.is_empty()
        || camera_placements.len() != spatial.cameras.len()
        || light_placements.len() != spatial.lights.len()
    {
        return Ok(Ok(false));
    }
    for row in &nodes.nodes[1..] {
        if control.run_unit(|| {
            for (attachment, counts) in [
                (row.camera, &mut *camera_placements),
                (row.light, &mut *light_placements),
            ] {
                if let Some(attachment) = attachment {
                    let Some(count) = usize::try_from(attachment)
                        .ok()
                        .and_then(|index| counts.get_mut(index))
                    else {
                        return false;
                    };
                    let Some(next) = count.checked_add(1) else {
                        return false;
                    };
                    *count = next;
                }
            }
            true
        })? != Some(true)
        {
            return Ok(Ok(false));
        }
    }
    for (camera, &placements) in camera_placements.iter().enumerate() {
        match control.run_unit(|| {
            if placements == 0 {
                Err(SpatialRelationError::OrphanCamera { camera })
            } else {
                Ok(())
            }
        })? {
            Some(Ok(())) => {}
            Some(Err(error)) => return Ok(Err(error)),
            None => return Ok(Ok(false)),
        }
    }
    for (light, &placements) in light_placements.iter().enumerate() {
        match control.run_unit(|| {
            if placements == 0 {
                Err(SpatialRelationError::OrphanLight { light })
            } else {
                Ok(())
            }
        })? {
            Some(Ok(())) => {}
            Some(Err(error)) => return Ok(Err(error)),
            None => return Ok(Ok(false)),
        }
    }
    Ok(Ok(true))
}

#[cfg(test)]
mod tests;
