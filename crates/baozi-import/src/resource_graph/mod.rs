mod depth;
mod observations;

pub use observations::{
    ImportResource, ImportResources, ResourceIdentity, ResourceIdentityStability, ResourceKind,
    ResourceRecordId, ResourceReference, ResourceReferenceDetail, ResourceRequest,
    ResourceRequestOutcome, ResourceSessionOpaqueReason, ResourceUnavailableClass,
    ResourceUnavailableCode, SnapshotDigest,
};

use crate::dependency::{
    CachedDependencyFailure, CachedDependencyIoCode, CachedDependencyUnavailable, DependencyCache,
    DependencyCacheCapacityError, DependencyCacheEntry, DependencyCacheStorage, DependencyIdentity,
    DependencyRequirement, DependencyRoleId, SharedDependencySnapshot,
};
use crate::error::ScopeAbortCause;
use crate::ledger::{ImportDimension, ImportLedgerPhase};
use crate::limits::ResourceLimits;
use crate::metered_storage::{AccountedVec, capacity_plan_cause};
use crate::resource_hash::chunked_sha256;
use crate::store::{ImportRootExecution, ImportRootWorkLayout, ImportStoreReservation};
use baozi_io::__semantic_identity::StableResourceIdentitySchema;
use baozi_io::{AssetPath, AuthorityDomain};
use baozi_operation::{CapacityPlan, CapacityPlanError};
use std::sync::Arc;

#[derive(Debug)]
pub(crate) enum ResourceGraphError {
    Scope(ScopeAbortCause),
    Limit { resource: &'static str, limit: u64 },
    Allocation { resource: &'static str },
    Cycle,
    DanglingNode,
    IncompleteRelation,
    StaleRelation,
    AlreadySealed,
    IdentityMismatch,
    MissingPrimary,
    Overflow,
}

impl ResourceGraphError {
    pub(crate) fn into_scope_cause(self) -> ScopeAbortCause {
        match self {
            Self::Scope(cause) => cause,
            Self::Limit { resource, limit } => ScopeAbortCause::ResourceLimit { resource, limit },
            Self::Allocation { resource } => ScopeAbortCause::Allocation { resource },
            Self::Cycle => ScopeAbortCause::DescriptorContract {
                code: "resource-graph-cycle",
            },
            Self::DanglingNode => ScopeAbortCause::DescriptorContract {
                code: "resource-graph-dangling-node",
            },
            Self::IncompleteRelation => ScopeAbortCause::DescriptorContract {
                code: "resource-graph-incomplete-relation",
            },
            Self::StaleRelation => ScopeAbortCause::DescriptorContract {
                code: "resource-graph-stale-relation",
            },
            Self::AlreadySealed => ScopeAbortCause::DescriptorContract {
                code: "resource-graph-already-sealed",
            },
            Self::IdentityMismatch => ScopeAbortCause::DescriptorContract {
                code: "resource-acquisition-identity-mismatch",
            },
            Self::MissingPrimary => ScopeAbortCause::DescriptorContract {
                code: "resource-graph-primary-missing",
            },
            Self::Overflow => ScopeAbortCause::ResourceLimit {
                resource: "resource-graph-counter",
                limit: u64::MAX,
            },
        }
    }
}

#[derive(Debug)]
struct GraphNode {
    exact_identity: DependencyIdentity,
    observation: ImportResource,
    first_outgoing: Option<usize>,
    last_outgoing: Option<usize>,
    outgoing_count: usize,
    depth: u64,
    depth_visit: depth::DepthVisit,
    // Paths drop before the reservations covering their backing strings.
    _exact_path_storage: ImportStoreReservation,
}

#[derive(Debug)]
struct GraphRelation {
    observation: ResourceRequest,
    next_outgoing: Option<usize>,
}

struct OutgoingRelations<'graph> {
    relations: &'graph [GraphRelation],
    next: Option<usize>,
    remaining: usize,
    terminal_checked: bool,
}

impl<'graph> Iterator for OutgoingRelations<'graph> {
    type Item = Result<&'graph GraphRelation, ResourceGraphError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            if self.terminal_checked {
                return None;
            }
            self.terminal_checked = true;
            return self
                .next
                .take()
                .map(|_| Err(ResourceGraphError::DanglingNode));
        }
        let Some(index) = self.next else {
            self.remaining = 0;
            self.terminal_checked = true;
            return Some(Err(ResourceGraphError::DanglingNode));
        };
        let Some(relation) = self.relations.get(index) else {
            self.remaining = 0;
            self.terminal_checked = true;
            return Some(Err(ResourceGraphError::DanglingNode));
        };
        self.next = relation.next_outgoing;
        self.remaining -= 1;
        Some(Ok(relation))
    }
}

#[derive(Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "the existing-target branch moves its admitted scratch vector owner without a second allocation"
)]
enum TargetAdmission {
    Existing {
        index: usize,
        depth_updates: AccountedVec<DepthUpdate>,
    },
    New {
        depth: u64,
    },
}

#[derive(Debug, Clone, Copy)]
struct DepthUpdate {
    index: usize,
    depth: u64,
}

/// Validated coordinates for the final allocation-free relation commit.
struct RelationCommit {
    source: usize,
    first_outgoing: Option<usize>,
    last_outgoing: Option<usize>,
    next_outgoing_count: usize,
    next_pending_relations: u64,
    next_relation_count: u64,
}

pub(crate) enum ResourceAcquisitionState {
    Available {
        cache_index: usize,
        bytes: Arc<SharedDependencySnapshot>,
        stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
    },
    Failed {
        cache_index: usize,
        stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
    },
    Resolving,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ResourceUnavailableDisposition {
    class: ResourceUnavailableClass,
    code: ResourceUnavailableCode,
    stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
}

/// One admitted logical request that must reach exactly one terminal relation.
pub(crate) struct PendingResourceRelation {
    source: usize,
    role: DependencyRoleId,
    requirement: DependencyRequirement,
    authored_reference: ResourceReferenceDetail,
    target: Option<TargetAdmission>,
    prepared_revision: u64,
}

impl PendingResourceRelation {
    pub(crate) const fn requirement(&self) -> DependencyRequirement {
        self.requirement
    }

    /// Called only after the request's real normalization and authorization succeeded.
    pub(crate) fn record_admitted_reference(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        spelling: &str,
    ) -> Result<(), ResourceGraphError> {
        self.authored_reference = reference_detail(exec, spelling)?;
        Ok(())
    }
}

pub(crate) struct AvailableResourceIdentity<'a> {
    exact: &'a DependencyIdentity,
    normalized: &'a AssetPath,
    stable_schema: Option<&'static StableResourceIdentitySchema>,
}

impl<'a> AvailableResourceIdentity<'a> {
    pub(crate) const fn new(
        exact: &'a DependencyIdentity,
        normalized: &'a AssetPath,
        stable_schema: Option<&'static StableResourceIdentitySchema>,
    ) -> Self {
        Self {
            exact,
            normalized,
            stable_schema,
        }
    }
}

/// One session-owned graph. `DependencyCache` remains the sole physical acquisition cache.
pub(crate) struct ResourceGraph {
    cache: DependencyCache,
    limits: ResourceLimits,
    nodes: AccountedVec<GraphNode>,
    relations: AccountedVec<GraphRelation>,
    cache_to_node: AccountedVec<Option<usize>>,
    primary: Option<usize>,
    relation_count: u64,
    pending_relations: u64,
    maximum_depth: u64,
    depth_epoch: u64,
    sealed_resources: Option<ImportResources>,
}

impl ResourceGraph {
    pub(crate) fn new(limits: ResourceLimits) -> Self {
        Self {
            cache: DependencyCache::new(),
            limits,
            nodes: AccountedVec::new(),
            relations: AccountedVec::new(),
            cache_to_node: AccountedVec::new(),
            primary: None,
            relation_count: 0,
            pending_relations: 0,
            maximum_depth: 0,
            depth_epoch: 0,
            sealed_resources: None,
        }
    }

