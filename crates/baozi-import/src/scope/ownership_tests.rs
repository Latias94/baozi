//! Ownership checks through real public parser services and two independent sessions.

use super::*;
use crate::authoring::{
    AttributeDomain, AttributeSemantic, AuthoringRange, GeometryAttributeAuthoring,
    GeometryLogicalMeshAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    MaterialAssignment, MetadataAuthoringBatch, Presence, ProfileAuthoringBatch, ProfileOwner,
    ResourceIdentityLocalId, SceneAuthoringBatch, SourceIdentityAuthoring, SourceIdentityLocalId,
    SourceObjectKind, SourceObjectLocator, SourceOriginAuthoring,
};
use crate::ledger::ImportOperationControl;
use crate::store::try_import_store_plan;
use crate::{SourceScopeDisposition, TextInputOptions};

fn start_store() -> ImportStoreSessionOwner {
    let limits = ResourceLimits::default();

    let plan = try_import_store_plan(&limits).unwrap();
    ImportStoreSessionOwner::try_new(ImportOperationControl::default(), plan).unwrap()
}

fn bind_fixture_primary(context: &mut ParseContext<'_, '_>) {
    let path = context.source().clone();
    let length = context.primary_bytes().len();
    context
        .with_operation(|operation| -> ParseResult<()> {
            operation
                .resource_graph
                .borrow_mut()
                .bind_primary(&mut operation.store, &path, length)
                .map_err(|cause| operation.abort(cause.into_scope_cause()))
        })
        .unwrap();
}

fn with_sessions(
    action: impl for<'session, 'first_inv, 'second_inv> FnOnce(
        &mut ParseContext<'session, 'first_inv>,
        &mut ParseContext<'session, 'second_inv>,
    ),
) {
    let mut first_owner = start_store();
    let mut second_owner = start_store();
    testing::with_context_pair(&mut first_owner, &mut second_owner, action);
}

fn assert_receiver_stopped(context: &mut ParseContext<'_, '_>, expected: &'static str) {
    assert!(matches!(context.terminal.borrow().as_ref(),
        Some(ScopeAbortCause::DescriptorContract { code }) if *code == expected
    ));
    assert!(context.poll().is_err());
    assert!(
        context
            .submit(SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[]))
            .is_err()
    );
    assert!(context.source_scope_record.borrow().is_none());
}

