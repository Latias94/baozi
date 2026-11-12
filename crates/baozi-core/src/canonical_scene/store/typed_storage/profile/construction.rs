//! Source-bound descriptor measurement for the three actual retained profile owners.

use std::mem::size_of;

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::{
    CanonicalAuthoringControl, ProfileAuthoringBatch, ProvenanceNodeAuthoring,
    ResourceIdentityStability,
};
use crate::extension::{ExtensionArrayRef, ExtensionValueRef};
use crate::provenance::{OperationKind, SourceObjectLocator};
use crate::{SCENE_VALIDATION_POLL_INTERVAL, SceneValidationLimits, SceneValidationWork};

use super::build::{LineageStoragePlan, MetadataStoragePlan, ProfileStatePlan};
use super::*;

/// Only real owner buckets are temporary. No authored-row permutation or proof is retained.
#[derive(Clone, Copy, Default)]
pub(in crate::canonical_scene::store) struct MetadataOwnerBucket {
    pub(super) count: u32,
    pub(super) cursor: u32,
    pub(super) last_input: Option<u32>,
}

#[derive(Debug)]
pub(in crate::canonical_scene::store) struct ProfileConstruction<'input, 'nodes> {
    pub(super) input: ProfileAuthoringBatch<'input>,
    pub(super) owners: ProfileOwnerCatalog<'nodes>,
    pub(super) limits: SceneValidationLimits,
    pub(super) lineage: LineageStoragePlan,
    pub(super) metadata: MetadataStoragePlan,
    pub(super) state: ProfileStatePlan,
    pub(super) buckets: CapacityPlan,
    entities: u64,
    relations: u64,
    cells: u64,
    bytes: u64,
    work: u64,
    scratch: u64,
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
        let lineage = input.lineage();
        let mut rows = meter.unit(|| {
            Ok([
                domain(lineage.resources().len(), "observed resources")?,
                domain(lineage.source_identities().len(), "source identities")?,
                domain(lineage.provenance_nodes().len(), "provenance nodes")?,
                0,
                0,
                0,
                0,
            ])
        })?;
        domain_u64(owners.owner_count(), "profile owners")?;
        let mut wide = 0;
        let mut digests = 0;
        let mut cells = 0;
        for resource in lineage.resources() {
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
            rows[6] = add(rows[6], text)?;
            cells = add(cells, logical)?;
        }
        for source in lineage.source_identities() {
            let (text, values, digest, logical) = meter.unit(|| {
                let format = length(source.format().as_str().len())?;
                let display = source
                    .display_name()
                    .map_or(Ok(0), |name| length(name.as_str().len()))?;
                let (locator_text, values, locator_cells) = match source.locator() {
                    SourceObjectLocator::Indexed { .. } => (0, 1, 9),
                    SourceObjectLocator::Structural(locator) => {
                        let values = u64::from(locator.wide_value_count());
                        (0, values, add(2, mul(values, 8)?)?)
                    }
                    SourceObjectLocator::Namespaced(locator) => {
                        let text = add(
                            length(locator.schema_id().name().as_str().len())?,
                            length(locator.value().as_str().len())?,
                        )?;
                        (text, 0, add(5, text)?)
                    }
                };
                Ok((
                    sum([format, display, locator_text])?,
                    values,
                    if source.content_digest().is_some() {
                        32
                    } else {
                        0
                    },
                    sum([format, display, locator_cells, 4])?,
                ))
            })?;
            rows[6] = add(rows[6], text)?;
            wide = add(wide, values)?;
            digests = add(digests, digest)?;
            cells = add(cells, logical)?;
        }
        let mut source_nodes = 0;
        for node in lineage.provenance_nodes() {
            let (parents, kind_cells, text) = meter.unit(|| match node {
                ProvenanceNodeAuthoring::Source { dependencies, .. } => {
                    let parents = domain(dependencies.len(), "provenance parents")?;
                    Ok((parents, add(1, parents)?, 0))
                }
                ProvenanceNodeAuthoring::Operation(operation) => {
                    let (text, kind_cells) = match operation.kind() {
                        OperationKind::Namespaced(name) => {
                            let text = length(name.as_str().len())?;
                            (text, text)
                        }
                        _ => (0, 1),
                    };
                    let parents = domain(operation.parents().len(), "provenance parents")?;
                    Ok((parents, sum([kind_cells, 4, parents])?, text))
                }
            })?;
            rows[5] = add(rows[5], parents)?;
            rows[6] = add(rows[6], text)?;
            cells = add(cells, kind_cells)?;
            if let ProvenanceNodeAuthoring::Operation(value) = node {
                rows[3] = add(rows[3], 1)?;
                digests = add(digests, 32)?;
                for evidence in value.evidence() {
                    let (text, digest) = meter.unit(|| {
                        Ok((
                            length(evidence.code().as_str().len())?,
                            if evidence.digest().is_some() { 32 } else { 0 },
                        ))
                    })?;
                    rows[4] = add(rows[4], 1)?;
                    rows[6] = add(rows[6], text)?;
                    wide = add(wide, 1)?;
                    digests = add(digests, digest)?;
                    cells = add(cells, add(text, 3)?)?;
                }
            } else {
                source_nodes = add(source_nodes, 1)?;
            }
        }
        let mut attachments = 0;
        for owner in lineage.owner_provenance() {
            let count =
                meter.unit(|| domain(owner.provenance().len(), "owner provenance attachments"))?;
            attachments = add(attachments, count)?;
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
        for count in rows
            .into_iter()
            .chain(pools)
            .chain([wide, digests, attachments])
        {
            domain_u64(count, "profile typed pool")?;
        }
        cells = add(cells, sum(pools)?)?;
        let entities = sum([rows[0], rows[1], rows[2]])?;
        let relations = sum([rows[1], source_nodes, rows[5], attachments, entries])?;
        let bucket_count = if entries == 0 {
            0
        } else {
            add(owners.owner_count(), rows[1])?
        };
        let lineage_plan = LineageStoragePlan::new(rows, wide, digests).map_err(plan_error)?;
        let metadata_plan = MetadataStoragePlan::new(pools, entries).map_err(plan_error)?;
        let state = ProfileStatePlan::for_output(1, owners.owner_count(), attachments, entries)
            .map_err(plan_error)?;
        let buckets = super::super::build::capacity::<MetadataOwnerBucket>(bucket_count)
            .map_err(plan_error)?;
        let scratch = buckets.envelope_delta_bytes().map_err(|cause| {
            ProfileAuthoringSemanticError::ScratchCapacity {
                resource: "profile metadata owner buckets",
                cause,
            }
        })?;
        let bytes = sum([
            length(size_of::<ProfileStorage>())?,
            length(size_of::<ProfileState>())?,
            length(size_of::<LineageSegment>())?,
            length(size_of::<MetadataPayloads>())?,
            storage_bytes(lineage_plan.capacities())?,
            storage_bytes(metadata_plan.capacities())?,
            storage_bytes(state.capacities())?,
        ])?;
        let state_work = state
            .fresh_work(lineage.owner_provenance().len() as u64, bucket_count)
            .map_err(plan_error)?;
        let work = sum([
            meter.work,
            lineage_plan.work().map_err(plan_error)?,
            metadata_plan.work().map_err(plan_error)?,
            state_work,
            bucket_count,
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
            (
                ProfileAuthoringLimit::ScratchBytes,
                scratch,
                limits.max_scratch_bytes(),
            ),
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
            limits,
            lineage: lineage_plan,
            metadata: metadata_plan,
            state,
            buckets,
            entities,
            relations,
            cells,
            bytes,
            work,
            scratch,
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
        self.scratch
    }

    pub(in crate::canonical_scene::store) const fn lineage_plan(&self) -> LineageStoragePlan {
        self.lineage
    }
    pub(in crate::canonical_scene::store) const fn metadata_plan(&self) -> MetadataStoragePlan {
        self.metadata
    }
    pub(in crate::canonical_scene::store) const fn state_plan(&self) -> ProfileStatePlan {
        self.state
    }
    pub(in crate::canonical_scene::store) const fn bucket_plan(&self) -> CapacityPlan {
        self.buckets
    }
    pub(in crate::canonical_scene::store) fn state_work(&self) -> Result<u64, StorePlanError> {
        self.state.fresh_work(
            self.input.lineage().owner_provenance().len() as u64,
            self.buckets.desired_capacity() as u64,
        )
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