    pub(crate) fn set_limits(&mut self, limits: ResourceLimits) -> Result<(), ResourceGraphError> {
        if self.sealed_resources.is_some() {
            return Err(ResourceGraphError::AlreadySealed);
        }
        self.limits = limits;
        self.validate_current_limits()
    }

    pub(crate) fn origin_identity(&self, cache_index: usize) -> Option<&DependencyIdentity> {
        self.cache.available_identity(cache_index)
    }

    pub(crate) fn acquisition_state(
        &self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
    ) -> Result<Option<ResourceAcquisitionState>, ResourceGraphError> {
        Ok(self
            .cache
            .get(exec, identity)
            .map_err(ResourceGraphError::Scope)?
            .map(|(cache_index, entry)| match entry {
                DependencyCacheEntry::Available(snapshot) => ResourceAcquisitionState::Available {
                    cache_index,
                    bytes: Arc::clone(&snapshot.bytes),
                    stable_identity_schema: snapshot.stable_identity_schema,
                },
                DependencyCacheEntry::Failed(failure) => ResourceAcquisitionState::Failed {
                    cache_index,
                    stable_identity_schema: failure.stable_identity_schema(),
                },
                DependencyCacheEntry::Resolving => ResourceAcquisitionState::Resolving,
            }))
    }

    pub(crate) fn reserve_acquisition_capacity(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
    ) -> Result<(), ResourceGraphError> {
        let plan = self.cache.capacity_plan().map_err(dependency_cache_error)?;
        if !plan.requires_apply() {
            return Ok(());
        }
        let entry_envelope = plan
            .temporary_envelope_bytes(DependencyCacheStorage::Entries)
            .map_err(dependency_cache_error)?;
        let index_envelope = plan
            .temporary_envelope_bytes(DependencyCacheStorage::Index)
            .map_err(dependency_cache_error)?;
        let mut entry_reservation = self
            .cache
            .take_capacity_reservation(DependencyCacheStorage::Entries);
        let mut index_reservation = self
            .cache
            .take_capacity_reservation(DependencyCacheStorage::Index);
        let entry_prior_bytes = entry_reservation
            .as_ref()
            .map_or(0, ImportStoreReservation::bytes);
        let index_prior_bytes = index_reservation
            .as_ref()
            .map_or(0, ImportStoreReservation::bytes);

        if let Err(cause) = grow_acquisition_reservation(
            exec,
            DependencyCacheStorage::Entries,
            entry_envelope,
            &mut entry_reservation,
        ) {
            restore_acquisition_reservations(
                &mut self.cache,
                exec,
                entry_reservation,
                entry_prior_bytes,
                index_reservation,
                index_prior_bytes,
            );
            return Err(ResourceGraphError::Scope(cause));
        }
        if let Err(cause) = grow_acquisition_reservation(
            exec,
            DependencyCacheStorage::Index,
            index_envelope,
            &mut index_reservation,
        ) {
            restore_acquisition_reservations(
                &mut self.cache,
                exec,
                entry_reservation,
                entry_prior_bytes,
                index_reservation,
                index_prior_bytes,
            );
            return Err(ResourceGraphError::Scope(cause));
        }

        let actual = match self.cache.apply_capacity_plan(exec, plan) {
            Ok(actual) => actual,
            Err(cause) => {
                restore_acquisition_reservations(
                    &mut self.cache,
                    exec,
                    entry_reservation,
                    entry_prior_bytes,
                    index_reservation,
                    index_prior_bytes,
                );
                return Err(dependency_cache_error(cause));
            }
        };

        let mut resize_failure = None;
        for (storage, reservation) in [
            (DependencyCacheStorage::Entries, &mut entry_reservation),
            (DependencyCacheStorage::Index, &mut index_reservation),
        ] {
            let Some(retained_bytes) = actual.retained_bytes(storage) else {
                continue;
            };
            let Some(reservation) = reservation.as_mut() else {
                resize_failure = Some(ScopeAbortCause::DescriptorContract {
                    code: "dependency-cache-capacity-reservation-missing",
                });
                continue;
            };
            if let Err(cause) = exec.resize(reservation, retained_bytes) {
                resize_failure.get_or_insert_with(|| cause.into_scope_abort_cause());
            }
        }
        self.cache
            .retain_capacity_reservation(DependencyCacheStorage::Entries, entry_reservation);
        self.cache
            .retain_capacity_reservation(DependencyCacheStorage::Index, index_reservation);
        if let Some(cause) = resize_failure {
            return Err(ResourceGraphError::Scope(cause));
        }
        Ok(())
    }

    pub(crate) fn begin_acquisition(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: DependencyIdentity,
        identity_path_reservation: ImportStoreReservation,
    ) -> Result<bool, ResourceGraphError> {
        self.cache
            .mark_resolving(exec, identity, identity_path_reservation)
            .map_err(ResourceGraphError::Scope)
    }

    pub(crate) fn complete_acquisition(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
        bytes: Arc<SharedDependencySnapshot>,
        stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
    ) -> Result<usize, ResourceGraphError> {
        self.cache
            .store_available(exec, identity, bytes, stable_identity_schema)
            .map_err(ResourceGraphError::Scope)?
            .ok_or(ResourceGraphError::DanglingNode)
    }

    pub(crate) fn abandon_acquisition(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
    ) -> Result<(), ResourceGraphError> {
        self.cache
            .remove_resolving(exec, identity)
            .map_err(ResourceGraphError::Scope)?
            .then_some(())
            .ok_or(ResourceGraphError::DanglingNode)
    }

    pub(crate) fn complete_failed_acquisition(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
        cause: ScopeAbortCause,
        stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
    ) -> Result<usize, ScopeAbortCause> {
        self.cache
            .store_failed(exec, identity, cause, stable_identity_schema)
    }

    pub(crate) fn cached_failure(
        &self,
        cache_index: usize,
    ) -> Result<&CachedDependencyFailure, ResourceGraphError> {
        self.cache
            .failed(cache_index)
            .ok_or(ResourceGraphError::DanglingNode)
    }

    pub(crate) fn bind_primary(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        authority: &AuthorityDomain,
        path: &AssetPath,
        bytes: &[u8],
    ) -> Result<(), ResourceGraphError> {
        if self.primary.is_some() || self.sealed_resources.is_some() {
            return Err(ResourceGraphError::AlreadySealed);
        }
        self.require_node_capacity(1)?;
        charge_attempted(exec, ImportDimension::ResourceGraphNodes, 1)?;
        self.nodes
            .try_reserve(1, "resource-graph-nodes", |bytes| {
                reserve_graph_storage(exec, bytes)
            })
            .map_err(ResourceGraphError::Scope)?;
        let content_digest = chunked_sha256(exec, bytes, ImportDimension::WorkUnits)
            .map(SnapshotDigest::from_bytes)
            .map_err(ResourceGraphError::Scope)?;
        let exact_path = clone_graph_path(exec, path, "resource-graph-primary-identity")?;
        let public_identity = resource_identity(
            exec,
            path,
            ResourceSessionOpaqueReason::UnregisteredCallerIdentity,
            "resource-graph-primary-public-identity",
        )?;
        let node = GraphNode {
            exact_identity: DependencyIdentity::new(authority.clone(), exact_path.0),
            observation: ImportResource {
                id: ResourceRecordId(0),
                kind: ResourceKind::Primary,
                identity: public_identity.0,
                byte_length: u64::try_from(bytes.len())
                    .map_err(|_| ResourceGraphError::Overflow)?,
                content_digest,
                _identity_storage: public_identity.1,
            },
            first_outgoing: None,
            last_outgoing: None,
            outgoing_count: 0,
            depth: 0,
            depth_visit: depth::DepthVisit::default(),
            _exact_path_storage: exact_path.1,
        };
        exec.poll()
            .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
        charge_consumed(exec, ImportDimension::ResourceGraphNodes, 1)?;
        self.nodes.push_reserved_infallible(node);
        self.primary = Some(0);
        Ok(())
    }

    pub(crate) fn source_for_primary(&self) -> Result<usize, ResourceGraphError> {
        self.primary.ok_or(ResourceGraphError::MissingPrimary)
    }

