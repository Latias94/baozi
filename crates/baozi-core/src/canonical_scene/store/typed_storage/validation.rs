//! Central validation over the actual retained tables, without immutable row projections.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::StoreOutputExecution;
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreWorkError};

use crate::entity::{MAX_ENTITY_NAME_BYTES, validate_entity_name_str};

use super::*;

pub(in crate::canonical_scene::store) trait TypedStorageValidationControl {
    type Error;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error>;
}

impl<O, PP, U, P, D> TypedStorageValidationControl for StoreOutputExecution<'_, O, PP, U, P, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    type Error = StoreWorkError<P, D>;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        StoreOutputExecution::run_unit(self, action).map(Some)
    }
}

impl NodeStorage {
    /// Breadth-first canonical ranges prove a forest without allocating a second node table.
    pub(in crate::canonical_scene::store) fn validate<C: TypedStorageValidationControl>(
        &self,
        control: &mut C,
        expected_nodes: usize,
        expected_roots: usize,
        expected_name_bytes: usize,
        camera_placements: &mut [u32],
        light_placements: &mut [u32],
    ) -> Result<bool, C::Error> {
        if self.nodes.len() != expected_nodes
            || expected_nodes == 0
            || self.children.len() != expected_nodes - 1
            || self.names.len() != expected_name_bytes
        {
            return Ok(false);
        }
        let mut next_child = 0;
        let mut next_name = 0;
        let mut transform_scalars = 0_usize;
        for (index, row) in self.nodes.iter().enumerate() {
            let valid = control.run_unit(|| {
                if row.children.start() != next_child
                    || row.children.checked(self.children.len()).is_none()
                {
                    return false;
                }
                if index == 0 {
                    if row.children.len() != expected_roots
                        || row.name.is_some()
                        || row.camera.is_some()
                        || row.light.is_some()
                        || !matches!(row.transform, StoredTransform::Synthetic)
                    {
                        return false;
                    }
                } else {
                    if row.transform.authored().is_none()
                        || (!row.children.is_empty() && row.children.start() < index)
                    {
                        return false;
                    }
                    if let Some(name) = row.name {
                        if name.0.start() != next_name || name.0.len() > MAX_ENTITY_NAME_BYTES {
                            return false;
                        }
                        let Some(text) = name.get(&self.names) else {
                            return false;
                        };
                        if validate_entity_name_str(text).is_err() {
                            return false;
                        }
                        next_name += name.0.len();
                    }
                    for (attachment, counts) in [
                        (row.camera, &mut *camera_placements),
                        (row.light, &mut *light_placements),
                    ] {
                        if let Some(attachment) = attachment {
                            let Some(count) = counts.get_mut(attachment as usize) else {
                                return false;
                            };
                            let Some(updated) = count.checked_add(1) else {
                                return false;
                            };
                            *count = updated;
                        }
                    }
                }
                let Some(total) = transform_scalars.checked_add(row.transform.scalar_count())
                else {
                    return false;
                };
                transform_scalars = total;
                next_child += row.children.len();
                true
            })?;
            if valid != Some(true) {
                return Ok(false);
            }
        }
        for (index, child) in self.children.iter().enumerate() {
            if control.run_unit(|| child.0 as usize == index + 1)? != Some(true) {
                return Ok(false);
            }
        }
        for &placements in camera_placements.iter().chain(light_placements.iter()) {
            if control.run_unit(|| placements != 0)? != Some(true) {
                return Ok(false);
            }
        }
        Ok(next_child == self.children.len()
            && next_name == self.names.len()
            && transform_scalars == self.transform_scalar_count)
    }
}
