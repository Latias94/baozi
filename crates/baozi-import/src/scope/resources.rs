//! Session-owned resource registration for ordinary format authoring.

use super::*;
use crate::MeteredVec;
use crate::authoring::{
    MAX_RESOURCE_IDENTITY_LEN, ObservedResourceAuthoring, ResourceIdentity, ResourceIdentityError,
    ResourceIdentityLocalId, SessionOpaqueReason,
};
use crate::dependency::SharedDependencySnapshot;
use crate::metered_storage::capacity_plan_cause;

const GENERATED_PREFIX: &str = "session/resource/";

pub(crate) struct AuthoringResource {
    pub(crate) identity: AuthoringResourceIdentity,
    pub(crate) snapshot: Arc<SharedDependencySnapshot>,
}

pub(crate) struct AuthoringResourceIdentity {
    // Release the identity allocation before its invocation byte reservation.
    pub(crate) value: ResourceIdentity,
    _storage: ImportStoreReservation,
    pub(crate) reason: SessionOpaqueReason,
}

impl<'session, 'inv: 'session> ParseContext<'session, 'inv> {
    /// Registers an acquired dependency for use by `ImageAuthoring::session_resource`.
    ///
    /// Primary-document resource zero is supplied automatically. Available dependencies receive
    /// dense IDs starting at one, in first-registration order. Repeated references to the same
    /// cached snapshot return the same ID. The snapshot must belong to this parse session.
    ///
    /// Submission supplies resource rows and borrows their snapshot bytes when images reference
    /// session resources. Registering a dependency precludes explicit profile resource rows.
    /// Source identities can refer to these IDs without renumbering. Suitable logical paths remain
    /// session-opaque labels. Generated session-local ordinals distinguish rejected or colliding
    /// labels.
    pub fn resource(
        &mut self,
        dependency: &DependencySnapshot<'session>,
    ) -> ParseResult<ResourceIdentityLocalId> {
        let issuer = self.dependency_origin_issuer;
        self.with_services(|services| {
            services.poll()?;
            if dependency.origin().is_issued_by(issuer) {
                Ok(())
            } else {
                Err(services.descriptor_contract_failure("authoring-resource-foreign-session"))
            }
        })?;
        let mut resources = self
            .authoring_resources
            .take()
            .unwrap_or_else(|| self.vec("scene-acquired-resources"));
        let result = self.register_resource(&mut resources, dependency);
        self.authoring_resources = Some(resources);
        result
    }

    fn register_resource(
        &mut self,
        resources: &mut MeteredVec<'session, AuthoringResource>,
        dependency: &DependencySnapshot<'session>,
    ) -> ParseResult<ResourceIdentityLocalId> {
        let snapshot = dependency.shared_snapshot();
        if let Some(id) = snapshot.authoring_resource() {
            return Ok(ResourceIdentityLocalId::new(id));
        }
        let ordinal = resources.len().checked_add(1).ok_or_else(|| {
            self.resource_limit_exceeded("scene-resource-count", u64::from(u32::MAX))
        })?;
        let id = resource_id(self, ordinal)?;
        let path = dependency.identity().path().as_str();
        let mut collision = path == self.primary.source().as_str();
        // The registered resolver stays within one authority. A repeated path has already
        // returned its cached authoring ID above. Custom resolvers can mix authorities.
        if !collision && matches!(self.resolver, ResolverBinding::Custom(_)) {
            for resource in resources.as_slice() {
                let other = resource.identity.value.as_str();
                let work = if other.len() == path.len() {
                    path.len() + 1
                } else {
                    1
                };
                self.charge(ImportWorkClass::WorkUnits, work as u64)?;
                if other == path {
                    collision = true;
                    break;
                }
            }
        }
        let identity = resource_identity(self, (!collision).then_some(path), ordinal)?;
        self.push(
            resources,
            AuthoringResource {
                identity,
                snapshot: Arc::clone(snapshot),
            },
        )?;
        snapshot.register_authoring_resource(ordinal as u32);
        Ok(id)
    }

    pub(crate) fn complete_authoring<E: Copy + crate::FormatFailureEvidenceProducer>(
        &mut self,
        input: SceneAuthoringBatch<'_, '_, '_, E>,
    ) -> ParseResult<()> {
        // Local ownership permits borrowing snapshot bytes while completion mutates the context.
        // The registry keeps its IDs until the parse context is dropped; no borrow enters Scene.
        let resources = self.authoring_resources.take();
        let result = crate::authoring::completion::submit(
            self,
            input,
            resources.as_ref().map_or(&[], MeteredVec::as_slice),
        );
        self.authoring_resources = resources;
        result
    }

    pub(crate) fn primary_resource_row(&self) -> ParseResult<ObservedResourceAuthoring<'session>> {
        let label = self.source().as_str();
        if !label.starts_with(GENERATED_PREFIX)
            && let Ok(row) = ObservedResourceAuthoring::try_session_opaque_label(
                label,
                SessionOpaqueReason::CallerLabel,
            )
        {
            return Ok(row);
        }
        ObservedResourceAuthoring::try_session_opaque_label(
            "session/resource/0",
            SessionOpaqueReason::Generated,
        )
        .map_err(|_| self.descriptor_contract_failure("authoring-resource-identity-rejected"))
    }
}