    /// Reuses the digest of the immutable primary snapshot without hashing it again.
    pub(crate) fn primary_content_digest(&self) -> Result<SnapshotDigest, ResourceGraphError> {
        self.nodes
            .get(self.source_for_primary()?)
            .map(|node| node.observation.content_digest)
            .ok_or(ResourceGraphError::DanglingNode)
    }

    pub(crate) fn source_for_cache(&self, cache_index: usize) -> Result<usize, ResourceGraphError> {
        self.cache_to_node
            .get(cache_index)
            .and_then(|entry| *entry)
            .filter(|index| self.nodes.get(*index).is_some())
            .ok_or(ResourceGraphError::DanglingNode)
    }

    pub(crate) fn begin_relation(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        source: usize,
        role: &DependencyRoleId,
        requirement: DependencyRequirement,
        raw_reference: &str,
    ) -> Result<PendingResourceRelation, ResourceGraphError> {
        if self.sealed_resources.is_some() {
            return Err(ResourceGraphError::AlreadySealed);
        }
        self.nodes
            .get(source)
            .ok_or(ResourceGraphError::DanglingNode)?;
        let next = self
            .relation_count
            .checked_add(self.pending_relations)
            .and_then(|value| value.checked_add(1))
            .ok_or(ResourceGraphError::Overflow)?;
        if next > u64::try_from(self.limits.max_resource_graph_relations).unwrap_or(u64::MAX) {
            return Err(ResourceGraphError::Limit {
                resource: "max_resource_graph_relations",
                limit: self.limits.max_resource_graph_relations as u64,
            });
        }
        charge_attempted(exec, ImportDimension::ResourceGraphRelations, 1)?;
        charge_graph_work(exec, 1)?;
        self.relations
            .try_reserve(1, "resource-graph-relations", |bytes| {
                reserve_graph_storage(exec, bytes)
            })
            .map_err(ResourceGraphError::Scope)?;
        let authored_reference = ResourceReferenceDetail {
            spelling: None,
            byte_length: raw_reference.len(),
            truncated: false,
            _storage: None,
        };
        self.pending_relations = self
            .pending_relations
            .checked_add(1)
            .ok_or(ResourceGraphError::Overflow)?;
        Ok(PendingResourceRelation {
            source,
            role: role.clone(),
            requirement,
            authored_reference,
            target: None,
            prepared_revision: self.relation_count,
        })
    }

    pub(crate) fn prepare_target(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        pending: &mut PendingResourceRelation,
        identity: &DependencyIdentity,
    ) -> Result<(), ResourceGraphError> {
        if pending.target.is_some() {
            return Err(ResourceGraphError::IncompleteRelation);
        }
        pending.prepared_revision = self.relation_count;
        let source_depth = self
            .nodes
            .get(pending.source)
            .map(|node| node.depth)
            .ok_or(ResourceGraphError::DanglingNode)?;
        let depth = source_depth
            .checked_add(1)
            .ok_or(ResourceGraphError::Overflow)?;
        if depth > u64::try_from(self.limits.max_resource_graph_depth).unwrap_or(u64::MAX) {
            return Err(ResourceGraphError::Limit {
                resource: "max_resource_graph_depth",
                limit: self.limits.max_resource_graph_depth as u64,
            });
        }
        if let Some(target) = self.find_node(exec, identity)? {
            let depth_updates = self.plan_existing_target(exec, target, pending.source, depth)?;
            pending.target = Some(TargetAdmission::Existing {
                index: target,
                depth_updates,
            });
            return Ok(());
        }
        self.require_node_capacity(1)?;
        charge_attempted(exec, ImportDimension::ResourceGraphNodes, 1)?;
        self.nodes
            .try_reserve(1, "resource-graph-nodes", |bytes| {
                reserve_graph_storage(exec, bytes)
            })
            .map_err(ResourceGraphError::Scope)?;
        pending.target = Some(TargetAdmission::New { depth });
        Ok(())
    }

    pub(crate) fn complete_available(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        mut pending: PendingResourceRelation,
        cache_index: usize,
        bytes: &[u8],
        identity: AvailableResourceIdentity<'_>,
    ) -> Result<(), ResourceGraphError> {
        if pending.prepared_revision != self.relation_count {
            return Err(ResourceGraphError::StaleRelation);
        }
        if identity.stable_schema.is_some() && identity.exact.path() != identity.normalized {
            return Err(ResourceGraphError::IdentityMismatch);
        }
        let target_admission = pending
            .target
            .take()
            .ok_or(ResourceGraphError::IncompleteRelation)?;
        let Some((cached_identity, snapshot)) = self.cache.available_snapshot(cache_index) else {
            return Err(ResourceGraphError::DanglingNode);
        };
        // Compare the exact immutable snapshot slice, without scanning encoded bytes again.
        if cached_identity != identity.exact || !std::ptr::eq(snapshot.bytes.bytes(), bytes) {
            return Err(ResourceGraphError::IdentityMismatch);
        }
        let byte_length = u64::try_from(bytes.len()).map_err(|_| ResourceGraphError::Overflow)?;
        let content_digest = snapshot
            .bytes
            .content_digest(exec)
            .map_err(ResourceGraphError::Scope)?;
        let (target, new_node, depth_updates) = match target_admission {
            TargetAdmission::Existing {
                index,
                depth_updates,
            } => {
                let node = self
                    .nodes
                    .get(index)
                    .ok_or(ResourceGraphError::DanglingNode)?;
                if &node.exact_identity != identity.exact
                    || node.observation.byte_length != byte_length
                    || node.observation.content_digest != content_digest
                {
                    return Err(ResourceGraphError::IdentityMismatch);
                }
                (index, None, depth_updates)
            }
            TargetAdmission::New { depth } => {
                if !self.nodes.has_slots(1) {
                    return Err(ResourceGraphError::Allocation {
                        resource: "resource-graph-node-slot",
                    });
                }
                let exact_path =
                    clone_graph_path(exec, identity.exact.path(), "resource-graph-node-identity")?;
                let public_identity = resource_identity_for_resolution(
                    exec,
                    identity.exact.path(),
                    identity.stable_schema,
                    "resource-graph-node-public-identity",
                )?;
                let node = GraphNode {
                    exact_identity: DependencyIdentity::new(
                        identity.exact.authority().clone(),
                        exact_path.0,
                    ),
                    observation: ImportResource {
                        id: ResourceRecordId(self.nodes.len()),
                        kind: ResourceKind::Dependency,
                        identity: public_identity.0,
                        byte_length,
                        content_digest,
                        _identity_storage: public_identity.1,
                    },
                    first_outgoing: None,
                    last_outgoing: None,
                    outgoing_count: 0,
                    depth,
                    depth_visit: depth::DepthVisit::default(),
                    _exact_path_storage: exact_path.1,
                };
                (self.nodes.len(), Some(node), AccountedVec::new())
            }
        };
        self.prepare_cache_binding(exec, cache_index, target)?;
        let reference = resource_identity_for_resolution(
            exec,
            identity.normalized,
            identity.stable_schema,
            "resource-graph-normalized-reference",
        )?;
        let relation = self.prepare_relation(&pending)?;
        let group = exec
            .bind_group([ImportDimension::ResourceGraphWork])
            .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
        for update in &*depth_updates {
            charge_bound_graph_work(exec, &group, 1)?;
            self.nodes
                .get(update.index)
                .ok_or(ResourceGraphError::DanglingNode)?;
        }
        exec.poll()
            .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
        exec.charge_consumed_batch(&[
            (
                ImportDimension::ResourceGraphNodes,
                u64::from(new_node.is_some()),
            ),
            (ImportDimension::ResourceGraphRelations, 1),
        ])
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;

        // All allocation, validation, and fallible operation accounting precede this commit.
        // No observer or control callback can see a partially linked edge/depth update.
        if let Some(node) = new_node {
            self.maximum_depth = self.maximum_depth.max(node.depth);
            self.nodes.push_reserved_infallible(node);
        }
        self.cache_to_node[cache_index] = Some(target);
        self.commit_relation(
            pending,
            (
                ResourceReference::Normalized(reference.0),
                Some(reference.1),
            ),
            (
                ResourceRequestOutcome::Available {
                    target: ResourceRecordId(target),
                },
                None,
            ),
            relation,
        );
        for update in &*depth_updates {
            let node = &mut self.nodes[update.index];
            node.depth = node.depth.max(update.depth);
            self.maximum_depth = self.maximum_depth.max(node.depth);
        }
        Ok(())
    }

