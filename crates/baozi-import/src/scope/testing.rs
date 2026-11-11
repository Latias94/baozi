//! Actual session services shared by source-local execution tests.

use super::*;
use crate::descriptor::{
    TextBomPolicy, TextControlPolicy, TextHardCaps, TextLexicalMode, TextNewline, TextProfile,
    TextSourceEncoding,
};
use baozi_operation::__retained_store_integration::authority::StoreStorageObservation;

struct FixtureFormat;

pub(crate) fn observation_live_bytes<'op>(
    exec: &ParseOperation<'_, 'op, '_>,
    observation: &StoreStorageObservation<'op, ImportLedgerPhase, ImportDimension>,
) -> u64 {
    exec.store.observation_live_bytes(observation)
}

pub(crate) fn storage_observation<'op>(
    exec: &ParseOperation<'_, 'op, '_>,
    dimension: ImportDimension,
) -> StoreStorageObservation<'op, ImportLedgerPhase, ImportDimension> {
    exec.store.storage_observation(dimension)
}

impl crate::Format for FixtureFormat {
    type Options = crate::NoFormatOptions;

    fn descriptor(&self) -> crate::FormatDescriptor {
        crate::FormatDescriptor::builder(
            baozi_core::FormatId::new("org.baozi.test.execution-storage").unwrap(),
            "Execution storage fixture",
        )
        .encoding(crate::FormatEncoding::Binary)
        .text_profile(
            TextProfile::builder(TextHardCaps::new(1024, 1024, 1024, 1024, 1024).unwrap())
                .source_encodings([TextSourceEncoding::Utf8])
                .bom_policy(TextBomPolicy::Forbidden)
                .newlines([TextNewline::Lf])
                .lexical_mode(TextLexicalMode::Utf8Document)
                .decoding_modes([TextDecodingMode::RejectInvalid])
                .control_policy(TextControlPolicy::RejectAll)
                .build()
                .unwrap(),
        )
        .build()
        .unwrap()
    }

    fn compile_defaults(
        &self,
        scope: &mut crate::RegistryBuildScope<'_>,
    ) -> Result<crate::CompiledOptions<Self::Options>, crate::OptionCompileError> {
        crate::NoFormatOptions::compile_defaults(scope)
    }

    fn parse(&self, _: &Self::Options, _: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        unreachable!("storage tests invoke the real execution region directly")
    }
}

struct SessionFixture {
    entry: RegistryEntry,
    io: baozi_io::MemoryAssetIo,
    authority: AuthorityDomain,
    source: AssetPath,
    issuer: DependencyOriginIssuer,
    limits: ResourceLimits,
    diagnostics: RefCell<DiagnosticSink>,
    graph: RefCell<ResourceGraph>,
    optional_evidence: RefCell<AccountedVec<OptionalDependencyEvidence>>,
    loss_evidence: RefCell<AccountedVec<ImportLossEvidence>>,
    source_scope: RefCell<Option<LiveSourceScopeRecord>>,
    failure_storage: RefCell<FailureEvidenceStorage>,
    terminal: RefCell<Option<ScopeAbortCause>>,
}

impl SessionFixture {
    fn new() -> Self {
        let mut registry = crate::RegistryBuilder::new();
        registry.register(FixtureFormat).unwrap();
        let registry = registry
            .freeze(crate::RegistryBuildLimits::default())
            .unwrap();
        let entry = registry.entries().next().unwrap();
        let io = baozi_io::MemoryAssetIo::new();
        let authority = io.authority_domain();
        let limits = ResourceLimits::default();
        let graph = RefCell::new(ResourceGraph::new(limits.clone()));
        Self {
            entry,
            io,
            authority,
            source: AssetPath::new("fixture.bin").unwrap(),
            issuer: DependencyOriginIssuer::new(),
            limits,
            diagnostics: RefCell::new(DiagnosticSink::new(16, 4096, 512, 8192)),
            graph,
            optional_evidence: RefCell::new(AccountedVec::new()),
            loss_evidence: RefCell::new(AccountedVec::new()),
            source_scope: RefCell::new(None),
            failure_storage: RefCell::new(FailureEvidenceStorage::default()),
            terminal: RefCell::new(None),
        }
    }

    fn context<'session, 'inv: 'session>(
        &'session self,
        owner: &'inv mut ImportStoreSessionOwner,
    ) -> ParseContext<'session, 'inv> {
        ParseContext::new(ParseContextParts {
            entry: self.entry.clone(),
            primary_io: &self.io,
            primary_authority: &self.authority,
            primary_source: &self.source,
            primary_bytes: b"fixture",
            resolver: ResolverBinding::registered(
                baozi_io::__semantic_identity::same_authority_resolver_v1(),
            ),
            dependency_origin_issuer: &self.issuer,
            conformance_policy: ConformancePolicy::Strict,
            loss_policy: LossPolicy::preserve_or_fail(),
            limits: &self.limits,
            store_owner: owner,
            diagnostics: &self.diagnostics,
            resource_graph: &self.graph,
            optional_dependency_evidence: &self.optional_evidence,
            loss_evidence: &self.loss_evidence,
            source_scope_record: &self.source_scope,
            format_failure_storage: &self.failure_storage,
            terminal: &self.terminal,
        })
    }
}

pub(crate) fn with_context<R>(
    owner: &mut ImportStoreSessionOwner,
    action: impl FnOnce(&mut ParseContext<'_, '_>) -> R,
) -> R {
    let fixture = SessionFixture::new();
    action(&mut fixture.context(owner))
}

/// Shares only the lexical borrow lifetime; each fixture retains its own issuing session.
pub(crate) fn with_context_pair<'first_inv, 'second_inv, R>(
    first_owner: &'first_inv mut ImportStoreSessionOwner,
    second_owner: &'second_inv mut ImportStoreSessionOwner,
    action: impl for<'session> FnOnce(
        &mut ParseContext<'session, 'first_inv>,
        &mut ParseContext<'session, 'second_inv>,
    ) -> R,
) -> R {
    let first = SessionFixture::new();
    let second = SessionFixture::new();
    action(
        &mut first.context(first_owner),
        &mut second.context(second_owner),
    )
}
