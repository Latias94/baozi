//! Session-owned resource registration for ordinary format authoring.

use super::*;
use crate::authoring::{
    DIGEST_LEN, MAX_RESOURCE_IDENTITY_LEN, ResourceIdentity, ResourceIdentityError,
    ResourceIdentityLocalId, SessionOpaqueReason,
};
use crate::dependency::SharedDependencySnapshot;
use crate::metered_storage::capacity_plan_cause;
use crate::{ManifestDigest, MeteredOpaqueAllowance, MeteredVec};

pub(crate) struct AuthoringResource<'session> {
    pub(crate) identity: AuthoringResourceIdentity<'session>,
    pub(crate) snapshot: Arc<SharedDependencySnapshot>,
    pub(crate) digest: ManifestDigest,
}

pub(crate) struct AuthoringResourceIdentity<'session> {
    // Release the identity allocation before its physical allowance.
    pub(crate) value: ResourceIdentity,
    _storage: MeteredOpaqueAllowance<'session>,
    pub(crate) reason: SessionOpaqueReason,
}

impl<'session, 'inv: 'session> ParseContext<'session, 'inv> {
    /// Registers an acquired dependency for use by `ImageAuthoring::session_resource`.
    ///
    /// Primary-document resource zero is supplied automatically. Available dependencies receive
    /// dense IDs starting at one, in first-registration order. Repeated references to the same
    /// cached snapshot return the same ID. The snapshot must belong to this parse session.
    ///
    /// Submission supplies resource rows, transient bytes and default source provenance. Do not
    /// also supply an explicit resource or snapshot table; finer source and owner rows may refer
    /// to these IDs without being renumbered. Logical paths remain session-opaque identities.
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
        resources: &mut MeteredVec<'session, AuthoringResource<'session>>,
        dependency: &DependencySnapshot<'session>,
    ) -> ParseResult<ResourceIdentityLocalId> {
        let snapshot = dependency.shared_snapshot();
        for (index, resource) in resources.as_slice().iter().enumerate() {
            if index % 256 == 0 {
                self.poll()?;
            }
            if Arc::ptr_eq(snapshot, &resource.snapshot) {
                return resource_id(self, index + 1);
            }
        }
        let ordinal = resources.len().checked_add(1).ok_or_else(|| {
            self.resource_limit_exceeded("scene-resource-count", u64::from(u32::MAX))
        })?;
        let id = resource_id(self, ordinal)?;
        let digest = self.with_operation(|operation| {
            snapshot
                .content_digest(&mut operation.store)
                .map_err(|cause| operation.abort(cause))
        })?;
        let path = dependency.identity().path().as_str();
        let primary_digest = self
            .resource_graph
            .try_borrow()
            .map_err(|_| self.descriptor_contract_failure("parse-capability-reentered"))?
            .primary_content_digest()
            .map_err(|cause| latch_abort(self.terminal, cause.into_scope_cause()))?;
        let mut primary_fallback = [0; FALLBACK_BYTES];
        let collision = path == self.primary_source.as_str()
            || path == fallback_identity(primary_digest, 0, &mut primary_fallback)
            || resources
                .as_slice()
                .iter()
                .any(|resource| resource.identity.value.as_str() == path);
        let identity = resource_identity(self, (!collision).then_some(path), digest, ordinal)?;
        self.push(
            resources,
            AuthoringResource {
                identity,
                snapshot: Arc::clone(snapshot),
                digest,
            },
        )?;
        Ok(id)
    }

    pub(crate) fn complete_authoring(
        &mut self,
        input: SceneAuthoringBatch<'_>,
        format: &baozi_core::FormatId,
        digest: ManifestDigest,
    ) -> ParseResult<()> {
        // Local ownership permits borrowing snapshot bytes while completion mutates the context.
        // The registry keeps its IDs until the parse context is dropped; no borrow enters Scene.
        let resources = self.authoring_resources.take();
        let result = crate::authoring::completion::submit(
            self,
            input,
            format,
            digest,
            resources.as_ref().map_or(&[], MeteredVec::as_slice),
        );
        self.authoring_resources = resources;
        result
    }

    pub(crate) fn primary_resource_identity(
        &mut self,
        digest: ManifestDigest,
    ) -> ParseResult<AuthoringResourceIdentity<'session>> {
        resource_identity(self, Some(self.primary_source.as_str()), digest, 0)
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

fn resource_identity<'session>(
    context: &mut ParseContext<'session, '_>,
    path: Option<&str>,
    digest: ManifestDigest,
    ordinal: usize,
) -> ParseResult<AuthoringResourceIdentity<'session>> {
    if let Some(path) = path
        && let Some(identity) = copy_identity(context, path, SessionOpaqueReason::CallerLabel)?
    {
        return Ok(identity);
    }
    let mut fallback = [0; FALLBACK_BYTES];
    let fallback = fallback_identity(digest, ordinal, &mut fallback);
    copy_identity(context, fallback, SessionOpaqueReason::SessionFallback)?
        .ok_or_else(|| context.descriptor_contract_failure("authoring-resource-identity-rejected"))
}