    pub(crate) fn complete_unavailable(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        pending: PendingResourceRelation,
        normalized: Option<&AssetPath>,
        identity: Option<&DependencyIdentity>,
        disposition: ResourceUnavailableDisposition,
    ) -> Result<(), ResourceGraphError> {
        let ResourceUnavailableDisposition {
            class,
            code,
            stable_identity_schema,
        } = disposition;
        let reference = match normalized {
            Some(path) => {
                let identity = resource_identity_for_resolution(
                    exec,
                    path,
                    stable_identity_schema,
                    "resource-graph-normalized-reference",
                )?;
                (ResourceReference::Normalized(identity.0), Some(identity.1))
            }
            None => (ResourceReference::Rejected { class, code }, None),
        };
        let identity_evidence = identity
            .map(|identity| {
                resource_identity_for_resolution(
                    exec,
                    identity.path(),
                    stable_identity_schema,
                    "resource-graph-unavailable-identity",
                )
            })
            .transpose()?;
        let (identity_evidence, identity_reservation) = match identity_evidence {
            Some((identity, reservation)) => (Some(identity), Some(reservation)),
            None => (None, None),
        };
        self.push_relation(
            exec,
            pending,
            reference,
            (
                ResourceRequestOutcome::Unavailable {
                    class,
                    code,
                    identity_evidence,
                },
                identity_reservation,
            ),
        )
    }

    pub(crate) fn seal(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
    ) -> Result<(), ResourceGraphError> {
        if self.sealed_resources.is_some() {
            return Err(ResourceGraphError::AlreadySealed);
        }
        if self.pending_relations != 0 {
            return Err(ResourceGraphError::IncompleteRelation);
        }
        let primary = self.primary.ok_or(ResourceGraphError::MissingPrimary)?;
        self.nodes
            .get(primary)
            .ok_or(ResourceGraphError::MissingPrimary)?;
        self.validate_relation_storage(exec)?;
        let mut acquired = resource_output_vec(exec, self.nodes.len(), "resource-observations")?;
        let mut requests = resource_output_vec(exec, self.relations.len(), "resource-requests")?;
        exec.poll()
            .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;

        // All fallible admission, relation closure and control precede ownership transfer.
        // IntoIter holds each private arena's backing reservation until its rows are consumed.
        for node in self.nodes.take() {
            acquired.push_reserved_infallible(node.observation);
            // Exact authority/path and adjacency stay private and drop with the remaining row.
        }
        for relation in self.relations.take() {
            requests.push_reserved_infallible(relation.observation);
        }
        self.sealed_resources = Some(ImportResources {
            primary: ResourceRecordId(primary),
            acquired,
            requests,
        });
        Ok(())
    }

    pub(crate) fn take_resources(&mut self) -> Result<ImportResources, ResourceGraphError> {
        self.sealed_resources
            .take()
            .ok_or(ResourceGraphError::IncompleteRelation)
    }

    fn push_relation(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        pending: PendingResourceRelation,
        reference: (ResourceReference, Option<ImportStoreReservation>),
        outcome: (ResourceRequestOutcome, Option<ImportStoreReservation>),
    ) -> Result<(), ResourceGraphError> {
        let commit = self.prepare_relation(&pending)?;
        exec.poll()
            .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
        charge_consumed(exec, ImportDimension::ResourceGraphRelations, 1)?;
        self.commit_relation(pending, reference, outcome, commit);
        Ok(())
    }

    fn prepare_relation(
        &self,
        pending: &PendingResourceRelation,
    ) -> Result<RelationCommit, ResourceGraphError> {
        let node = self
            .nodes
            .get(pending.source)
            .ok_or(ResourceGraphError::DanglingNode)?;
        if !self.relations.has_slots(1) {
            return Err(ResourceGraphError::Allocation {
                resource: "resource-graph-relation-slot",
            });
        }
        if node.outgoing_count == 0 {
            if node.first_outgoing.is_some() || node.last_outgoing.is_some() {
                return Err(ResourceGraphError::DanglingNode);
            }
        } else {
            let first = node
                .first_outgoing
                .ok_or(ResourceGraphError::DanglingNode)?;
            let last = node.last_outgoing.ok_or(ResourceGraphError::DanglingNode)?;
            if self.relations.get(first).is_none()
                || self
                    .relations
                    .get(last)
                    .is_none_or(|relation| relation.next_outgoing.is_some())
            {
                return Err(ResourceGraphError::DanglingNode);
            }
        }
        Ok(RelationCommit {
            source: pending.source,
            first_outgoing: node.first_outgoing,
            last_outgoing: node.last_outgoing,
            next_outgoing_count: node
                .outgoing_count
                .checked_add(1)
                .ok_or(ResourceGraphError::Overflow)?,
            next_pending_relations: self
                .pending_relations
                .checked_sub(1)
                .ok_or(ResourceGraphError::IncompleteRelation)?,
            next_relation_count: self
                .relation_count
                .checked_add(1)
                .ok_or(ResourceGraphError::Overflow)?,
        })
    }

    fn commit_relation(
        &mut self,
        pending: PendingResourceRelation,
        reference: (ResourceReference, Option<ImportStoreReservation>),
        outcome: (ResourceRequestOutcome, Option<ImportStoreReservation>),
        commit: RelationCommit,
    ) {
        let index = self.relations.len();
        self.relations.push_reserved_infallible(GraphRelation {
            observation: ResourceRequest {
                origin: ResourceRecordId(pending.source),
                authored_reference: pending.authored_reference,
                role: pending.role,
                requirement: pending.requirement,
                reference: reference.0,
                outcome: outcome.0,
                _identity_storage: [reference.1, outcome.1],
            },
            next_outgoing: None,
        });
        if let Some(last) = commit.last_outgoing {
            self.relations[last].next_outgoing = Some(index);
        }
        let node = &mut self.nodes[commit.source];
        node.first_outgoing = commit.first_outgoing.or(Some(index));
        node.last_outgoing = Some(index);
        node.outgoing_count = commit.next_outgoing_count;
        self.pending_relations = commit.next_pending_relations;
        self.relation_count = commit.next_relation_count;
    }

    fn prepare_cache_binding(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        cache_index: usize,
        node_index: usize,
    ) -> Result<(), ResourceGraphError> {
        if cache_index >= self.cache_to_node.len() {
            self.cache_to_node
                .try_reserve(
                    cache_index
                        .checked_add(1)
                        .and_then(|len| len.checked_sub(self.cache_to_node.len()))
                        .ok_or(ResourceGraphError::Overflow)?,
                    "resource-graph-cache-index",
                    |bytes| reserve_graph_storage(exec, bytes),
                )
                .map_err(ResourceGraphError::Scope)?;
            let group = exec
                .bind_group([ImportDimension::ResourceGraphWork])
                .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
            while self.cache_to_node.len() <= cache_index {
                charge_bound_graph_work(exec, &group, 1)?;
                self.cache_to_node.push_reserved_infallible(None);
            }
        }
        match self.cache_to_node[cache_index] {
            Some(existing) if existing != node_index => Err(ResourceGraphError::IdentityMismatch),
            _ => Ok(()),
        }
    }