fn resource_id(
    context: &ParseContext<'_, '_>,
    ordinal: usize,
) -> ParseResult<ResourceIdentityLocalId> {
    u32::try_from(ordinal)
        .map(ResourceIdentityLocalId::new)
        .map_err(|_| context.resource_limit_exceeded("scene-resource-count", u64::from(u32::MAX)))
}

fn resource_identity(
    context: &mut ParseContext<'_, '_>,
    path: Option<&str>,
    ordinal: usize,
) -> ParseResult<AuthoringResourceIdentity> {
    if let Some(path) = path
        && !path.starts_with(GENERATED_PREFIX)
        && let Some(identity) = copy_identity(context, path, SessionOpaqueReason::CallerLabel)?
    {
        return Ok(identity);
    }
    let mut label = [0; 40];
    let prefix = GENERATED_PREFIX.as_bytes();
    label[..prefix.len()].copy_from_slice(prefix);
    let mut digits = [0_u8; 20];
    let mut next = ordinal;
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (next % 10) as u8;
        next /= 10;
        if next == 0 {
            break;
        }
    }
    let digits = &digits[start..];
    let end = prefix.len() + digits.len();
    label[prefix.len()..end].copy_from_slice(digits);
    let label = std::str::from_utf8(&label[..end]).expect("ASCII session resource ordinal");
    copy_identity(context, label, SessionOpaqueReason::Generated)?
        .ok_or_else(|| context.descriptor_contract_failure("authoring-resource-identity-rejected"))
}

