//! Source-bound descriptor measurement for the three actual retained profile owners.

use std::mem::size_of;

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::{
    CanonicalAuthoringControl, ProfileAuthoringBatch, ResourceIdentityStability,
};
use crate::extension::{ExtensionArrayRef, ExtensionValueRef};
use crate::provenance::SourceObjectLocator;
use crate::{SCENE_VALIDATION_POLL_INTERVAL, SceneValidationLimits, SceneValidationWork};

use super::build::{MetadataStoragePlan, ProfileStatePlan, SourceStoragePlan};
use super::*;

#[derive(Debug)]
pub(in crate::canonical_scene::store) struct ProfileConstruction<'input, 'nodes> {
    pub(super) input: ProfileAuthoringBatch<'input>,
    pub(super) owners: ProfileOwnerCatalog<'nodes>,
    pub(super) sources: SourceStoragePlan,
    pub(super) metadata: MetadataStoragePlan,
    pub(super) state: ProfileStatePlan,
    entities: u64,
    relations: u64,
    cells: u64,
    bytes: u64,
    work: u64,
}

impl<'input, 'nodes> ProfileConstruction<'input, 'nodes> {
    pub(in crate::canonical_scene::store) fn measure<C: CanonicalAuthoringControl>(
        input: ProfileAuthoringBatch<'input>,
        owners: ProfileOwnerCatalog<'nodes>,
        limits: SceneValidationLimits,
        control: &mut C,
    ) -> Result<Self, ProfileAuthoringFailure<C::Error>> {
        let mut meter = DescriptorMeter {
            control,
            limits,
            work: 0,
        };
        meter
            .control
            .poll()
            .map_err(ProfileAuthoringFailure::Control)?;
        let mut rows = meter.unit(|| {
            Ok([
                domain(input.resources().len(), "observed resources")?,
                domain(input.source_identities().len(), "source identities")?,
                0,
            ])
        })?;
        let origins = domain(input.source_origins().len(), "source origins")?;
        let mut cells = 0;
        for resource in input.resources() {
            let (text, logical) = meter.unit(|| {
                let identity = length(resource.identity().as_str().len())?;
                match resource.stability() {
                    ResourceIdentityStability::Stable { owner, schema, .. } => {
                        let text = sum([
                            identity,
                            length(owner.as_str().len())?,
                            length(schema.as_str().len())?,
                        ])?;
                        Ok((text, add(text, 4)?))
                    }
                    ResourceIdentityStability::SessionOpaque(_) => {
                        Ok((identity, add(identity, 2)?))
                    }
                }
            })?;
            rows[2] = add(rows[2], text)?;
            cells = add(cells, logical)?;
        }
        for source in input.source_identities() {
            let (text, logical) = meter.unit(|| {
                let format = length(source.format().as_str().len())?;
                let display = source
                    .display_name()
                    .map_or(Ok(0), |name| length(name.as_str().len()))?;
                let (locator_text, locator_cells) = match source.locator() {
                    SourceObjectLocator::Indexed { .. } => (0, 9),
                    SourceObjectLocator::Structural(locator) => {
                        let values = u64::from(locator.wide_value_count());
                        (0, add(2, mul(values, 8)?)?)
                    }
                    SourceObjectLocator::Namespaced(locator) => {
                        let text = add(
                            length(locator.schema_id().name().as_str().len())?,
                            length(locator.value().as_str().len())?,
                        )?;
                        (text, add(5, text)?)
                    }
                };
                Ok((
                    sum([format, display, locator_text])?,
                    sum([format, display, locator_cells, 4])?,
                ))
            })?;
            rows[2] = add(rows[2], text)?;
            cells = add(cells, logical)?;
        }
        let entries = domain(input.metadata().entries().len(), "metadata entries")?;
        require_limit(
            ProfileAuthoringLimit::MetadataEntries,
            entries,
            limits.max_metadata_entries(),
        )?;
        let mut pools = [0; 7];
        let mut metadata_bytes = 0;
        for entry in input.metadata().entries() {
            let (lanes, bytes) = meter.unit(|| {
                let key = length(entry.key().as_str().len())?;
                require_limit(
                    ProfileAuthoringLimit::MetadataKeyBytes,
                    key,
                    length(limits.max_metadata_key_bytes())?,
                )?;
                let mut lanes = metadata_lanes(entry.value(), limits)?;
                lanes[0] = add(lanes[0], key)?;
                let bytes = lane_bytes(lanes)?;
                Ok((lanes, bytes))
            })?;
            for (pool, count) in pools.iter_mut().zip(lanes) {
                *pool = add(*pool, count)?;
            }
            metadata_bytes = add(metadata_bytes, bytes)?;
            require_limit(
                ProfileAuthoringLimit::MetadataBytes,
                metadata_bytes,
                limits.max_metadata_bytes(),
            )?;
        }
        for count in rows.into_iter().chain(pools).chain([origins]) {
            domain_u64(count, "profile typed pool")?;
        }
        cells = add(cells, sum(pools)?)?;
        let entities = sum([rows[0], rows[1]])?;
        let relations = sum([rows[1], origins, entries])?;
        let source_plan = SourceStoragePlan::new(rows).map_err(plan_error)?;
        let metadata_plan = MetadataStoragePlan::new(pools, entries).map_err(plan_error)?;
        let state = ProfileStatePlan::for_output(origins, entries).map_err(plan_error)?;
        let bytes = sum([
            length(size_of::<ProfileStorage>())?,
            length(size_of::<ProfileState>())?,
            length(size_of::<SourcePayloads>())?,
            length(size_of::<MetadataPayloads>())?,
            storage_bytes(source_plan.capacities())?,
            storage_bytes(metadata_plan.capacities())?,
            storage_bytes(state.capacities())?,
        ])?;
        let state_work = state.fresh_work().map_err(plan_error)?;
        let work = sum([
            meter.work,
            source_plan.work().map_err(plan_error)?,
            metadata_plan.work().map_err(plan_error)?,
            state_work,
        ])?;
        for (limit, actual, maximum) in [
            (
                ProfileAuthoringLimit::Entities,
                entities,
                limits.max_entities(),
            ),
            (ProfileAuthoringLimit::Edges, relations, limits.max_edges()),
            (
                ProfileAuthoringLimit::References,
                relations,
                limits.max_references(),
            ),
            (
                ProfileAuthoringLimit::PayloadCells,
                cells,
                limits.max_payload_cells(),
            ),
            (
                ProfileAuthoringLimit::CanonicalBytes,
                bytes,
                limits.max_canonical_bytes(),
            ),
            (ProfileAuthoringLimit::Work, work, limits.max_work()),
        ] {
            require_limit(limit, actual, maximum)?;
        }
        meter
            .control
            .poll()
            .map_err(ProfileAuthoringFailure::Control)?;
        Ok(Self {
            input,
            owners,
            sources: source_plan,
            metadata: metadata_plan,
            state,
            entities,
            relations,
            cells,
            bytes,
            work,
        })
    }