    fn find_node(
        &self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
    ) -> Result<Option<usize>, ResourceGraphError> {
        if let Some(primary) = self.primary {
            let node = self
                .nodes
                .get(primary)
                .ok_or(ResourceGraphError::DanglingNode)?;
            exec.poll()
                .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
            charge_graph_work(exec, 1)?;
            if &node.exact_identity == identity {
                return Ok(Some(primary));
            }
        }
        let Some(cache_index) = self
            .cache
            .controlled_record_index(exec, identity)
            .map_err(ResourceGraphError::Scope)?
        else {
            return Ok(None);
        };
        if self.cache.available_identity(cache_index).is_none() {
            return Ok(None);
        }
        Ok(self
            .cache_to_node
            .get(cache_index)
            .copied()
            .flatten()
            .filter(|index| self.nodes.get(*index).is_some()))
    }

    fn require_node_capacity(&self, additional: usize) -> Result<(), ResourceGraphError> {
        let count = self
            .nodes
            .len()
            .checked_add(additional)
            .ok_or(ResourceGraphError::Overflow)?;
        if count > self.limits.max_resource_graph_nodes {
            return Err(ResourceGraphError::Limit {
                resource: "max_resource_graph_nodes",
                limit: self.limits.max_resource_graph_nodes as u64,
            });
        }
        Ok(())
    }

    fn validate_current_limits(&self) -> Result<(), ResourceGraphError> {
        self.require_node_capacity(0)?;
        if self.relation_count
            > u64::try_from(self.limits.max_resource_graph_relations).unwrap_or(u64::MAX)
        {
            return Err(ResourceGraphError::Limit {
                resource: "max_resource_graph_relations",
                limit: self.limits.max_resource_graph_relations as u64,
            });
        }
        if self.maximum_depth()
            > u64::try_from(self.limits.max_resource_graph_depth).unwrap_or(u64::MAX)
        {
            return Err(ResourceGraphError::Limit {
                resource: "max_resource_graph_depth",
                limit: self.limits.max_resource_graph_depth as u64,
            });
        }
        Ok(())
    }

    fn validate_relation_storage(
        &self,
        exec: &mut ImportRootExecution<'_, '_>,
    ) -> Result<(), ResourceGraphError> {
        let relation_count =
            usize::try_from(self.relation_count).map_err(|_| ResourceGraphError::Overflow)?;
        if relation_count != self.relations.len() {
            return Err(ResourceGraphError::IncompleteRelation);
        }
        let group = exec
            .bind_group([ImportDimension::ResourceGraphWork])
            .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
        let mut declared = 0usize;
        for (index, node) in self.nodes.iter().enumerate() {
            charge_bound_graph_work(exec, &group, 1)?;
            if node.observation.id.index() != index {
                return Err(ResourceGraphError::DanglingNode);
            }
            declared = declared
                .checked_add(node.outgoing_count)
                .ok_or(ResourceGraphError::Overflow)?;
        }
        if declared != self.relations.len() {
            return Err(ResourceGraphError::DanglingNode);
        }
        for relation in &*self.relations {
            charge_bound_graph_work(exec, &group, 1)?;
            if self
                .nodes
                .get(relation.observation.origin.index())
                .is_none()
            {
                return Err(ResourceGraphError::DanglingNode);
            }
            if let ResourceRequestOutcome::Available { target } = relation.observation.outcome
                && self.nodes.get(target.index()).is_none()
            {
                return Err(ResourceGraphError::DanglingNode);
            }
        }
        Ok(())
    }

    fn maximum_depth(&self) -> u64 {
        self.maximum_depth
    }
}

fn reference_detail(
    exec: &mut ImportRootExecution<'_, '_>,
    source: &str,
) -> Result<ResourceReferenceDetail, ResourceGraphError> {
    let mut end = source.len().min(AssetPath::MAX_BYTES);
    while !source.is_char_boundary(end) {
        end -= 1;
    }
    charge_graph_work(exec, end as u64)?;
    let plan = CapacityPlan::for_type::<u8>(0, 0, end).map_err(|cause| {
        ResourceGraphError::Scope(capacity_plan_cause("resource-reference-detail", cause))
    })?;
    let bytes = plan.envelope_delta_bytes().map_err(|cause| {
        ResourceGraphError::Scope(capacity_plan_cause("resource-reference-detail", cause))
    })?;
    let mut storage = exec
        .reserve_retained(
            ImportLedgerPhase::DependencyAcquisition,
            ImportDimension::ScratchBytes,
            bytes,
            u64::from(bytes != 0),
        )
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
    let mut spelling = String::new();
    spelling
        .try_reserve_exact(end)
        .map_err(|_| ResourceGraphError::Allocation {
            resource: "resource-reference-detail",
        })?;
    spelling.push_str(&source[..end]);
    plan.finish(0, spelling.capacity()).map_err(|cause| {
        ResourceGraphError::Scope(capacity_plan_cause("resource-reference-detail", cause))
    })?;
    exec.resize(&mut storage, spelling.capacity() as u64)
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
    Ok(ResourceReferenceDetail {
        spelling: Some(spelling),
        byte_length: source.len(),
        truncated: end != source.len(),
        _storage: Some(storage),
    })
}

fn resource_identity(
    exec: &mut ImportRootExecution<'_, '_>,
    path: &AssetPath,
    reason: ResourceSessionOpaqueReason,
    resource: &'static str,
) -> Result<(ResourceIdentity, ImportStoreReservation), ResourceGraphError> {
    let (path, reservation) = clone_owned_path(exec, path, resource, true)?;
    Ok((
        ResourceIdentity::new(path, ResourceIdentityStability::SessionOpaque(reason)),
        reservation,
    ))
}

fn resource_identity_for_resolution(
    exec: &mut ImportRootExecution<'_, '_>,
    path: &AssetPath,
    stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
    resource: &'static str,
) -> Result<(ResourceIdentity, ImportStoreReservation), ResourceGraphError> {
    let Some(schema) = stable_identity_schema else {
        return resource_identity(
            exec,
            path,
            ResourceSessionOpaqueReason::UnregisteredResolverIdentity,
            resource,
        );
    };
    let (path, reservation) = clone_owned_path(exec, path, resource, true)?;
    Ok((
        ResourceIdentity::new(
            path,
            ResourceIdentityStability::Stable {
                owner: schema.owner(),
                schema: schema.schema_id(),
                version: u64::from(schema.schema_version().get()),
            },
        ),
        reservation,
    ))
}

fn clone_graph_path(
    exec: &mut ImportRootExecution<'_, '_>,
    source: &AssetPath,
    resource: &'static str,
) -> Result<(AssetPath, ImportStoreReservation), ResourceGraphError> {
    clone_owned_path(exec, source, resource, false)
}

fn clone_owned_path(
    exec: &mut ImportRootExecution<'_, '_>,
    source: &AssetPath,
    resource: &'static str,
    retained: bool,
) -> Result<(AssetPath, ImportStoreReservation), ResourceGraphError> {
    let plan = CapacityPlan::for_type::<u8>(0, 0, source.as_str().len())
        .map_err(|cause| ResourceGraphError::Scope(capacity_plan_cause(resource, cause)))?;
    let bytes = plan
        .envelope_delta_bytes()
        .map_err(|cause| ResourceGraphError::Scope(capacity_plan_cause(resource, cause)))?;
    let mut reservation = if retained {
        exec.reserve_retained(
            ImportLedgerPhase::DependencyAcquisition,
            ImportDimension::ScratchBytes,
            bytes,
            u64::from(bytes != 0),
        )
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?
    } else {
        reserve_graph_storage(exec, bytes).map_err(ResourceGraphError::Scope)?
    };
    let path = source
        .try_clone()
        .map_err(|_| ResourceGraphError::Allocation { resource })?;
    let actual = u64::try_from(path.capacity_bytes()).map_err(|_| ResourceGraphError::Overflow)?;
    if actual > bytes {
        return Err(ResourceGraphError::Scope(
            ScopeAbortCause::DescriptorContract {
                code: "resource-graph-path-reservation-underestimated",
            },
        ));
    }
    exec.resize(&mut reservation, actual)
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
    Ok((path, reservation))
}

