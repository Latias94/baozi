//! Direct parser services. The host owns operation entry, accounting and publication.
use super::*;
use baozi_operation::__retained_store_integration::authority::RetainedStorage;

impl<'session, 'inv: 'session> ParseContext<'session, 'inv> {
    pub(crate) fn with_services<T>(
        &mut self,
        action: impl FnOnce(&mut ParseServices<'_, '_, 'session>) -> ParseResult<T>,
    ) -> ParseResult<T> {
        self.with_operation(|root| action(&mut root.services()?))
    }

    /// Checks cancellation and the terminal session state before another bounded batch.
    pub fn poll(&mut self) -> ParseResult<()> {
        self.charge_batch([])
    }

    /// Admits one bounded source or semantic batch before it is processed.
    ///
    /// Parser admissions increase attempted work. They do not claim that an unobserved parser
    /// body completed; host IO, retained writes and canonical operations record their own work.
    pub fn charge(&mut self, class: ImportWorkClass, amount: u64) -> ParseResult<()> {
        self.charge_batch([(class, amount)])
    }

    /// Admits the dimensions of one semantic batch without parser roles or completion frames.
    pub fn charge_batch<const N: usize>(
        &mut self,
        charges: [(ImportWorkClass, u64); N],
    ) -> ParseResult<()> {
        preflight_terminal(self.terminal)?;
        if self.callback_active.get() {
            return Err(self.descriptor_contract_failure("parse-capability-reentered"));
        }
        let exceeded = charges.iter().find_map(|(class, amount)| {
            class
                .accounting(self.limits)
                .1
                .filter(|(_, limit)| amount > limit)
        });
        if let Some((resource, limit)) = exceeded {
            self.store_owner
                .admit_service_work([])
                .map_err(|cause| latch_abort(self.terminal, cause.into_scope_abort_cause()))?;
            return Err(self.resource_limit_exceeded(resource, limit));
        }
        self.store_owner
            .admit_service_work(
                charges.map(|(class, amount)| (class.accounting(self.limits).0, amount)),
            )
            .map_err(|cause| latch_abort(self.terminal, cause.into_scope_abort_cause()))
    }

    pub fn allocation_failure(&self, resource: &'static str) -> ParseFailure {
        latch_abort(self.terminal, ScopeAbortCause::Allocation { resource })
    }

    pub(crate) fn descriptor_contract_failure(&self, code: &'static str) -> ParseFailure {
        latch_abort(self.terminal, ScopeAbortCause::DescriptorContract { code })
    }

    pub(crate) fn session_issuer(&self) -> &'session DependencyOriginIssuer {
        self.dependency_origin_issuer
    }

    pub(crate) fn text_profile(&self) -> Option<&crate::TextProfile> {
        self.descriptor.text_profile()
    }

    pub(crate) fn check_session(&self, issuer: &DependencyOriginIssuer) -> ParseResult<()> {
        preflight_terminal(self.terminal)?;
        if std::ptr::eq(issuer, self.dependency_origin_issuer) {
            Ok(())
        } else {
            Err(self.descriptor_contract_failure("parse-storage-foreign-session"))
        }
    }

    pub fn resource_limit_exceeded(&self, resource: &'static str, limit: u64) -> ParseFailure {
        latch_abort(
            self.terminal,
            ScopeAbortCause::ResourceLimit { resource, limit },
        )
    }

    pub fn enforce_resource_limit(
        &self,
        resource: &'static str,
        value: u64,
        limit: u64,
    ) -> ParseResult<()> {
        preflight_terminal(self.terminal)?;
        if value > limit {
            Err(self.resource_limit_exceeded(resource, limit))
        } else {
            Ok(())
        }
    }

    pub fn format_failure<P: FormatFailureEvidenceProducer>(
        &mut self,
        producer: P,
    ) -> ParseFailure {
        self.capture_format_failure(producer)
    }

    /// Creates fallible typed scratch storage owned by this session.
    pub fn vec<T>(&self, resource: &'static str) -> MeteredVec<'session, T> {
        MeteredVec {
            values: Vec::new(),
            capacity: None,
            identity: self.storage_identity(),
            class: ImportStorageClass::FormatNormalization,
            resource,
        }
    }

    /// Moves completed F32 geometry directly into a session-bound authoring field.
    /// Its original scratch reservation remains attached until Scene construction adopts it.
    ///
    /// ```compile_fail,E0521
    /// use baozi_import::{ParseContext, authoring::{AttributeDomain, AttributeSemantic, GeometryAttributeAuthoring}};
    /// fn require_static<T: 'static>(_: T) {}
    /// fn escape<'session, 'inv: 'session>(ctx: &mut ParseContext<'session, 'inv>) {
    ///     let values = ctx.vec::<f32>("positions");
    ///     let field: GeometryAttributeAuthoring<'session> = ctx.geometry_f32(
    ///         AttributeSemantic::Position, AttributeDomain::Vertex, 3, values,
    ///     ).unwrap();
    ///     require_static(field);
    /// }
    /// ```
    pub fn geometry_f32<E>(
        &mut self,
        semantic: crate::authoring::AttributeSemantic,
        domain: crate::authoring::AttributeDomain,
        lanes: u8,
        values: MeteredVec<'session, f32>,
    ) -> ParseResult<crate::authoring::GeometryAttributeAuthoring<'session, E>> {
        Ok(crate::authoring::GeometryAttributeAuthoring::owned_f32(
            semantic,
            domain,
            lanes,
            self.bind_geometry_vec(values)?,
        ))
    }

    /// Moves completed F32 triples directly into a session-bound authoring field.
    pub fn geometry_f32x3<E>(
        &mut self,
        semantic: crate::authoring::AttributeSemantic,
        domain: crate::authoring::AttributeDomain,
        values: MeteredVec<'session, [f32; 3]>,
    ) -> ParseResult<crate::authoring::GeometryAttributeAuthoring<'session, E>> {
        Ok(crate::authoring::GeometryAttributeAuthoring::owned_f32x3(
            semantic,
            domain,
            self.bind_geometry_vec(values)?,
        ))
    }

    pub(super) fn bind_geometry_vec<T>(
        &mut self,
        values: MeteredVec<'session, T>,
    ) -> ParseResult<RetainedStorage<Vec<T>>> {
        preflight_terminal(self.terminal)?;
        if self.callback_active.get() {
            return Err(self.descriptor_contract_failure("parse-capability-reentered"));
        }
        self.check_session(values.identity.issuer)?;
        values.identity.preflight_active()?;
        self.poll()?;
        if values.class.dimension() != ImportDimension::ScratchBytes {
            return Err(self.descriptor_contract_failure("geometry-storage-class-invalid"));
        }
        let bytes = values
            .capacity()
            .checked_mul(size_of::<T>())
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or_else(|| self.allocation_failure(values.resource))?;
        match values.capacity.as_ref() {
            Some(token) if token.bytes() != bytes => {
                return Err(self
                    .descriptor_contract_failure("metered-storage-capacity-reservation-mismatch"));
            }
            None if values.capacity() != 0 => {
                return Err(self
                    .descriptor_contract_failure("metered-storage-capacity-without-reservation"));
            }
            _ => {}
        }
        let MeteredVec {
            values, capacity, ..
        } = values;
        Ok(match capacity {
            Some(token) => token.bind_storage(values),
            None => RetainedStorage::<Vec<T>>::empty(),
        })
    }

    pub fn string(&self, resource: &'static str) -> MeteredString<'session> {
        MeteredString {
            value: String::new(),
            capacity: None,
            identity: self.storage_identity(),
            class: ImportStorageClass::FormatNormalization,
            resource,
        }
    }

    pub fn ordered_map<K, V>(&self, resource: &'static str) -> MeteredOrderedMap<'session, K, V> {
        MeteredOrderedMap {
            value: OrderedMap::new(),
            capacity: None,
            identity: self.storage_identity(),
            class: ImportStorageClass::FormatNormalization,
            resource,
        }
    }

    fn storage_identity(&self) -> StorageIdentity<'session> {
        StorageIdentity {
            issuer: self.dependency_origin_issuer,
            terminal: self.terminal,
        }
    }

    /// Creates a vector for a known element count and admits its exact backing capacity.
    /// Later growth uses the ordinary metered `reserve` or `push` methods.
    pub fn vec_with_capacity<T>(
        &mut self,
        resource: &'static str,
        count: usize,
    ) -> ParseResult<MeteredVec<'session, T>> {
        let values = self.vec(resource);
        if count == 0 || size_of::<T>() == 0 {
            return Ok(values);
        }
        self.with_services(|services| services.storage()?.allocate_exact_vec(values, count))
    }

    pub fn reserve<T>(
        &mut self,
        values: &mut MeteredVec<'session, T>,
        additional: usize,
    ) -> ParseResult<()> {
        self.check_session(values.identity.issuer)?;
        if additional <= values.capacity() - values.len() {
            return self.poll();
        }
        self.with_services(|services| values.try_reserve(services, additional))
    }

    pub fn push<T>(&mut self, values: &mut MeteredVec<'session, T>, value: T) -> ParseResult<()> {
        self.check_session(values.identity.issuer)?;
        if values.len() < values.capacity() {
            values.try_push_reserved(value)
        } else {
            self.with_services(|services| values.try_push(services, value))
        }
    }

    pub fn extend<T: Copy>(
        &mut self,
        values: &mut MeteredVec<'session, T>,
        source: &[T],
    ) -> ParseResult<()> {
        self.reserve(values, source.len())?;
        for chunk in source.chunks(metered_copy_chunk_len::<T>()) {
            self.poll()?;
            values.try_extend_from_slice_reserved(chunk)?;
        }
        Ok(())
    }

    pub fn resize<T: Copy>(
        &mut self,
        values: &mut MeteredVec<'session, T>,
        len: usize,
        value: T,
    ) -> ParseResult<()> {
        self.with_services(|services| values.try_resize(services, len, value))
    }

    pub fn reserve_string(
        &mut self,
        value: &mut MeteredString<'session>,
        additional: usize,
    ) -> ParseResult<()> {
        self.check_session(value.identity.issuer)?;
        if additional <= value.capacity() - value.len() {
            return self.poll();
        }
        self.with_services(|services| value.try_reserve(services, additional))
    }

    pub fn append(&mut self, value: &mut MeteredString<'session>, text: &str) -> ParseResult<()> {
        self.check_session(value.identity.issuer)?;
        self.reserve_string(value, text.len())?;
        let mut start = 0;
        while start < text.len() {
            let mut end = (start + METERED_COPY_POLL_INTERVAL).min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            self.poll()?;
            value.try_push_str_reserved(&text[start..end])?;
            start = end;
        }
        Ok(())
    }

    pub fn append_char(
        &mut self,
        value: &mut MeteredString<'session>,
        character: char,
    ) -> ParseResult<()> {
        self.with_services(|services| value.try_push_char(services, character))
    }

    pub fn write_fmt(
        &mut self,
        value: &mut MeteredString<'session>,
        arguments: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        self.with_services(|services| value.try_write_fmt(services, arguments))
    }

    pub fn reserve_map<K: Ord, V>(
        &mut self,
        values: &mut MeteredOrderedMap<'session, K, V>,
        additional: usize,
    ) -> ParseResult<()> {
        self.with_services(|services| values.try_reserve(services, additional))
    }

    pub fn insert<K: Ord, V>(
        &mut self,
        values: &mut MeteredOrderedMap<'session, K, V>,
        key: K,
        value: V,
    ) -> ParseResult<Option<V>> {
        self.with_services(|services| values.try_insert(services, key, value))
    }

    pub fn decoded_text(
        &mut self,
        len: usize,
        resource: &'static str,
    ) -> ParseResult<MeteredDecodedText<'session>> {
        self.with_services(|services| services.metered_decoded_text(len, resource))
    }

    pub fn append_decoded(
        &mut self,
        value: &mut MeteredDecodedText<'session>,
        text: &str,
    ) -> ParseResult<()> {
        self.check_session(value.identity.issuer)?;
        let mut start = 0;
        while start < text.len() {
            let mut end = (start + METERED_COPY_POLL_INTERVAL).min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            self.poll()?;
            value.try_push_str_reserved(&text[start..end])?;
            start = end;
        }
        Ok(())
    }

    pub fn finish_decoded(
        &mut self,
        value: MeteredDecodedText<'session>,
    ) -> ParseResult<MeteredDecodedText<'session>> {
        self.with_services(|services| value.finish_exact(services))
    }

    pub fn dependency(
        &mut self,
        origin: &DependencyOrigin<'session>,
        role: &DependencyRoleId,
        reference: &str,
    ) -> ParseResult<DependencyOutcome<'session>> {
        self.with_operation(|root| root.dependency(origin, role, reference))
    }

    pub fn into_available_dependency(
        &mut self,
        outcome: DependencyOutcome<'session>,
    ) -> ParseResult<DependencySnapshot<'session>> {
        preflight_terminal(self.terminal)?;
        outcome
            .into_result()
            .map_err(|_| self.descriptor_contract_failure("required-dependency-became-unavailable"))
    }

    pub fn report_progress(
        &mut self,
        phase: ImportProgressPhase,
        unit: ImportProgressUnit,
        completed: u64,
        total: Option<u64>,
    ) -> ParseResult<()> {
        self.with_services(|services| services.report_progress(phase, unit, completed, total))
    }

    pub fn emit_diagnostic(
        &mut self,
        severity: DiagnosticSeverity,
        code: DiagnosticCode,
        message: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        self.with_services(|services| services.emit_diagnostic(severity, code, message))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn emit_diagnostic_with(
        &mut self,
        severity: DiagnosticSeverity,
        code: DiagnosticCode,
        phase: ImportProgressPhase,
        source: DiagnosticSource<'_>,
        range: Option<DiagnosticByteRange>,
        object_path: Option<&str>,
        details: impl FnOnce(&mut dyn DiagnosticDetailSink),
        message: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        self.with_services(|services| {
            services.emit_diagnostic_with(
                severity,
                code,
                phase,
                source,
                range,
                object_path,
                details,
                message,
            )
        })
    }

    /// Emits a diagnostic for a conformed line from the primary asset or an acquired sidecar.
    ///
    /// The location supplies its source, raw byte range, and one-based byte column. A location
    /// issued by a different import fails before diagnostic formatting.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_text_diagnostic_with(
        &mut self,
        severity: DiagnosticSeverity,
        code: DiagnosticCode,
        phase: ImportProgressPhase,
        location: TextDiagnosticLocation<'_>,
        object_path: Option<&str>,
        details: impl FnOnce(&mut dyn DiagnosticDetailSink),
        message: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        self.with_services(|services| {
            services.emit_text_diagnostic_with(
                severity,
                code,
                phase,
                location,
                object_path,
                details,
                message,
            )
        })
    }

    pub fn record_format_recovery(
        &mut self,
        code: DiagnosticCode,
        source: DiagnosticSource<'_>,
        range: DiagnosticByteRange,
        message: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        self.with_services(|services| services.record_format_recovery(code, source, range, message))
    }

    pub fn record_source_semantic_loss(
        &mut self,
        code: DiagnosticCode,
        subject: SourceScopeEntityKind,
        object_path: &str,
        details: impl FnOnce(&mut dyn DiagnosticDetailSink),
        message: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        self.with_services(|services| {
            services.record_source_semantic_loss(code, subject, object_path, details, message)
        })
    }

    pub fn source_scope_builder(
        &mut self,
        request: SourceScopeSelectionRequest,
        outcome: SourceScopeSelectionOutcome,
    ) -> ParseResult<SourceScopeRecordBuilder<'session>> {
        self.with_services(|services| services.source_scope_builder(request, outcome))
    }

    pub fn record_source_scope(
        &mut self,
        record: FinalizedSourceScopeRecord<'session>,
    ) -> ParseResult<()> {
        self.with_services(|services| services.record_source_scope(record))
    }

    pub(crate) fn record_format_recovery_with_location(
        &mut self,
        code: DiagnosticCode,
        source: DiagnosticSource<'_>,
        range: DiagnosticByteRange,
        location: Option<DiagnosticLineColumn>,
        message: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        self.with_services(|services| {
            services.record_format_recovery_with_location(code, source, range, location, message)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_diagnostic_with_location(
        &mut self,
        severity: DiagnosticSeverity,
        code: DiagnosticCode,
        phase: ImportProgressPhase,
        source: DiagnosticSource<'_>,
        range: Option<DiagnosticByteRange>,
        location: Option<DiagnosticLineColumn>,
        object_path: Option<&str>,
        details: impl FnOnce(&mut dyn DiagnosticDetailSink),
        message: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        self.with_services(|services| {
            services.emit_diagnostic_with_location(
                severity,
                code,
                phase,
                source,
                range,
                location,
                object_path,
                details,
                message,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primary::PrimarySource;
    use crate::store::try_import_store_plan;
    use crate::{ImportOperationControl, TextInputOptions};
    use std::collections::HashSet;

    #[test]
    fn text_diagnostic_location_rejects_foreign_session_with_identical_primary() {
        let mut first_owner = text_test_owner();
        let mut second_owner = text_test_owner();
        crate::scope::testing::with_context_pair(
            &mut first_owner,
            &mut second_owner,
            |first, second| {
                let primary = PrimarySource::borrowed(first.source(), first.primary_bytes());
                first.primary = primary;
                second.primary = primary;
                assert_eq!(first.source(), second.source());
                assert!(std::ptr::eq(first.primary_bytes(), second.primary_bytes()));
                let location = first
                    .with_conformed_text_input(
                        first.diagnostic_source(),
                        TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
                        |context, input, _| {
                            let line = input.lines().next(context)?.unwrap();
                            Ok(line.start_diagnostic_location())
                        },
                    )
                    .unwrap()
                    .unwrap();
                let code = DiagnosticCode::new("test.text_location_owner").unwrap();
                first
                    .emit_text_diagnostic_with(
                        DiagnosticSeverity::Warning,
                        code,
                        ImportProgressPhase::Decode,
                        location,
                        None,
                        |_| {},
                        format_args!("local text location"),
                    )
                    .unwrap();
                {
                    let diagnostics = first.diagnostics.borrow();
                    let diagnostic = &diagnostics.diagnostics()[0];
                    assert_eq!(diagnostic.source(), first.source());
                    assert_eq!(diagnostic.byte_range(), Some(location.byte_range()));
                    assert_eq!(diagnostic.line_column(), Some(location.line_column()));
                }
                let summary = second.diagnostics.borrow().summary();
                let details_called = Cell::new(false);
                assert!(
                    second
                        .emit_text_diagnostic_with(
                            DiagnosticSeverity::Warning,
                            code,
                            ImportProgressPhase::Decode,
                            location,
                            None,
                            |_| details_called.set(true),
                            format_args!("foreign text location"),
                        )
                        .is_err(),
                    "another session must reject a text location even for identical primary bytes"
                );
                assert!(!details_called.get());
                assert!(second.diagnostics.borrow().diagnostics().is_empty());
                assert_eq!(second.diagnostics.borrow().summary(), summary);
                assert!(matches!(
                    second.terminal.borrow().as_ref(),
                    Some(ScopeAbortCause::DescriptorContract {
                        code: "parse-storage-foreign-session"
                    })
                ));
                assert!(second.poll().is_err());
                first.poll().unwrap();
            },
        );
    }

    fn text_test_owner() -> ImportStoreSessionOwner {
        ImportStoreSessionOwner::try_new(
            ImportOperationControl::default(),
            try_import_store_plan(&ResourceLimits::default()).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn text_diagnostic_locations_preserve_copy_eq_hash_and_bounded_range_ownership() {
        fn locations<'session>(
            context: &mut ParseContext<'session, '_>,
        ) -> [TextDiagnosticLocation<'session>; 3] {
            context
                .with_conformed_text_input(
                    context.diagnostic_source(),
                    TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
                    |context, input, _| {
                        let line = input.lines().next(context)?.unwrap();
                        let start = line.start_diagnostic_location();
                        Ok([
                            start,
                            line.diagnostic_location(start.byte_range()).unwrap(),
                            line.diagnostic_location(DiagnosticByteRange::new(1, 4).unwrap())
                                .unwrap(),
                        ])
                    },
                )
                .unwrap()
                .unwrap()
        }

        let mut first_owner = text_test_owner();
        let mut second_owner = text_test_owner();
        crate::scope::testing::with_context_pair(
            &mut first_owner,
            &mut second_owner,
            |first, second| {
                second.primary = first.primary;
                let first_locations = locations(first);
                let second_locations = locations(second);
                assert_eq!(first_locations[0], first_locations[1]);
                assert_ne!(first_locations[0], second_locations[0]);
                let mut distinct = HashSet::from(first_locations);
                distinct.extend(second_locations);
                distinct.extend(first_locations);
                assert_eq!(distinct.len(), 4);
                assert!(distinct.contains(&first_locations[0]));
                let code = DiagnosticCode::new("test.text_location_owner").unwrap();
                second
                    .emit_text_diagnostic_with(
                        DiagnosticSeverity::Warning,
                        code,
                        ImportProgressPhase::Decode,
                        second_locations[2],
                        None,
                        |_| {},
                        format_args!("receiver local text location"),
                    )
                    .unwrap();
                let summary = second.diagnostics.borrow().summary();
                assert!(
                    second
                        .emit_text_diagnostic_with(
                            DiagnosticSeverity::Warning,
                            code,
                            ImportProgressPhase::Decode,
                            first_locations[2],
                            None,
                            |_| panic!("foreign locations must not run diagnostic details"),
                            format_args!("foreign bounded text location"),
                        )
                        .is_err()
                );
                assert_eq!(second.diagnostics.borrow().summary(), summary);
                assert!(matches!(
                    second.terminal.borrow().as_ref(),
                    Some(ScopeAbortCause::DescriptorContract {
                        code: "parse-storage-foreign-session"
                    })
                ));
                first.poll().unwrap();
            },
        );
    }

    #[test]
    fn dependency_text_location_survives_its_record_and_distinguishes_equal_offsets() {
        crate::scope::testing::with_context(&mut text_test_owner(), |context| {
            let snapshot = text_test_snapshot(context);
            let options = TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text");
            let primary = context
                .with_conformed_text_input(
                    context.diagnostic_source(),
                    options,
                    |context, input, _| {
                        let line = input.lines().next(context)?.unwrap();
                        Ok(line.start_diagnostic_location())
                    },
                )
                .unwrap()
                .unwrap();
            let sidecar = {
                let mut cursor = context
                    .text_input_record_cursor(snapshot.diagnostic_source(), options)
                    .unwrap()
                    .unwrap();
                cursor
                    .with_next_record(context, |context, input, _| {
                        let line = input.lines().next(context)?.unwrap();
                        assert_eq!(line.text(), "sidecar");
                        Ok(line.start_diagnostic_location())
                    })
                    .unwrap()
                    .unwrap()
                    .unwrap()
            };
            assert_eq!(primary.byte_range(), sidecar.byte_range());
            assert_eq!(primary.line_column(), sidecar.line_column());
            assert_eq!(HashSet::from([primary, sidecar]).len(), 2);
            let code = DiagnosticCode::new("test.text_location_source").unwrap();
            for location in [primary, sidecar] {
                context
                    .emit_text_diagnostic_with(
                        DiagnosticSeverity::Warning,
                        code,
                        ImportProgressPhase::Decode,
                        location,
                        None,
                        |_| {},
                        format_args!("local text location"),
                    )
                    .unwrap();
            }
            let diagnostics = context.diagnostics.borrow();
            assert_eq!(diagnostics.diagnostics()[0].source(), context.source());
            let diagnostic = &diagnostics.diagnostics()[1];
            assert_eq!(diagnostic.source(), snapshot.identity().path());
            assert_eq!(diagnostic.byte_range(), Some(sidecar.byte_range()));
            assert_eq!(diagnostic.line_column(), Some(sidecar.line_column()));
        });
    }

    #[test]
    fn foreign_diagnostic_source_is_rejected_at_each_public_entry() {
        enum Entry {
            Conformance,
            RecordCursor,
            Diagnostic,
            Recovery,
        }

        for entry in [
            Entry::Conformance,
            Entry::RecordCursor,
            Entry::Diagnostic,
            Entry::Recovery,
        ] {
            crate::scope::testing::with_context_pair(
                &mut text_test_owner(),
                &mut text_test_owner(),
                |first, second| {
                    second.primary = first.primary;
                    let snapshot = text_test_snapshot(first);
                    let source = match entry {
                        Entry::Conformance => first.diagnostic_source(),
                        _ => snapshot.diagnostic_source(),
                    };
                    let options =
                        TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text");
                    let code = DiagnosticCode::new("test.foreign_source").unwrap();
                    let summary = second.diagnostics.borrow().summary();
                    let rejected = match entry {
                        Entry::Conformance => second
                            .with_conformed_text_input(
                                source,
                                options,
                                |_, _, _| -> ParseResult<()> {
                                    panic!("foreign sources must not run conformance callbacks")
                                },
                            )
                            .is_err(),
                        Entry::RecordCursor => {
                            second.text_input_record_cursor(source, options).is_err()
                        }
                        Entry::Diagnostic => second
                            .emit_diagnostic_with(
                                DiagnosticSeverity::Warning,
                                code,
                                ImportProgressPhase::Decode,
                                source,
                                None,
                                None,
                                |_| panic!("foreign sources must not run diagnostic details"),
                                format_args!("foreign source"),
                            )
                            .is_err(),
                        Entry::Recovery => second
                            .record_format_recovery(
                                code,
                                source,
                                DiagnosticByteRange::new(0, 1).unwrap(),
                                format_args!("foreign recovery"),
                            )
                            .is_err(),
                    };
                    assert!(rejected);
                    assert!(matches!(
                        second.terminal.borrow().as_ref(),
                        Some(ScopeAbortCause::DescriptorContract {
                            code: "parse-storage-foreign-session"
                        })
                    ));
                    assert_eq!(second.diagnostics.borrow().summary(), summary);
                    assert!(second.diagnostics.borrow().diagnostics().is_empty());
                    assert!(second.loss_evidence.borrow().is_empty());
                    first.poll().unwrap();
                },
            );
        }
    }

    fn text_test_snapshot<'session>(
        context: &mut ParseContext<'session, '_>,
    ) -> DependencySnapshot<'session> {
        let primary = context.primary.asset_backing().unwrap();
        let issuer = context.session_issuer();
        let identity = DependencyIdentity::new(
            primary.authority.clone(),
            AssetPath::new("sidecar.txt").unwrap(),
        );
        context
            .with_operation(|operation| -> ParseResult<_> {
                let identity = operation
                    .clone_dependency_snapshot_identity(&identity, None)
                    .map_err(|cause| operation.abort(cause))?;
                let bytes = operation
                    .share_dependency_snapshot(AssetSnapshot::Shared(Arc::from(&b"sidecar\n"[..])))
                    .map_err(|cause| operation.abort(cause))?;
                Ok(DependencySnapshot::new(
                    issuer,
                    primary.io,
                    0,
                    identity,
                    bytes,
                    DependencyCacheDisposition::Fresh,
                ))
            })
            .unwrap()
    }
}
