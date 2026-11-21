//! Confirmed hints followed by content fallback over actual detector outcomes.

use std::cell::RefCell;
use std::ops::Range;

use crate::config::FormatSelection;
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
    data: &mut ImportSessionData<'plan>,
    bytes: &[u8],
    store: &mut ImportStoreSessionOwner,
) -> Result<DetectedEntry<'plan>, ImportCause> {
    let probe_len = usize::try_from(request.config().detection_options().max_probe_bytes())
        .unwrap_or(usize::MAX)
        .min(bytes.len());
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

pub(super) struct DetectedEntry<'plan> {
    pub entry: RegistryEntry<'plan>,
    pub observation: usize,
}

struct CohortMatch<'plan> {
    selected: DetectedEntry<'plan>,
    confidence: ReadConfidence,
    count: usize,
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
    fn run(&mut self) -> Result<DetectedEntry<'plan>, ImportCause> {
        let request = self.request;
        let preferred = match request.config().format_selection() {
            FormatSelection::Forced(id) => {
                let entry = request.entry(id).ok_or(ImportCause::UnsupportedFormat)?;
                self.reserve(1)?;
                let observation = self.detect(&entry, Some(1))?;
                return match self.evidence[observation].outcome() {
                    DetectionOutcome::Match(_) | DetectionOutcome::Inconclusive(_) => {
                        Ok(DetectedEntry { entry, observation })
                    }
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
        let (preferred_index, preferred_match) =
            if let Some(entry) = preferred.and_then(|id| request.entry(id)) {
                self.reserve(1)?;
                let observation = self.detect(&entry, None)?;
                let index = entry.index();
                let selected = match self.evidence[observation].outcome() {
                    DetectionOutcome::Match(confidence) if is_confirmation(*confidence) => {
                        return Ok(DetectedEntry { entry, observation });
                    }
                    DetectionOutcome::Match(_) => Some(DetectedEntry { entry, observation }),
                    _ => None,
                };
                (Some(index), selected)
            } else {
                (None, None)
            };

        let registry = request.snapshot();
        let extension_candidates = registry
            .extension_candidates(self.hint.extension())
            .filter(|&index| Some(index) != preferred_index);
        let extension_count = extension_candidates.clone().count();
        let extension_start = self.evidence.len();
        let extension_match =
            self.detect_candidates(extension_candidates.clone(), extension_count)?;
        let extension_range = extension_start..self.evidence.len();
        let extension_match = match extension_match {
            Some(best) if is_confirmation(best.confidence) => {
                return self.resolve_cohort(best, extension_range);
            }
            other => other,
        };

        let content_start = self.evidence.len();
        let mut detected_extensions = extension_candidates.peekable();
        let content_candidates = (0..registry.len()).filter(|&index| {
            Some(index) != preferred_index && detected_extensions.next_if_eq(&index).is_none()
        });
        let content_count =
            registry.len() - extension_count - usize::from(preferred_index.is_some());
        if let Some(best) = self.detect_candidates(content_candidates, content_count)?
            && is_confirmation(best.confidence)
        {
            return self.resolve_cohort(best, content_start..self.evidence.len());
        }

        // The hints that did not confirm and any remaining content matches are all Maybe.
        if let Some(preferred) = preferred_match {
            return Ok(preferred);
        }
        if let Some(best) = extension_match {
            return self.resolve_cohort(best, extension_range);
        }
        Err(self.no_selection_cause())
    }

    fn detect_candidates(
        &mut self,
        candidates: impl Iterator<Item = usize>,
        count: usize,
    ) -> Result<Option<CohortMatch<'plan>>, ImportCause> {
        let registry = self.request.snapshot();
        let mut best: Option<CohortMatch<'plan>> = None;
        self.reserve(count)?;
        for index in candidates {
            let entry = registry.entry_at(index);
            let observation = self.detect(&entry, None)?;
            let DetectionOutcome::Match(confidence) = *self.evidence[observation].outcome() else {
                continue;
            };
            match &mut best {
                Some(best) if best.confidence > confidence => {}
                Some(best) if best.confidence == confidence => best.count += 1,
                _ => {
                    best = Some(CohortMatch {
                        selected: DetectedEntry { entry, observation },
                        confidence,
                        count: 1,
                    });
                }
            }
        }
        Ok(best)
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

    fn detect(
        &mut self,
        entry: &RegistryEntry<'_>,
        total: Option<u64>,
    ) -> Result<usize, ImportCause> {
        let observation = self.evidence.len();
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
        })?;
        Ok(observation)
    }

    fn resolve_cohort(
        &mut self,
        best: CohortMatch<'plan>,
        range: Range<usize>,
    ) -> Result<DetectedEntry<'plan>, ImportCause> {
        if best.count > 1 {
            self.ambiguous(range, best.confidence, best.count)
        } else {
            Ok(best.selected)
        }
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
        count: usize,
    ) -> Result<DetectedEntry<'plan>, ImportCause> {
        let eligible = |evidence: &&DetectionEvidence| is_match(evidence, strongest);
        let mut format_ids = AccountedVec::new();
        self.store
            .with_root_execution(|exec| {
                format_ids.try_reserve(count, "ambiguous-format-candidates", |bytes| {
                    reserve_retained_bytes(exec, ImportDimension::ScratchBytes, bytes)
                })
            })
            .map_err(scope_cause)?;
        for evidence in self.evidence[range].iter().filter(eligible) {
            format_ids
                .try_push_reserved(evidence.format().clone())
                .map_err(|_| {
                    scope_cause(ScopeAbortCause::DescriptorContract {
                        code: "ambiguous-format-candidate-slots-not-admitted",
                    })
                })?;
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

fn scope_cause(cause: ScopeAbortCause) -> ImportCause {
    ImportCause::Scope(ScopeAbort::new(cause))
}