const FALLBACK_BYTES: usize = 40 + DIGEST_LEN * 2;

fn fallback_identity(
    digest: ManifestDigest,
    ordinal: usize,
    fallback: &mut [u8; FALLBACK_BYTES],
) -> &str {
    // The ordinal distinguishes equal-content resources whose logical identities cannot be used.
    // Keep the primary spelling established by the document-only authoring path.
    let prefix = if ordinal == 0 {
        "document/sha256/"
    } else {
        "resource/"
    };
    let mut len = prefix.len();
    fallback[..len].copy_from_slice(prefix.as_bytes());
    if ordinal != 0 {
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
        fallback[len..len + digits.len()].copy_from_slice(digits);
        len += digits.len();
        fallback[len..len + 8].copy_from_slice(b"/sha256/");
        len += 8;
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for byte in digest.as_bytes() {
        fallback[len] = HEX[usize::from(byte >> 4)];
        fallback[len + 1] = HEX[usize::from(byte & 0xf)];
        len += 2;
    }
    std::str::from_utf8(&fallback[..len]).expect("ASCII resource fallback")
}

fn copy_identity<'session>(
    context: &mut ParseContext<'session, '_>,
    value: &str,
    reason: SessionOpaqueReason,
) -> ParseResult<Option<AuthoringResourceIdentity<'session>>> {
    const RESOURCE: &str = "scene-resource-identity";
    if value.len() > MAX_RESOURCE_IDENTITY_LEN {
        return Ok(None);
    }
    let plan = CapacityPlan::for_type::<u8>(0, 0, value.len())
        .map_err(|cause| latch_abort(context.terminal, capacity_plan_cause(RESOURCE, cause)))?;
    let bytes = plan
        .envelope_delta_bytes()
        .map_err(|cause| latch_abort(context.terminal, capacity_plan_cause(RESOURCE, cause)))?;
    let storage = context.with_services(|services| {
        services.metered_opaque_allowance(ImportStorageClass::FormatNormalization, bytes)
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
    use crate::authoring::{Presence, StaticSceneBuilder};
    use crate::ledger::{ImportOperationControl, import_ledger_limits};
    use crate::store::{
        ImportStoreBootstrapRequirements, ImportStoreInvocationRoot, try_import_store_bootstrap,
    };
    use baozi_core::__scene_integration::integration::SceneParseOutcome;
    use baozi_operation::{
        PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
        PhysicalStorageAccountLimits,
    };

    fn with_context(limits: ResourceLimits, action: impl FnOnce(&mut ParseContext<'_, '_>)) {
        let factory = PhysicalStorageAccountFactory::try_new(
            PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
        )
        .unwrap();
        let account = factory
            .try_create_account(PhysicalStorageAccountLimits::new(u64::MAX, u64::MAX).unwrap())
            .unwrap();
        let limits = import_ledger_limits(&limits).unwrap();
        let requirements = ImportStoreBootstrapRequirements::for_node_scene(&limits).unwrap();
        let mut bootstrap = Some(try_import_store_bootstrap(limits, requirements).unwrap());
        let mut action = Some(action);
        let mut root = ImportStoreInvocationRoot::new();
        let _finish = root
            .run_body(|parts, disposition| {
                let mut owner = ImportStoreSessionOwner::try_start_in_body(
                    parts,
                    ImportOperationControl::default(),
                    &account,
                    bootstrap.take().unwrap(),
                )
                .unwrap();
                testing::with_context(&mut owner, action.take().unwrap());
                owner
                    .request_finish(disposition, SceneParseOutcome::Rejected)
                    .unwrap();
            })
            .unwrap();
        drop(root);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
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
                                .reserve_retained(
                                    ImportLedgerPhase::DependencyAcquisition,
                                    ImportDimension::ScratchBytes,
                                    bytes,
                                    1,
                                )
                                .map_err(|cause| operation.abort(cause.into_scope_abort_cause()))
                        };
                        Ok((
                            reserve(32)?,
                            reserve(shared_dependency_snapshot_allocation_bytes().unwrap() as u64)?,
                        ))
                    })
                    .unwrap();
                let snapshot = DependencySnapshot::new(
                    &FOREIGN_ISSUER,
                    context.primary_io,
                    0,
                    DependencySnapshotIdentity::new(
                        DependencyIdentity::new(
                            context.primary_authority.clone(),
                            AssetPath::new("foreign.bin").unwrap(),
                        ),
                        None,
                        path_storage,
                    ),
                    Arc::new(SharedDependencySnapshot::new(
                        AccountedVec::new(),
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
                        .submit(StaticSceneBuilder::new(Presence::Present(&[]), &[]))
                        .is_err()
                );
            });
        }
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
