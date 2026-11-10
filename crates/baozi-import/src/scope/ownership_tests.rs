//! Ownership checks through real public parser services and two independent sessions.

use super::*;
use crate::authoring::{Presence, StaticSceneBuilder};
use crate::ledger::{ImportOperationControl, import_ledger_limits};
use crate::store::{
    ImportStoreBodyParts, ImportStoreBootstrapRequirements, ImportStoreInvocationRoot,
    try_import_store_bootstrap,
};
use crate::{SourceScopeDisposition, TextInputOptions};
use baozi_core::__scene_integration::integration::SceneParseOutcome;
use baozi_operation::{
    PhysicalStorageAccount, PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountLimits,
};

fn start_store<'inv>(
    parts: ImportStoreBodyParts<'inv>,
) -> (ImportStoreSessionOwner<'inv>, PhysicalStorageAccount) {
    let limits = ResourceLimits::default();
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    let account = factory
        .try_create_account(PhysicalStorageAccountLimits::new(u64::MAX, u64::MAX).unwrap())
        .unwrap();
    let import_limits = import_ledger_limits(&limits).expect("test import limits are valid");
    let requirements = ImportStoreBootstrapRequirements::for_node_scene(&import_limits).unwrap();
    let bootstrap = try_import_store_bootstrap(import_limits, requirements).unwrap();
    let owner = ImportStoreSessionOwner::try_start_in_body(
        parts,
        ImportOperationControl::default(),
        &account,
        bootstrap,
    )
    .unwrap();
    (owner, account)
}

fn with_sessions(
    action: impl for<'session, 'first_inv, 'second_inv> FnOnce(
        &mut ParseContext<'session, 'first_inv>,
        &mut ParseContext<'session, 'second_inv>,
    ),
) {
    let mut first_root = ImportStoreInvocationRoot::new();
    let mut second_root = ImportStoreInvocationRoot::new();
    let mut accounts = Vec::new();
    let mut action = Some(action);
    let first_finish = first_root
        .run_body(|first_parts, first_disposition| {
            let (mut first_owner, first_account) = start_store(first_parts);
            let second_finish = second_root
                .run_body(|second_parts, second_disposition| {
                    let (mut second_owner, second_account) = start_store(second_parts);
                    testing::with_context_pair(
                        &mut first_owner,
                        &mut second_owner,
                        action.take().unwrap(),
                    );
                    second_owner
                        .request_finish(second_disposition, SceneParseOutcome::Rejected)
                        .unwrap();
                    accounts.push(second_account);
                })
                .unwrap();
            let _second_finish = second_finish;
            first_owner
                .request_finish(first_disposition, SceneParseOutcome::Rejected)
                .unwrap();
            accounts.push(first_account);
        })
        .unwrap();
    let _first_finish = first_finish;
    drop(first_root);
    drop(second_root);
    for account in accounts {
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }
}

fn assert_receiver_stopped(context: &mut ParseContext<'_, '_>, expected: &'static str) {
    assert!(matches!(context.terminal.borrow().as_ref(),
        Some(ScopeAbortCause::DescriptorContract { code }) if *code == expected
    ));
    assert!(context.poll().is_err());
    assert!(
        context
            .submit(StaticSceneBuilder::new(Presence::Present(&[]), &[]))
            .is_err()
    );
    assert!(context.source_scope_record.borrow().is_none());
}

#[test]
fn foreign_vector_push_rejects_even_when_capacity_is_already_available() {
    with_sessions(|sender, receiver| {
        let mut values = sender.vec::<u8>("session-vector");
        sender.reserve(&mut values, 2).unwrap();
        sender.push(&mut values, 7).unwrap();
        let capacity = values.capacity();
        assert!(capacity > values.len());
        let pointer = values.as_slice().as_ptr();
        assert!(receiver.push(&mut values, 9).is_err());
        assert_eq!(
            (
                values.as_slice(),
                values.capacity(),
                values.as_slice().as_ptr()
            ),
            (&[7][..], capacity, pointer)
        );
        assert_receiver_stopped(receiver, "parse-storage-foreign-session");
        sender.push(&mut values, 11).unwrap();
        sender.poll().unwrap();
        assert_eq!(values.as_slice(), &[7, 11]);
    });
}

#[test]
fn foreign_vector_growth_rejects_before_reserving_the_other_sessions_storage() {
    with_sessions(|sender, receiver| {
        let mut values = sender.vec::<u8>("session-vector");
        sender.push(&mut values, 7).unwrap();
        let capacity = values.capacity();
        let pointer = values.as_slice().as_ptr();
        assert!(receiver.reserve(&mut values, capacity + 1).is_err());
        assert_eq!(
            (
                values.as_slice(),
                values.capacity(),
                values.as_slice().as_ptr()
            ),
            (&[7][..], capacity, pointer)
        );
        assert_receiver_stopped(receiver, "parse-storage-foreign-session");
        sender.reserve(&mut values, capacity + 1).unwrap();
        sender.push(&mut values, 11).unwrap();
        assert_eq!(values.as_slice(), &[7, 11]);
    });
}

fn source_builder<'session>(
    context: &mut ParseContext<'session, '_>,
) -> SourceScopeRecordBuilder<'session> {
    let outcome = SourceScopeSelectionOutcome::parentless_node_projection(context.source().clone());
    context
        .source_scope_builder(SourceScopeSelectionRequest::DocumentDefault, outcome)
        .unwrap()
}

