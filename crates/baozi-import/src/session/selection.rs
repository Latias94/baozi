//! Confirmed hints followed by content fallback over actual detector outcomes.

use std::cell::RefCell;
use std::ops::Range;

use baozi_core::FormatId;

use crate::config::FormatSelection;
use crate::descriptor::FormatDescriptor;
use crate::detection::DetectionScope;
use crate::error::{DetectionFailure, ImportCause, ScopeAbort, ScopeAbortCause};
use crate::format::{DetectionOutcome, Probe, ReadConfidence};
use crate::ledger::{ImportDimension, ImportProgressPhase, ImportProgressUnit};
use crate::metered_storage::AccountedVec;
use crate::outcome::DetectionEvidence;
use crate::registry::RegistryEntry;
use crate::request::ImportPlan;
use crate::store::ImportStoreSessionOwner;

use super::{ImportSessionData, ReadHint, reserve_retained_bytes, store_cause};

pub(super) fn select<'plan>(
    request: &'plan ImportPlan,
    data: &mut ImportSessionData<'plan, '_>,
    store: &mut ImportStoreSessionOwner,
) -> Result<RegistryEntry<'plan>, ImportCause> {
    let bytes = data
        .primary
        .as_ref()
        .ok_or_else(|| {
            scope_cause(ScopeAbortCause::DescriptorContract {
                code: "primary-snapshot-missing",
            })
        })?
        .bytes();
    let probe_len = usize::try_from(request.config().detection_options().max_probe_bytes())
        .unwrap_or(usize::MAX)
        .min(bytes.len());
    if !data.detection.is_empty() || data.detection.capacity_bytes() != 0 {
        return Err(scope_cause(ScopeAbortCause::DescriptorContract {
            code: "detection-storage-reserved-more-than-once",
        }));
    }
    Selection {
        request,
        hint: ReadHint::from_source(&data.source),
        probe: Probe::new(&bytes[..probe_len], bytes.len() as u64),
        terminal: &data.terminal,
        evidence: &mut data.detection,
        store,
    }
    .run()
}

struct Selection<'a, 'plan> {
    request: &'plan ImportPlan,
    hint: ReadHint<'a>,
    probe: Probe<'a>,
    terminal: &'a RefCell<Option<ScopeAbortCause>>,
    evidence: &'a mut AccountedVec<DetectionEvidence>,
    store: &'a mut ImportStoreSessionOwner,
}