    pub(in crate::canonical_scene::store) const fn entity_count(&self) -> u64 {
        self.entities
    }
    pub(in crate::canonical_scene::store) const fn edge_count(&self) -> u64 {
        self.relations
    }
    pub(in crate::canonical_scene::store) const fn reference_count(&self) -> u64 {
        self.relations
    }
    pub(in crate::canonical_scene::store) const fn payload_cell_count(&self) -> u64 {
        self.cells
    }
    pub(in crate::canonical_scene::store) const fn canonical_bytes(&self) -> u64 {
        self.bytes
    }
    pub(in crate::canonical_scene::store) const fn construction_work(&self) -> u64 {
        self.work
    }
    pub(in crate::canonical_scene::store) const fn scratch_bytes(&self) -> u64 {
        0
    }

    pub(in crate::canonical_scene::store) const fn source_plan(&self) -> SourceStoragePlan {
        self.sources
    }
    pub(in crate::canonical_scene::store) const fn metadata_plan(&self) -> MetadataStoragePlan {
        self.metadata
    }
    pub(in crate::canonical_scene::store) const fn state_plan(&self) -> ProfileStatePlan {
        self.state
    }
}

struct DescriptorMeter<'a, C> {
    control: &'a mut C,
    limits: SceneValidationLimits,
    work: u64,
}

impl<C: CanonicalAuthoringControl> DescriptorMeter<'_, C> {
    fn unit<T: Copy>(
        &mut self,
        action: impl Fn() -> Result<T, ProfileAuthoringSemanticError> + Copy,
    ) -> Result<T, ProfileAuthoringFailure<C::Error>> {
        let next = add(self.work, 1)?;
        require_limit(ProfileAuthoringLimit::Work, next, self.limits.max_work())?;
        let result = self
            .control
            .run_copy_unit(SceneValidationWork::Traversal, action)
            .map_err(ProfileAuthoringFailure::Control)?;
        self.work = next;
        if next.is_multiple_of(SCENE_VALIDATION_POLL_INTERVAL) {
            self.control
                .poll()
                .map_err(ProfileAuthoringFailure::Control)?;
        }
        result.map_err(ProfileAuthoringFailure::Semantic)
    }
}