#[test]
fn source_scope_builder_observe_finish_and_record_reject_foreign_sessions() {
    with_sessions(|sender, receiver| {
        let mut builder = source_builder(sender);
        assert!(
            builder
                .observe(
                    receiver,
                    SourceScopeEntityKind::Node,
                    SourceScopeDisposition::Selected,
                    ""
                )
                .is_err()
        );
        assert_receiver_stopped(receiver, "parse-storage-foreign-session");
        builder
            .observe(
                sender,
                SourceScopeEntityKind::Node,
                SourceScopeDisposition::Selected,
                "nodes/zero",
            )
            .unwrap();
        let record = builder.finish(sender).unwrap();
        sender.record_source_scope(record).unwrap();
        let record = sender
            .source_scope_record
            .borrow_mut()
            .take()
            .unwrap()
            .into_terminal();
        assert_eq!(record.counts(SourceScopeEntityKind::Node).selected(), 1);
    });
    with_sessions(|sender, receiver| {
        let builder = source_builder(sender);
        assert!(builder.finish(receiver).is_err());
        assert_receiver_stopped(receiver, "parse-storage-foreign-session");
        let record = source_builder(sender).finish(sender).unwrap();
        sender.record_source_scope(record).unwrap();
        sender.poll().unwrap();
    });
    with_sessions(|sender, receiver| {
        let record = source_builder(sender).finish(sender).unwrap();
        assert!(receiver.record_source_scope(record).is_err());
        assert_receiver_stopped(receiver, "source-scope-record-owner-mismatch");
        let own_record = source_builder(sender).finish(sender).unwrap();
        sender.record_source_scope(own_record).unwrap();
        sender.poll().unwrap();
    });
}

#[test]
fn record_cursor_checks_its_owner_even_after_exhaustion() {
    for exhausted in [false, true] {
        with_sessions(|sender, receiver| {
            let mut options =
                TextInputOptions::new(TextDecodingMode::RejectInvalid, "session-record");
            if exhausted {
                options = options.with_raw_end(0);
            }
            let mut cursor = sender
                .text_input_record_cursor(sender.diagnostic_source(), options)
                .unwrap()
                .unwrap();
            let offset = cursor.raw_offset();
            assert!(
                cursor
                    .with_next_record(receiver, |_, _, _| -> ParseResult<()> {
                        panic!("a foreign cursor cannot run a callback")
                    })
                    .is_err()
            );
            assert_eq!(cursor.raw_offset(), offset);
            assert_receiver_stopped(receiver, "parse-storage-foreign-session");
            let result = cursor
                .with_next_record(sender, |_, input, _| {
                    assert_eq!(input.text(), "fixture");
                    Ok(())
                })
                .unwrap()
                .unwrap();
            assert_eq!(result, if exhausted { None } else { Some(()) });
            assert!(
                cursor
                    .with_next_record(sender, |_, _, _| -> ParseResult<()> {
                        panic!("an exhausted local cursor cannot run a callback")
                    })
                    .unwrap()
                    .unwrap()
                    .is_none()
            );
            sender.poll().unwrap();
        });
    }
}

thread_local! {
    static FOREIGN_FAILURE: RefCell<Option<ParseFailure>> = const { RefCell::new(None) };
}

struct ForeignFailureFormat;

impl crate::Format for ForeignFailureFormat {
    type Options = crate::NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut crate::RegistryBuildScope<'_>,
    ) -> Result<crate::CompiledOptions<Self::Options>, crate::OptionCompileError> {
        crate::NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> crate::FormatDescriptor {
        crate::FormatDescriptor::builder(
            baozi_core::FormatId::new("dev.baozi.test.foreign-failure").unwrap(),
            "Foreign failure fixture",
        )
        .extensions(["bin"])
        .encoding(crate::FormatEncoding::Binary)
        .build()
        .unwrap()
    }

    fn detect(
        &self,
        _probe: &crate::Probe<'_>,
        _hint: &crate::ReadHint,
        _scope: &mut crate::DetectionScope<'_, '_>,
    ) -> crate::DetectionResult<crate::DetectionOutcome> {
        Ok(crate::DetectionOutcome::Match(
            crate::ReadConfidence::Certain,
        ))
    }

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> ParseResult<()> {
        context.submit(StaticSceneBuilder::new(Presence::Present(&[]), &[]))?;
        Err(FOREIGN_FAILURE.with(|slot| slot.borrow_mut().take().unwrap()))
    }
}

#[test]
fn a_foreign_failure_cannot_publish_or_supply_the_receiving_sessions_cause() {
    let mut failure = None;
    with_sessions(|sender, receiver| {
        failure = Some(sender.allocation_failure("other-session"));
        receiver.poll().unwrap();
        assert!(receiver.terminal.borrow().is_none());
    });
    FOREIGN_FAILURE.with(|slot| {
        assert!(slot.borrow().is_none());
        *slot.borrow_mut() = failure;
    });
    let mut registry = crate::RegistryBuilder::new();
    registry.register(ForeignFailureFormat).unwrap();
    let plan = registry
        .freeze(crate::RegistryBuildLimits::default())
        .unwrap()
        .plan(
            &crate::ImportRequest::new(),
            crate::OptionCompileLimits::default(),
        )
        .unwrap();
    let failure = plan
        .read_bytes(
            AssetPath::new("foreign.bin").unwrap(),
            b"fixture",
            ImportOperationControl::default(),
        )
        .unwrap_err()
        .into_operation_failure()
        .unwrap();
    assert!(
        matches!(failure.cause(), crate::ImportCause::Scope(abort) if matches!(
            abort.cause(), ScopeAbortCause::DescriptorContract { code: "scope-failure-without-terminal-cause" }
        ))
    );
    assert_eq!(failure.ledger().committed_canonical_members(), 0);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert!(failure.diagnostics().is_empty());
}