pub(crate) fn unavailable_disposition(cause: &ScopeAbortCause) -> ResourceUnavailableDisposition {
    let (class, code) = match cause {
        ScopeAbortCause::Path(_) => (
            ResourceUnavailableClass::Reference,
            ResourceUnavailableCode::new("path-rejected"),
        ),
        ScopeAbortCause::DependencyPolicy(_) => (
            ResourceUnavailableClass::Policy,
            ResourceUnavailableCode::new("policy-rejected"),
        ),
        ScopeAbortCause::AssetOpen(_) => (
            ResourceUnavailableClass::Io,
            ResourceUnavailableCode::new("asset-open-failed"),
        ),
        ScopeAbortCause::AssetRead(_) => (
            ResourceUnavailableClass::Io,
            ResourceUnavailableCode::new("asset-read-failed"),
        ),
        ScopeAbortCause::Ledger(_) | ScopeAbortCause::ResourceLimit { .. } => (
            ResourceUnavailableClass::Resource,
            ResourceUnavailableCode::new("resource-limit"),
        ),
        ScopeAbortCause::Control(_) => (
            ResourceUnavailableClass::Control,
            ResourceUnavailableCode::new("operation-control"),
        ),
        ScopeAbortCause::TrustedExtension { .. } => (
            ResourceUnavailableClass::TrustedExtension,
            ResourceUnavailableCode::new("trusted-extension-failed"),
        ),
        ScopeAbortCause::Diagnostic(_)
        | ScopeAbortCause::FormatRecoveryRejectedByConformance { .. }
        | ScopeAbortCause::FormatRecoveryRejectedByLossPolicy { .. }
        | ScopeAbortCause::SourceSemanticLossRejectedByLossPolicy { .. }
        | ScopeAbortCause::FormatFailureDetail(_)
        | ScopeAbortCause::Allocation { .. }
        | ScopeAbortCause::CapacityEnvelope { .. }
        | ScopeAbortCause::SceneValidation(_)
        | ScopeAbortCause::OptionTypeMismatch
        | ScopeAbortCause::DescriptorContract { .. } => (
            ResourceUnavailableClass::Contract,
            ResourceUnavailableCode::new("import-contract-failed"),
        ),
    };
    ResourceUnavailableDisposition {
        class,
        code,
        stable_identity_schema: None,
    }
}

pub(crate) fn cached_unavailable_disposition(
    failure: &CachedDependencyFailure,
) -> ResourceUnavailableDisposition {
    let (class, code) = match failure.unavailable() {
        CachedDependencyUnavailable::EnvironmentDependent { code } => (
            ResourceUnavailableClass::Io,
            ResourceUnavailableCode::new(match code {
                CachedDependencyIoCode::Missing => "missing",
                CachedDependencyIoCode::OpenFailed => "open-failed",
                CachedDependencyIoCode::ReadFailed => "read-failed",
            }),
        ),
        CachedDependencyUnavailable::AcquisitionBudget => (
            ResourceUnavailableClass::Resource,
            ResourceUnavailableCode::new("resource-limit"),
        ),
        CachedDependencyUnavailable::ProcessState => (
            ResourceUnavailableClass::Contract,
            ResourceUnavailableCode::new("import-contract-failed"),
        ),
    };
    ResourceUnavailableDisposition {
        class,
        code,
        stable_identity_schema: failure.stable_identity_schema(),
    }
}

fn charge_attempted(
    exec: &mut ImportRootExecution<'_, '_>,
    dimension: ImportDimension,
    amount: u64,
) -> Result<(), ResourceGraphError> {
    exec.charge_attempted(dimension, amount)
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))
}

fn charge_consumed(
    exec: &mut ImportRootExecution<'_, '_>,
    dimension: ImportDimension,
    amount: u64,
) -> Result<(), ResourceGraphError> {
    exec.charge_consumed(dimension, amount)
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))
}

fn charge_graph_work(
    exec: &mut ImportRootExecution<'_, '_>,
    amount: u64,
) -> Result<(), ResourceGraphError> {
    exec.poll()
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
    let group = exec
        .bind_group([ImportDimension::ResourceGraphWork])
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
    charge_bound_work(exec, &group, amount)
}

fn charge_bound_graph_work<'op>(
    exec: &mut ImportRootExecution<'_, 'op>,
    group: &ImportRootWorkLayout<'op, 1>,
    amount: u64,
) -> Result<(), ResourceGraphError> {
    exec.poll()
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
    charge_bound_work(exec, group, amount)
}

fn charge_bound_work<'op>(
    exec: &mut ImportRootExecution<'_, 'op>,
    group: &ImportRootWorkLayout<'op, 1>,
    amount: u64,
) -> Result<(), ResourceGraphError> {
    exec.charge_attempted_group(group, [amount])
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))?;
    exec.complete_observed_group(group, [amount])
        .map_err(|cause| ResourceGraphError::Scope(cause.into_scope_abort_cause()))
}

fn reserve_graph_storage(
    exec: &mut ImportRootExecution<'_, '_>,
    bytes: u64,
) -> Result<ImportStoreReservation, ScopeAbortCause> {
    exec.reserve(
        ImportLedgerPhase::DependencyAcquisition,
        ImportDimension::ScratchBytes,
        bytes,
    )
    .map_err(|cause| cause.into_scope_abort_cause())
}

fn resource_output_vec<T>(
    exec: &mut ImportRootExecution<'_, '_>,
    capacity: usize,
    resource: &'static str,
) -> Result<AccountedVec<T>, ResourceGraphError> {
    let mut values = AccountedVec::new();
    values
        .try_reserve_capacity(capacity, resource, |bytes| {
            exec.reserve_retained(
                ImportLedgerPhase::OutcomeFinalization,
                ImportDimension::ScratchBytes,
                bytes,
                u64::from(bytes != 0),
            )
            .map_err(|cause| cause.into_scope_abort_cause())
        })
        .map_err(ResourceGraphError::Scope)?;
    Ok(values)
}

fn dependency_cache_error(cause: DependencyCacheCapacityError) -> ResourceGraphError {
    let cause = match cause {
        DependencyCacheCapacityError::Capacity { storage, cause } => {
            dependency_cache_capacity_plan_cause(dependency_cache_storage_resource(storage), cause)
        }
        DependencyCacheCapacityError::Allocation { storage } => ScopeAbortCause::Allocation {
            resource: dependency_cache_storage_resource(storage),
        },
        DependencyCacheCapacityError::Stale => ScopeAbortCause::DescriptorContract {
            code: "dependency-cache-capacity-plan-stale",
        },
        DependencyCacheCapacityError::IndexContract => ScopeAbortCause::DescriptorContract {
            code: "dependency-cache-index-contract-failed",
        },
        DependencyCacheCapacityError::Work(cause) => cause,
    };
    ResourceGraphError::Scope(cause)
}

const fn dependency_cache_storage_resource(storage: DependencyCacheStorage) -> &'static str {
    match storage {
        DependencyCacheStorage::Entries => "dependency-cache-entry-capacity",
        DependencyCacheStorage::Index => "dependency-cache-index-capacity",
    }
}

fn grow_acquisition_reservation(
    exec: &mut ImportRootExecution<'_, '_>,
    storage: DependencyCacheStorage,
    temporary_envelope: u64,
    reservation: &mut Option<ImportStoreReservation>,
) -> Result<(), ScopeAbortCause> {
    if temporary_envelope == 0 {
        return Ok(());
    }
    let prior_bytes = reservation
        .as_ref()
        .map_or(0, ImportStoreReservation::bytes);
    let target = prior_bytes.checked_add(temporary_envelope).ok_or_else(|| {
        dependency_cache_capacity_plan_cause(
            dependency_cache_storage_resource(storage),
            CapacityPlanError::CapacityOverflow,
        )
    })?;
    if let Some(reservation) = reservation.as_mut() {
        exec.resize(reservation, target)
            .map_err(|cause| cause.into_scope_abort_cause())
    } else {
        *reservation = Some(
            exec.reserve(
                ImportLedgerPhase::DependencyAcquisition,
                ImportDimension::ScratchBytes,
                target,
            )
            .map_err(|cause| cause.into_scope_abort_cause())?,
        );
        Ok(())
    }
}