impl<'plan> Selection<'_, 'plan> {
    fn run(&mut self) -> Result<RegistryEntry<'plan>, ImportCause> {
        let request = self.request;
        let preferred = match request.config().format_selection() {
            FormatSelection::Forced(id) => {
                let entry = request.entry(id).ok_or(ImportCause::UnsupportedFormat)?;
                self.reserve(1)?;
                self.detect(&entry, Some(1))?;
                return match self.evidence[0].outcome() {
                    DetectionOutcome::Match(_) | DetectionOutcome::Inconclusive(_) => Ok(entry),
                    DetectionOutcome::NoMatch => Err(ImportCause::Detection(
                        DetectionFailure::ForcedFormatContradiction { format: id.clone() },
                    )),
                    DetectionOutcome::Fault(_) => Err(ImportCause::Detection(
                        DetectionFailure::ForcedDetectorFault { format: id.clone() },
                    )),
                };
            }
            FormatSelection::Preferred(id) => Some(id),
            FormatSelection::Automatic => None,
        };
        if let Some(id) = preferred
            && let Some(entry) = request.entry(id)
        {
            self.reserve(1)?;
            self.detect(&entry, None)?;
            if self.strongest(0..1).is_some_and(is_confirmation) {
                return Ok(entry);
            }
        }

        let extension_range = self.detect_candidates(preferred, true)?;
        if let Some(strongest) = self.strongest(extension_range.clone())
            && is_confirmation(strongest)
        {
            let mut matches = self.evidence[extension_range.clone()]
                .iter()
                .filter(|evidence| is_match(evidence, strongest));
            let first = matches.next().expect("a strongest outcome exists");
            let count = 1 + matches.count();
            if count == 1 {
                return Ok(self.entry(first.format()));
            }
            return self.ambiguous(extension_range, strongest);
        }

        self.detect_candidates(preferred, false)?;
        self.choose_content_match(preferred)
    }

    fn detect_candidates(
        &mut self,
        preferred: Option<&FormatId>,
        with_matching_extension: bool,
    ) -> Result<Range<usize>, ImportCause> {
        let registry = self.request.snapshot();
        let hint = self.hint;
        let extension = hint.extension();
        let candidates = || {
            registry
                .descriptors()
                .enumerate()
                .filter(|(_, descriptor)| {
                    Some(descriptor.id()) != preferred
                        && matches_extension(extension, descriptor) == with_matching_extension
                })
        };
        let start = self.evidence.len();
        self.reserve(candidates().count())?;
        for (index, _) in candidates() {
            self.detect(&registry.entry_at(index), None)?;
        }
        Ok(start..self.evidence.len())
    }

    fn reserve(&mut self, additional: usize) -> Result<(), ImportCause> {
        if additional == 0 {
            return Ok(());
        }
        self.store
            .with_root_execution(|exec| {
                self.evidence
                    .try_reserve(additional, "detection-evidence", |bytes| {
                        reserve_retained_bytes(exec, ImportDimension::ScratchBytes, bytes)
                    })
            })
            .map_err(scope_cause)
    }

    fn detect(&mut self, entry: &RegistryEntry<'_>, total: Option<u64>) -> Result<(), ImportCause> {
        let outcome = self.store.with_root_execution(|exec| {
            let mut scope = DetectionScope::new(exec, self.terminal);
            let outcome = entry.detect(&self.probe, &self.hint, &mut scope);
            if let Some(abort) = scope.into_terminal_abort() {
                return Err(ImportCause::Scope(abort));
            }
            Ok(outcome)
        })?;
        // Reenter after the detector boundary has settled any caught callback unwind.
        // Admission polls before recording the outcome. Progress polls again before delivery.
        self.store.with_root_execution(|exec| {
            let outcome = outcome.map_err(|_| {
                scope_cause(ScopeAbortCause::DescriptorContract {
                    code: "detection-abort-without-terminal-cause",
                })
            })?;
            self.evidence
                .try_push_reserved(DetectionEvidence::new(entry.format_id().clone(), outcome))
                .map_err(|_| {
                    scope_cause(ScopeAbortCause::DescriptorContract {
                        code: "detection-evidence-slots-not-admitted",
                    })
                })?;
            exec.report_progress(
                ImportProgressPhase::Detect,
                ImportProgressUnit::Candidates,
                self.evidence.len() as u64,
                total,
            )
            .map_err(store_cause)
        })
    }

    fn format_matches_extension(&self, id: &FormatId) -> bool {
        let descriptor = self
            .request
            .snapshot()
            .descriptor(id)
            .expect("detector evidence belongs to the original frozen registry");
        matches_extension(self.hint.extension(), descriptor)
    }

    fn strongest(&self, range: Range<usize>) -> Option<ReadConfidence> {
        self.evidence[range]
            .iter()
            .filter_map(|evidence| match evidence.outcome() {
                DetectionOutcome::Match(confidence) => Some(*confidence),
                _ => None,
            })
            .max()
    }

    fn entry(&self, id: &FormatId) -> RegistryEntry<'plan> {
        self.request
            .entry(id)
            .expect("detector evidence belongs to the original frozen registry")
    }

    fn choose_content_match(
        &mut self,
        preferred: Option<&FormatId>,
    ) -> Result<RegistryEntry<'plan>, ImportCause> {
        let Some(strongest) = self.strongest(0..self.evidence.len()) else {
            return Err(self.no_selection_cause());
        };
        let candidates = || {
            self.evidence
                .iter()
                .filter(|evidence| is_match(evidence, strongest))
        };
        let count = candidates().count();
        let unique_unhinted_allowed = is_confirmation(strongest);
        if count == 1 && unique_unhinted_allowed {
            return Ok(self.entry(candidates().next().expect("one matching detector").format()));
        }
        if let Some(preferred) = preferred
            && let Some(evidence) = candidates().find(|evidence| evidence.format() == preferred)
        {
            return Ok(self.entry(evidence.format()));
        }
        let mut extension_matches =
            candidates().filter(|evidence| self.format_matches_extension(evidence.format()));
        if let Some(evidence) = extension_matches.next() {
            if extension_matches.next().is_none() {
                return Ok(self.entry(evidence.format()));
            }
        } else if !unique_unhinted_allowed {
            return Err(self.no_selection_cause());
        }
        self.ambiguous(0..self.evidence.len(), strongest)
    }

    fn no_selection_cause(&self) -> ImportCause {
        let had_match = self
            .evidence
            .iter()
            .any(|evidence| matches!(evidence.outcome(), DetectionOutcome::Match(_)));
        let had_inconclusive = self
            .evidence
            .iter()
            .any(|evidence| matches!(evidence.outcome(), DetectionOutcome::Inconclusive(_)));
        let had_fault = self
            .evidence
            .iter()
            .any(|evidence| matches!(evidence.outcome(), DetectionOutcome::Fault(_)));
        if !had_match && !had_inconclusive && !had_fault {
            ImportCause::UnsupportedFormat
        } else {
            ImportCause::Detection(DetectionFailure::NoSelection {
                had_match,
                had_inconclusive,
                had_fault,
            })
        }
    }

    fn ambiguous(
        &mut self,
        range: Range<usize>,
        strongest: ReadConfidence,
    ) -> Result<RegistryEntry<'plan>, ImportCause> {
        let eligible = |evidence: &&DetectionEvidence| {
            is_match(evidence, strongest)
                && (is_confirmation(strongest) || self.format_matches_extension(evidence.format()))
        };
        let count = self.evidence[range.clone()].iter().filter(eligible).count();
        let mut format_ids = AccountedVec::new();
        self.store
            .with_root_execution(|exec| {
                format_ids.try_reserve(count, "ambiguous-format-candidates", |bytes| {
                    reserve_retained_bytes(exec, ImportDimension::ScratchBytes, bytes)
                })
            })
            .map_err(scope_cause)?;
        for evidence in self.evidence[range].iter() {
            if is_match(evidence, strongest)
                && (is_confirmation(strongest) || self.format_matches_extension(evidence.format()))
            {
                format_ids
                    .try_push_reserved(evidence.format().clone())
                    .map_err(|_| {
                        scope_cause(ScopeAbortCause::DescriptorContract {
                            code: "ambiguous-format-candidate-slots-not-admitted",
                        })
                    })?;
            }
        }
        format_ids.sort_unstable();
        format_ids.dedup();
        let candidates = self
            .store
            .with_root_execution(|exec| {
                crate::error::DetectionCandidates::try_new(format_ids, exec)
            })
            .map_err(scope_cause)?;
        Err(ImportCause::Detection(DetectionFailure::Ambiguous {
            candidates,
        }))
    }
}

fn is_confirmation(confidence: ReadConfidence) -> bool {
    confidence >= ReadConfidence::Likely
}

fn is_match(evidence: &DetectionEvidence, confidence: ReadConfidence) -> bool {
    matches!(evidence.outcome(), DetectionOutcome::Match(actual) if *actual == confidence)
}

fn matches_extension(extension: Option<&str>, descriptor: &FormatDescriptor) -> bool {
    extension.is_some_and(|extension| {
        descriptor
            .extensions()
            .any(|candidate| candidate.eq_ignore_ascii_case(extension))
    })
}

fn scope_cause(cause: ScopeAbortCause) -> ImportCause {
    ImportCause::Scope(ScopeAbort::new(cause))
}