#[test]
fn geometry_binding_moves_original_scalar_and_triple_backings_into_the_published_scene() {
    for class in [
        ImportStorageClass::BackendDecode,
        ImportStorageClass::FormatNormalization,
    ] {
        for triples in [false, true] {
            let mut owner = start_store();
            let pointer = testing::with_context(&mut owner, |context| {
                bind_fixture_primary(context);
                let (attribute, pointer): (GeometryAttributeAuthoring<'_>, *const f32) = if triples
                {
                    let mut values = context
                        .with_services(|services| {
                            Ok(services.metered_vec(class, "owned-position-triples"))
                        })
                        .unwrap();
                    context.reserve(&mut values, 11).unwrap();
                    context
                        .extend(
                            &mut values,
                            &[[-0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                        )
                        .unwrap();
                    let pointer = values.as_slice().as_ptr().cast::<f32>();
                    (
                        context
                            .geometry_f32x3(
                                AttributeSemantic::Position,
                                AttributeDomain::Vertex,
                                values,
                            )
                            .unwrap(),
                        pointer,
                    )
                } else {
                    let mut values = context
                        .with_services(|services| {
                            Ok(services.metered_vec(class, "owned-position-scalars"))
                        })
                        .unwrap();
                    context.reserve(&mut values, 33).unwrap();
                    context
                        .extend(&mut values, &[-0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0])
                        .unwrap();
                    let pointer = values.as_slice().as_ptr();
                    (
                        context
                            .geometry_f32(
                                AttributeSemantic::Position,
                                AttributeDomain::Vertex,
                                3,
                                values,
                            )
                            .unwrap(),
                        pointer,
                    )
                };
                let mut attributes = [attribute];
                let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
                let primitives = [GeometryPrimitiveAuthoring::new(
                    GeometryTopologyAuthoring::Points,
                    Presence::Absent,
                    MaterialAssignment::Unspecified,
                    AuthoringRange::new(0, 1),
                )];
                let format = context.selected_format_id();
                let locator = SourceObjectLocator::indexed(SourceObjectKind::Primitive, 17);
                let sources = [SourceIdentityAuthoring::new(
                    ResourceIdentityLocalId::new(0),
                    format,
                    &locator,
                )];
                let origins = [SourceOriginAuthoring::new(
                    ProfileOwner::Primitive(0),
                    SourceIdentityLocalId::new(0),
                )];
                context
                    .submit(
                        SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[])
                            .with_geometry(&meshes, &primitives, &mut attributes, &[])
                            .with_profile(
                                ProfileAuthoringBatch::new(
                                    &[],
                                    &sources,
                                    MetadataAuthoringBatch::empty(),
                                )
                                .with_source_origins(&origins),
                            ),
                    )
                    .unwrap_or_else(|failure| {
                        panic!(
                            "owned geometry submission failed: {failure:?}; {:?}",
                            context.terminal.borrow()
                        );
                    });
                pointer
            });
            let terminal = crate::store::finish_scene(
                owner.into_finish(crate::store::ImportParserOutcome::Accepted),
            )
            .unwrap();
            let crate::store::ImportStoreTerminalOutcome::Success { scene, .. } = terminal else {
                panic!(
                    "consumed ordinary geometry must complete without outstanding parser storage"
                );
            };
            assert_eq!(scene.profile_resource_count(), 1);
            assert_eq!(scene.source_identity_count(), 1);
            let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
            assert!(
                scene
                    .source_origin(primitive.metadata_owner())
                    .unwrap()
                    .is_some()
            );
            let baozi_core::AttributeData::DenseF32 { lanes: 3, values } =
                primitive.positions().unwrap().data()
            else {
                panic!("owned positions must retain their original scalar width");
            };
            assert_eq!(values.as_ptr(), pointer);
            assert_eq!(values, &[-0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
            assert_eq!(values[0].to_bits(), (-0.0_f32).to_bits());
        }
    }
}

#[test]
fn geometry_binding_preserves_reserved_empty_capacity_and_needs_no_token_for_true_empty() {
    let mut owner = start_store();
    testing::with_context(&mut owner, |context| {
        bind_fixture_primary(context);
        let empty = context.vec::<f32>("empty-position-scalars");
        let storage = context.bind_geometry_vec(empty).unwrap();
        assert_eq!(storage.as_ref().capacity(), 0);
        drop(storage);
        let empty = context.vec::<[f32; 3]>("empty-position-triples");
        let storage = context.bind_geometry_vec(empty).unwrap();
        assert_eq!(storage.as_ref().capacity(), 0);
        drop(storage);

        let mut values = context.vec::<[f32; 3]>("reserved-empty-positions");
        context.reserve(&mut values, 7).unwrap();
        let capacity = values.capacity();
        let pointer = values.as_slice().as_ptr();
        let bytes = values.capacity.as_ref().unwrap().bytes();
        assert_eq!(bytes, (capacity * size_of::<[f32; 3]>()) as u64);
        let live = context
            .store_owner
            .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
            .unwrap()
            .live_bytes();
        let storage = context.bind_geometry_vec(values).unwrap();
        assert!(storage.as_ref().is_empty());
        assert_eq!(storage.as_ref().capacity(), capacity);
        assert_eq!(storage.as_ref().as_ptr(), pointer);
        assert_eq!(
            context
                .store_owner
                .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
                .unwrap()
                .live_bytes(),
            live
        );
        drop(storage);
        assert_eq!(
            context
                .store_owner
                .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
                .unwrap()
                .live_bytes(),
            live - bytes
        );
        let empty = context.vec::<f32>("published-empty-positions");
        let mut attributes: [GeometryAttributeAuthoring<'_>; 1] =
            [GeometryAttributeAuthoring::owned_f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                context.bind_geometry_vec(empty).unwrap(),
            )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        context
            .submit(
                SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[]).with_geometry(
                    &meshes,
                    &primitives,
                    &mut attributes,
                    &[],
                ),
            )
            .unwrap_or_else(|failure| {
                panic!(
                    "empty owned geometry submission failed: {failure:?}; {:?}",
                    context.terminal.borrow()
                );
            });
    });
    let terminal =
        crate::store::finish_scene(owner.into_finish(crate::store::ImportParserOutcome::Accepted))
            .unwrap();
    let crate::store::ImportStoreTerminalOutcome::Success { scene, .. } = terminal else {
        panic!("a genuine zero-capacity geometry field must publish without a fabricated token");
    };
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let baozi_core::AttributeData::DenseF32 { lanes: 3, values } =
        primitive.positions().unwrap().data()
    else {
        panic!("empty positions must keep their F32 shape");
    };
    assert!(values.is_empty());
}

#[test]
fn geometry_binding_checks_the_issuer_even_for_unallocated_empty_input() {
    with_sessions(|sender, receiver| {
        let values = sender.vec::<f32>("foreign-empty-geometry");
        assert!(
            receiver
                .geometry_f32::<std::convert::Infallible>(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    values
                )
                .is_err()
        );
        assert_receiver_stopped(receiver, "parse-storage-foreign-session");
        sender.poll().unwrap();
    });
    with_sessions(|sender, receiver| {
        let mut values = sender.vec("foreign-geometry-triples");
        sender.push(&mut values, [1.0_f32, 2.0, 3.0]).unwrap();
        assert!(
            receiver
                .geometry_f32x3::<std::convert::Infallible>(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    values
                )
                .is_err()
        );
        assert_receiver_stopped(receiver, "parse-storage-foreign-session");
        sender.poll().unwrap();
    });
}

#[test]
fn geometry_binding_checks_the_storage_class_even_for_unallocated_empty_input() {
    let mut owner = start_store();
    testing::with_context(&mut owner, |context| {
        let values = context
            .with_services(|services| {
                Ok(services.metered_vec::<f32>(
                    ImportStorageClass::DecodedText,
                    "decoded-text-empty-geometry",
                ))
            })
            .unwrap();
        assert!(
            context
                .geometry_f32::<std::convert::Infallible>(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    values
                )
                .is_err()
        );
        assert_receiver_stopped(context, "geometry-storage-class-invalid");
    });
}

#[test]
fn geometry_binding_rejects_reentry_and_preserves_the_first_terminal_cause() {
    let mut owner = start_store();
    testing::with_context(&mut owner, |context| {
        let values = context.vec::<f32>("reentrant-geometry");
        context.callback_active.set(true);
        assert!(
            context
                .geometry_f32::<std::convert::Infallible>(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    values
                )
                .is_err()
        );
        context.callback_active.set(false);
        assert_receiver_stopped(context, "parse-capability-reentered");
    });
    let mut owner = start_store();
    testing::with_context(&mut owner, |context| {
        let values = context.vec::<[f32; 3]>("terminal-geometry");
        drop(context.allocation_failure("original-geometry-failure"));
        context.callback_active.set(true);
        assert!(
            context
                .geometry_f32x3::<std::convert::Infallible>(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    values
                )
                .is_err()
        );
        context.callback_active.set(false);
        assert!(matches!(
            context.terminal.borrow().as_ref(),
            Some(ScopeAbortCause::Allocation {
                resource: "original-geometry-failure"
            })
        ));
    });
}

#[test]
fn geometry_binding_observes_cancellation_before_transferring_the_token() {
    let cancellation = baozi_operation::CancellationToken::new();
    let limits = ResourceLimits::default();
    let mut owner = ImportStoreSessionOwner::try_new(
        ImportOperationControl::default().with_cancellation(cancellation.clone()),
        try_import_store_plan(&limits).unwrap(),
    )
    .unwrap();
    testing::with_context(&mut owner, |context| {
        let mut values = context.vec("cancelled-geometry");
        context.push(&mut values, 1.0_f32).unwrap();
        cancellation.cancel();
        assert!(
            context
                .geometry_f32::<std::convert::Infallible>(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    values
                )
                .is_err()
        );
        assert!(matches!(
            context.terminal.borrow().as_ref(),
            Some(ScopeAbortCause::Control(
                baozi_operation::ControlCause::Cancelled { .. }
            ))
        ));
        assert!(context.poll().is_err());
    });
    let terminal =
        crate::store::finish_scene(owner.into_finish(crate::store::ImportParserOutcome::Rejected))
            .unwrap();
    assert!(matches!(
        terminal,
        crate::store::ImportStoreTerminalOutcome::Failure { .. }
    ));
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
fn source_scope_builder_count_finish_and_record_reject_foreign_sessions() {
    with_sessions(|sender, receiver| {
        let mut builder = source_builder(sender);
        assert!(
            builder
                .count(
                    receiver,
                    SourceScopeEntityKind::Node,
                    SourceScopeDisposition::Selected,
                    0
                )
                .is_err()
        );
        assert_receiver_stopped(receiver, "parse-storage-foreign-session");
        builder
            .count(
                sender,
                SourceScopeEntityKind::Node,
                SourceScopeDisposition::Selected,
                1,
            )
            .unwrap();
        let record = builder.finish(sender).unwrap();
        sender.record_source_scope(record).unwrap();
        let record = sender.source_scope_record.borrow_mut().take().unwrap();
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
                .with_next_record(sender, |sender, input, _| {
                    let mut lines = input.lines();
                    assert_eq!(lines.next(sender)?.unwrap().text(), "fixture");
                    assert!(lines.next(sender)?.is_none());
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

#[test]
fn conformed_line_cursor_checks_its_owner_before_reading_or_returning_exhaustion() {
    for exhausted in [false, true] {
        with_sessions(|sender, receiver| {
            sender
                .with_conformed_text_input(
                    sender.diagnostic_source(),
                    TextInputOptions::new(TextDecodingMode::RejectInvalid, "session-lines"),
                    |sender, input, _| {
                        let mut lines = input.lines();
                        if exhausted {
                            assert_eq!(lines.next(sender)?.unwrap().text(), "fixture");
                            assert!(lines.next(sender)?.is_none());
                        }
                        assert!(lines.next(receiver).is_err());
                        assert_receiver_stopped(receiver, "parse-storage-foreign-session");
                        if !exhausted {
                            assert_eq!(lines.next(sender)?.unwrap().text(), "fixture");
                        }
                        assert!(lines.next(sender)?.is_none());
                        Ok(())
                    },
                )
                .unwrap()
                .unwrap();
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
        context.submit(SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[]))?;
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
    assert!(failure.diagnostics().is_empty());
}