fn copy_identity(
    context: &mut ParseContext<'_, '_>,
    value: &str,
    reason: SessionOpaqueReason,
) -> ParseResult<Option<AuthoringResourceIdentity>> {
    if value.len() > MAX_RESOURCE_IDENTITY_LEN {
        return Ok(None);
    }
    const RESOURCE: &str = "scene-resource-identity";
    let plan = CapacityPlan::for_exact_type::<u8>(value.len())
        .map_err(|cause| latch_abort(context.terminal, capacity_plan_cause(RESOURCE, cause)))?;
    let bytes = plan.envelope_delta_bytes();
    let storage = context.with_services(|services| {
        services
            .reserve_storage_cause(ImportStorageClass::FormatNormalization, bytes)
            .map_err(|cause| services.abort(cause))
    })?;
    let value = match ResourceIdentity::new(value) {
        Ok(value) => value,
        Err(ResourceIdentityError::AllocationFailed) => {
            return Err(context.allocation_failure(RESOURCE));
        }
        Err(_) => return Ok(None),
    };
    plan.finish(0, value.capacity_bytes())
        .map_err(|cause| latch_abort(context.terminal, capacity_plan_cause(RESOURCE, cause)))?;
    Ok(Some(AuthoringResourceIdentity {
        value,
        _storage: storage,
        reason,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authoring::{Presence, SceneAuthoringBatch};
    use crate::ledger::ImportOperationControl;
    use crate::store::try_import_store_plan;

    fn with_context(limits: ResourceLimits, action: impl FnOnce(&mut ParseContext<'_, '_>)) {
        let plan = try_import_store_plan(&limits).unwrap();
        let mut owner =
            ImportStoreSessionOwner::try_new(ImportOperationControl::default(), plan).unwrap();
        testing::with_context(&mut owner, action);
    }

    #[test]
    fn foreign_resources_and_reentrant_services_stop_before_registration() {
        static FOREIGN_ISSUER: DependencyOriginIssuer = DependencyOriginIssuer::new();
        for reentrant in [false, true] {
            with_context(ResourceLimits::default(), |context| {
                let (path_storage, snapshot_storage) = context
                    .with_operation(|operation| -> ParseResult<_> {
                        let mut reserve = |bytes| {
                            operation
                                .store
                                .reserve_retained(ImportDimension::ScratchBytes, bytes)
                                .map_err(|cause| operation.abort(cause.into_scope_abort_cause()))
                        };
                        Ok((
                            reserve(32)?,
                            reserve(shared_dependency_snapshot_allocation_bytes().unwrap() as u64)?,
                        ))
                    })
                    .unwrap();
                let primary = context.primary.asset_backing().expect("asset fixture");
                let snapshot = DependencySnapshot::new(
                    &FOREIGN_ISSUER,
                    primary.io,
                    0,
                    DependencySnapshotIdentity::new(
                        DependencyIdentity::new(
                            primary.authority.clone(),
                            AssetPath::new("foreign.bin").unwrap(),
                        ),
                        None,
                        path_storage,
                    ),
                    Arc::new(SharedDependencySnapshot::new(
                        AssetSnapshot::Metered(AccountedVec::new()),
                        snapshot_storage,
                    )),
                    DependencyCacheDisposition::Fresh,
                );
                context.callback_active.set(reentrant);
                assert!(context.resource(&snapshot).is_err());
                context.callback_active.set(false);
                let expected = if reentrant {
                    "parse-capability-reentered"
                } else {
                    "authoring-resource-foreign-session"
                };
                assert!(matches!(context.terminal.borrow().as_ref(),
                    Some(ScopeAbortCause::DescriptorContract { code }) if *code == expected
                ));
                assert!(context.authoring_resources.is_none());
                assert!(context.poll().is_err());
                assert!(
                    context
                        .submit(SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[]))
                        .is_err()
                );
            });
        }
    }

    #[test]
    fn generated_labels_cannot_collide_with_caller_paths() {
        with_context(ResourceLimits::default(), |context| {
            let generated = resource_identity(context, None, 0).unwrap();
            let reserved = resource_identity(context, Some("session/resource/0"), 1).unwrap();
            let logical = resource_identity(context, Some("materials/paint.mtl"), 2).unwrap();
            assert_eq!(generated.value.as_str(), "session/resource/0");
            assert_eq!(reserved.value.as_str(), "session/resource/1");
            assert_eq!(logical.value.as_str(), "materials/paint.mtl");
            assert_eq!(generated.reason, SessionOpaqueReason::Generated);
            assert_eq!(reserved.reason, SessionOpaqueReason::Generated);
            assert_eq!(logical.reason, SessionOpaqueReason::CallerLabel);
        });
    }

    #[test]
    fn resource_identity_storage_requires_admission_before_copying() {
        let limits = ResourceLimits {
            max_live_bytes: 256 * 1024,
            ..ResourceLimits::default()
        };
        let maximum = limits.max_live_bytes;
        with_context(limits, |context| {
            let bytes = [b'x'; MAX_RESOURCE_IDENTITY_LEN];
            let label = std::str::from_utf8(&bytes).unwrap();
            let mut identities = Vec::new();
            // Retain real admitted identities until the budget rejects another copy. Protected
            // storage may reject earlier; the test does not depend on its exact byte count.
            for _ in 0..=maximum / MAX_RESOURCE_IDENTITY_LEN as u64 {
                match copy_identity(context, label, SessionOpaqueReason::CallerLabel) {
                    Ok(Some(identity)) => identities.push(identity),
                    Ok(None) => panic!("the fixture label is a valid resource identity"),
                    Err(_) => {
                        assert!(!identities.is_empty());
                        assert!(matches!(
                            context.terminal.borrow().as_ref(),
                            Some(ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                                dimension: ImportDimension::ScratchBytes,
                                ..
                            }))
                        ));
                        assert!(context.poll().is_err());
                        return;
                    }
                }
            }
            panic!("resource identity copies must not exceed the admitted live-byte budget");
        });
    }
}