fn metadata_lanes(
    value: ExtensionValueRef<'_>,
    limits: SceneValidationLimits,
) -> Result<[u64; 7], ProfileAuthoringSemanticError> {
    let mut lanes = [0; 7];
    match value {
        ExtensionValueRef::Bool(_) => lanes[2] = 1,
        ExtensionValueRef::I64(_) => lanes[3] = 1,
        ExtensionValueRef::U64(_) => lanes[4] = 1,
        ExtensionValueRef::F64(_) => lanes[5] = 1,
        ExtensionValueRef::String(value) => {
            lanes[0] = length(value.len())?;
            require_limit(
                ProfileAuthoringLimit::MetadataStringBytes,
                lanes[0],
                length(limits.max_metadata_string_bytes())?,
            )?;
        }
        ExtensionValueRef::Bytes {
            media_type,
            payload,
        } => {
            lanes[0] = length(media_type.as_str().len())?;
            lanes[1] = length(payload.len())?;
        }
        ExtensionValueRef::Vec2(_) => lanes[6] = 2,
        ExtensionValueRef::Vec3(_) => lanes[6] = 3,
        ExtensionValueRef::Vec4(_) | ExtensionValueRef::Color(_) => lanes[6] = 4,
        ExtensionValueRef::Mat4(_) => lanes[6] = 16,
        ExtensionValueRef::DenseArray(array) => {
            let (lane, count, width) = match array {
                ExtensionArrayRef::Bool(v) => (2, v.len(), 1),
                ExtensionArrayRef::I64(v) => (3, v.len(), 1),
                ExtensionArrayRef::U64(v) => (4, v.len(), 1),
                ExtensionArrayRef::F64(v) => (5, v.len(), 1),
                ExtensionArrayRef::Vec2(v) => (6, v.len(), 2),
                ExtensionArrayRef::Vec3(v) => (6, v.len(), 3),
                ExtensionArrayRef::Vec4(v) => (6, v.len(), 4),
                ExtensionArrayRef::Color(v) => (6, v.len(), 4),
                ExtensionArrayRef::Mat4(v) => (6, v.len(), 16),
            };
            lanes[lane] = mul(length(count)?, width)?;
        }
    }
    Ok(lanes)
}

fn lane_bytes(lanes: [u64; 7]) -> Result<u64, ProfileAuthoringSemanticError> {
    lanes
        .into_iter()
        .zip([1, 1, 1, 8, 8, 8, 4])
        .try_fold(0, |total, (count, width)| add(total, mul(count, width)?))
}

fn storage_bytes<const N: usize>(
    plans: [CapacityPlan; N],
) -> Result<u64, ProfileAuthoringSemanticError> {
    plans.into_iter().try_fold(0, |bytes, plan| {
        add(
            bytes,
            plan.finish(0, plan.desired_capacity())
                .map_err(|_| overflow())?,
        )
    })
}

pub(super) fn require_limit(
    limit: ProfileAuthoringLimit,
    actual: u64,
    maximum: u64,
) -> Result<(), ProfileAuthoringSemanticError> {
    if actual <= maximum {
        Ok(())
    } else {
        Err(ProfileAuthoringSemanticError::LimitExceeded {
            limit,
            actual,
            maximum,
        })
    }
}

fn domain(value: usize, collection: &'static str) -> Result<u64, ProfileAuthoringSemanticError> {
    domain_u64(length(value)?, collection)
}
fn domain_u64(value: u64, collection: &'static str) -> Result<u64, ProfileAuthoringSemanticError> {
    u32::try_from(value)
        .map(u64::from)
        .map_err(|_| ProfileAuthoringSemanticError::CountDomainTooLarge { collection })
}
fn length(value: usize) -> Result<u64, ProfileAuthoringSemanticError> {
    u64::try_from(value).map_err(|_| overflow())
}
fn add(left: u64, right: u64) -> Result<u64, ProfileAuthoringSemanticError> {
    left.checked_add(right).ok_or_else(overflow)
}
fn mul(left: u64, right: u64) -> Result<u64, ProfileAuthoringSemanticError> {
    left.checked_mul(right).ok_or_else(overflow)
}
fn sum<const N: usize>(values: [u64; N]) -> Result<u64, ProfileAuthoringSemanticError> {
    values.into_iter().try_fold(0, add)
}
fn overflow() -> ProfileAuthoringSemanticError {
    ProfileAuthoringSemanticError::AccountingOverflow {
        dimension: "profile descriptor measurement",
    }
}
fn plan_error(_: StorePlanError) -> ProfileAuthoringSemanticError {
    overflow()
}