fn dependency_cache_capacity_plan_cause(
    resource: &'static str,
    cause: CapacityPlanError,
) -> ScopeAbortCause {
    match cause {
        CapacityPlanError::CapacityOverflow | CapacityPlanError::AllocationTooLarge { .. } => {
            ScopeAbortCause::ResourceLimit {
                resource,
                limit: u64::MAX,
            }
        }
        CapacityPlanError::InvalidState { .. } | CapacityPlanError::StalePlan { .. } => {
            ScopeAbortCause::DescriptorContract {
                code: "capacity-plan-contract-failed",
            }
        }
        cause @ CapacityPlanError::CapacityEnvelopeViolated { .. } => {
            ScopeAbortCause::CapacityEnvelope { resource, cause }
        }
        _ => ScopeAbortCause::DescriptorContract {
            code: "capacity-plan-contract-failed",
        },
    }
}

fn restore_acquisition_reservations(
    cache: &mut DependencyCache,
    exec: &mut ImportRootExecution<'_, '_>,
    mut entry_reservation: Option<ImportStoreReservation>,
    entry_prior_bytes: u64,
    mut index_reservation: Option<ImportStoreReservation>,
    index_prior_bytes: u64,
) {
    for (reservation, prior_bytes) in [
        (&mut entry_reservation, entry_prior_bytes),
        (&mut index_reservation, index_prior_bytes),
    ] {
        if prior_bytes == 0 {
            drop(reservation.take());
        } else if let Some(reservation) = reservation.as_mut() {
            let _ = exec.resize(reservation, prior_bytes);
        }
    }
    cache.retain_capacity_reservation(DependencyCacheStorage::Entries, entry_reservation);
    cache.retain_capacity_reservation(DependencyCacheStorage::Index, index_reservation);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dependency::shared_dependency_snapshot_allocation_bytes;
    use crate::ledger::ImportOperationControl;
    use crate::store::{ImportStoreSessionOwner, try_import_store_plan};
    use baozi_operation::{
        DimensionPolicy, PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
        PhysicalStorageAccountLimits,
    };

    mod accounting;
    #[path = "depth.rs"]
    mod depth_tests;
    mod growth;
    mod hashing;

    fn store_owner_and_account(
        limits: &ResourceLimits,
        control: ImportOperationControl,
    ) -> (ImportStoreSessionOwner, PhysicalStorageAccountFactory) {
        let plan = try_import_store_plan(limits).unwrap();
        let factory = PhysicalStorageAccountFactory::try_new(
            PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
        )
        .unwrap();
        let physical_account = factory
            .try_create_account(PhysicalStorageAccountLimits::new(u64::MAX, u64::MAX).unwrap())
            .unwrap();

        let owner = ImportStoreSessionOwner::try_new(control, physical_account, plan).unwrap();
        (owner, factory)
    }

    fn assert_store_released(factory: PhysicalStorageAccountFactory) {
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    fn with_store_body(
        limits: ResourceLimits,
        control: ImportOperationControl,
        body: impl for<'loan, 'op> FnOnce(
            &mut ImportRootExecution<'loan, 'op>,
            &PhysicalStorageAccountFactory,
        ),
    ) {
        let (mut owner, factory) = store_owner_and_account(&limits, control);
        let physical_baseline = owner.account().snapshot();
        owner
            .with_root_execution(|exec| {
                body(exec, &factory);
                Ok::<_, crate::store::ImportStoreHostError>(())
            })
            .unwrap();
        let physical_after = owner.account().snapshot();
        assert_eq!(
            physical_after.live_retained_bytes(),
            physical_baseline.live_retained_bytes()
        );
        assert_eq!(
            physical_after.live_retained_allocations(),
            physical_baseline.live_retained_allocations()
        );
        assert!(!physical_after.poisoned());
        drop(owner);
        assert_store_released(factory);
    }

    fn dependency_identity(authority: &AuthorityDomain, path: &str) -> DependencyIdentity {
        DependencyIdentity::new(authority.clone(), AssetPath::new(path).unwrap())
    }

    fn add_available(
        graph: &mut ResourceGraph,
        exec: &mut ImportRootExecution<'_, '_>,
        source: usize,
        role: &DependencyRoleId,
        identity: &DependencyIdentity,
        bytes: &[u8],
    ) -> usize {
        add_available_with_requirement(
            graph,
            exec,
            source,
            role,
            DependencyRequirement::Required,
            identity,
            bytes,
        )
    }

    fn add_available_with_requirement(
        graph: &mut ResourceGraph,
        exec: &mut ImportRootExecution<'_, '_>,
        source: usize,
        role: &DependencyRoleId,
        requirement: DependencyRequirement,
        identity: &DependencyIdentity,
        bytes: &[u8],
    ) -> usize {
        let mut pending = graph
            .begin_relation(exec, source, role, requirement, identity.path().as_str())
            .unwrap();
        pending
            .record_admitted_reference(exec, identity.path().as_str())
            .unwrap();
        graph.prepare_target(exec, &mut pending, identity).unwrap();
        let (cache_index, snapshot) = cache_snapshot(graph, exec, identity, bytes);
        graph
            .complete_available(
                exec,
                pending,
                cache_index,
                snapshot.bytes(),
                AvailableResourceIdentity::new(identity, identity.path(), None),
            )
            .unwrap();
        graph.source_for_cache(cache_index).unwrap()
    }

    fn cache_snapshot(
        graph: &mut ResourceGraph,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
        bytes: &[u8],
    ) -> (usize, Arc<SharedDependencySnapshot>) {
        if let Some(ResourceAcquisitionState::Available {
            cache_index,
            bytes: snapshot,
            ..
        }) = graph.acquisition_state(exec, identity).unwrap()
        {
            assert_eq!(snapshot.bytes(), bytes);
            return (cache_index, snapshot);
        }
        graph.reserve_acquisition_capacity(exec).unwrap();
        let identity_reservation =
            reserve_graph_storage(exec, identity.path().as_str().len() as u64).unwrap();
        assert!(
            graph
                .begin_acquisition(exec, identity.try_clone().unwrap(), identity_reservation,)
                .unwrap()
        );
        let mut payload = AccountedVec::new();
        payload
            .try_reserve(bytes.len(), "resource-snapshot-test-bytes", |bytes| {
                exec.reserve(
                    ImportLedgerPhase::DependencyAcquisition,
                    ImportDimension::DependencyBytes,
                    bytes,
                )
                .map_err(|cause| cause.into_scope_abort_cause())
            })
            .unwrap();
        payload.try_extend_from_slice_reserved(bytes).unwrap();
        let sharing = reserve_graph_storage(
            exec,
            shared_dependency_snapshot_allocation_bytes().unwrap() as u64,
        )
        .unwrap();
        let snapshot = Arc::new(SharedDependencySnapshot::new(payload, sharing));
        let cache_index = graph
            .complete_acquisition(exec, identity, Arc::clone(&snapshot), None)
            .unwrap();
        (cache_index, snapshot)
    }

    fn shared_depth_prefix(
        exec: &mut ImportRootExecution<'_, '_>,
        maximum_depth: usize,
    ) -> (ResourceGraph, DependencyRoleId, DependencyIdentity, usize) {
        let mut limits = ResourceLimits {
            max_resource_graph_depth: maximum_depth,
            ..ResourceLimits::default()
        };
        limits.max_resource_graph_nodes = 4;
        let authority = AuthorityDomain::default();
        let primary_path = AssetPath::new("main.asset").unwrap();
        let role = DependencyRoleId::new("test.resource").unwrap();
        let mut graph = ResourceGraph::new(limits);
        graph
            .bind_primary(exec, &authority, &primary_path, b"primary")
            .unwrap();
        let primary = graph.source_for_primary().unwrap();
        let identity_a = dependency_identity(&authority, "a.asset");
        let node_a = add_available(&mut graph, exec, primary, &role, &identity_a, b"a");
        let identity_b = dependency_identity(&authority, "b.asset");
        add_available(&mut graph, exec, node_a, &role, &identity_b, b"b");
        let identity_c = dependency_identity(&authority, "c.asset");
        let node_c = add_available(&mut graph, exec, primary, &role, &identity_c, b"c");
        (graph, role, identity_a, node_c)
    }

    #[test]
    fn shared_existing_target_rejects_descendant_depth_overflow() {
        let limits = ResourceLimits::default();
        with_store_body(
            limits.clone(),
            ImportOperationControl::default(),
            |exec, _account| {
                let (mut graph, role, identity_a, node_c) = shared_depth_prefix(exec, 2);
                let mut pending = graph
                    .begin_relation(
                        exec,
                        node_c,
                        &role,
                        DependencyRequirement::Required,
                        identity_a.path().as_str(),
                    )
                    .unwrap();

                assert!(matches!(
                    graph.prepare_target(exec, &mut pending, &identity_a),
                    Err(ResourceGraphError::Limit {
                        resource: "max_resource_graph_depth",
                        limit: 2,
                    })
                ));
            },
        );
    }

    #[test]
    fn shared_existing_target_updates_observations_maximum_depth() {
        let limits = ResourceLimits::default();
        with_store_body(
            limits.clone(),
            ImportOperationControl::default(),
            |exec, _account| {
                let (mut graph, role, identity_a, node_c) = shared_depth_prefix(exec, 3);
                let mut pending = graph
                    .begin_relation(
                        exec,
                        node_c,
                        &role,
                        DependencyRequirement::Required,
                        identity_a.path().as_str(),
                    )
                    .unwrap();
                graph
                    .prepare_target(exec, &mut pending, &identity_a)
                    .unwrap();
                let (cache_index, snapshot) = cache_snapshot(&mut graph, exec, &identity_a, b"a");
                graph
                    .complete_available(
                        exec,
                        pending,
                        cache_index,
                        snapshot.bytes(),
                        AvailableResourceIdentity::new(&identity_a, identity_a.path(), None),
                    )
                    .unwrap();
                graph.seal(exec).unwrap();

                assert_eq!(graph.maximum_depth, 3);
                drop(graph.take_resources().unwrap());
            },
        );
    }

    #[test]
    fn graph_arenas_and_paths_hold_their_complete_capacity_charge() {
        let limits = ResourceLimits::default();
        with_store_body(
            limits.clone(),
            ImportOperationControl::default(),
            |exec, _account| {
                let baseline = exec
                    .dimension_state(ImportDimension::ScratchBytes)
                    .unwrap()
                    .live_bytes();
                let authority = AuthorityDomain::default();
                let primary_path = AssetPath::new("main.asset").unwrap();
                let role = DependencyRoleId::new("test.resource").unwrap();
                let identity = dependency_identity(&authority, "dependency.asset");
                let mut graph = ResourceGraph::new(limits);
                cache_snapshot(&mut graph, exec, &identity, b"dependency");
                let cache_storage = exec
                    .dimension_state(ImportDimension::ScratchBytes)
                    .unwrap()
                    .live_bytes()
                    - baseline;

                graph
                    .bind_primary(exec, &authority, &primary_path, b"primary")
                    .unwrap();
                let primary = graph.source_for_primary().unwrap();
                add_available(&mut graph, exec, primary, &role, &identity, b"dependency");

                let accounted = graph
                    .nodes
                    .capacity_bytes()
                    .checked_add(graph.relations.capacity_bytes())
                    .and_then(|bytes| bytes.checked_add(graph.cache_to_node.capacity_bytes()))
                    .unwrap();
                let path_bytes = graph
                    .nodes
                    .iter()
                    .map(|node| {
                        node.exact_identity.path().capacity_bytes()
                            + node.observation.identity.value().capacity_bytes()
                    })
                    .sum::<usize>()
                    + graph
                        .relations
                        .iter()
                        .map(|relation| match &relation.observation.reference {
                            ResourceReference::Normalized(identity) => {
                                identity.value().capacity_bytes()
                            }
                            ResourceReference::Rejected { .. } => 0,
                        })
                        .sum::<usize>();
                assert!(graph.nodes.capacity_bytes() > 0);
                assert!(graph.relations.capacity_bytes() > 0);
                assert!(graph.cache_to_node.capacity_bytes() > 0);
                assert_eq!(
                    exec.dimension_state(ImportDimension::ScratchBytes)
                        .unwrap()
                        .live_bytes(),
                    baseline
                        + cache_storage
                        + accounted
                        + path_bytes as u64
                        + graph
                            .relations
                            .iter()
                            .map(|relation| relation
                                .observation
                                .authored_reference
                                ._storage
                                .as_ref()
                                .map_or(0, ImportStoreReservation::bytes))
                            .sum::<u64>()
                );

                drop(graph);
                assert_eq!(
                    exec.dimension_state(ImportDimension::ScratchBytes)
                        .unwrap()
                        .live_bytes(),
                    baseline
                );
            },
        );
    }

    #[test]
    fn graph_node_storage_is_admitted_before_primary_mutation() {
        let limits = ResourceLimits::default();
        with_store_body(
            limits.clone(),
            ImportOperationControl::default(),
            |exec, _account| {
                let existing_live = exec
                    .dimension_state(ImportDimension::ScratchBytes)
                    .unwrap()
                    .live_bytes();
                exec.tighten_dimension_policy(
                    ImportDimension::ScratchBytes,
                    DimensionPolicy::reservable_bytes(0, 0, 0, existing_live + 1),
                )
                .unwrap();
                let authority = AuthorityDomain::default();
                let primary_path = AssetPath::new("main.asset").unwrap();
                let mut graph = ResourceGraph::new(limits);

                assert!(
                    graph
                        .bind_primary(exec, &authority, &primary_path, b"primary")
                        .is_err()
                );
                assert!(graph.nodes.is_empty());
                assert_eq!(graph.nodes.capacity_bytes(), 0);
                assert!(graph.primary.is_none());
            },
        );
    }

    #[test]
    fn dependency_cache_preallocation_failure_is_bookkeeping_not_structural_graph_limit() {
        let limits = ResourceLimits::default();
        with_store_body(
            limits.clone(),
            ImportOperationControl::default(),
            |exec, _account| {
                let baseline = exec
                    .dimension_state(ImportDimension::ScratchBytes)
                    .unwrap()
                    .live_bytes();
                exec.tighten_dimension_policy(
                    ImportDimension::ScratchBytes,
                    DimensionPolicy::reservable_bytes(0, 0, 0, baseline),
                )
                .unwrap();
                let mut graph = ResourceGraph::new(limits);
                let entry_envelope = graph
                    .cache
                    .capacity_plan()
                    .unwrap()
                    .temporary_envelope_bytes(DependencyCacheStorage::Entries)
                    .unwrap();

                let failure = graph
                    .reserve_acquisition_capacity(exec)
                    .expect_err("dependency-cache capacity must be admitted before cache mutation");

                match failure {
                    ResourceGraphError::Scope(ScopeAbortCause::Ledger(
                        baozi_operation::LedgerCause::LimitExceeded {
                            class: baozi_operation::CounterClass::Live,
                            dimension: ImportDimension::ScratchBytes,
                            value,
                            limit,
                        },
                    )) => {
                        assert_eq!(value, baseline + entry_envelope);
                        assert_eq!(limit, baseline);
                    }
                    ResourceGraphError::Limit {
                        resource:
                            "max_resource_graph_nodes"
                            | "max_resource_graph_relations"
                            | "max_resource_graph_depth",
                        ..
                    } => panic!(
                        "cache preallocation failure was relabeled as a structural graph limit"
                    ),
                    other => panic!("unexpected dependency-cache preallocation failure: {other:?}"),
                }
                assert_eq!(
                    exec.dimension_state(ImportDimension::ScratchBytes)
                        .unwrap()
                        .live_bytes(),
                    baseline
                );
                assert!(
                    graph.cache.capacity_plan().unwrap().requires_apply(),
                    "failed preallocation must leave cache growth unapplied"
                );
                drop(graph);
            },
        );
    }
}
