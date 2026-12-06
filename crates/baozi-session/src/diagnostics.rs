use std::{collections::BTreeMap, fmt};

use baozi_model::{ExternalCleanupReport, ExternalCleanupSeverity, ExternalCleanupStepReport};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{SessionReceipt, store::sha256_hex};

/// Severity in ascending order for verification thresholds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingSeverity {
    /// An informational observation.
    Info,
    /// A possible delivery issue.
    Warning,
    /// An error requiring attention.
    #[default]
    Error,
}

impl From<baozi_import::Severity> for FindingSeverity {
    fn from(value: baozi_import::Severity) -> Self {
        match value {
            baozi_import::Severity::Info => Self::Info,
            baozi_import::Severity::Warning => Self::Warning,
            baozi_import::Severity::Error => Self::Error,
        }
    }
}

impl From<ExternalCleanupSeverity> for FindingSeverity {
    fn from(value: ExternalCleanupSeverity) -> Self {
        match value {
            ExternalCleanupSeverity::Info => Self::Info,
            ExternalCleanupSeverity::Warning => Self::Warning,
            ExternalCleanupSeverity::Error => Self::Error,
        }
    }
}

/// Returns the highest reported severity among omitted cleanup diagnostics.
///
/// A positive omission count without severity metadata is treated as a warning.
/// A zero count returns `None`, regardless of the reported severity.
pub fn cleanup_omission_severity(
    step: &ExternalCleanupStepReport,
) -> Option<ExternalCleanupSeverity> {
    (step.dropped_diagnostics > 0).then(|| {
        step.max_dropped_severity
            .unwrap_or(ExternalCleanupSeverity::Warning)
    })
}

/// Identity of one body in a physical contact pair.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ContactEndpoint {
    /// Stable node path, node ID, or unplaced mesh identity.
    pub node_path_or_id: String,
    /// Mesh instance ordinal within a stable node path, or the scene instance ID on fallback.
    pub instance_id: Option<u32>,
    /// Zero-based placement within the mesh instance.
    pub placement_index: usize,
}

/// Structured attribution of a finding to the producing data.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiagnosticSubject {
    /// The scene or operation as a whole.
    Scene,
    /// A diagnostic scoped to a recipe's external reference.
    Asset {
        /// Exact logical reference in the recipe.
        logical_ref: String,
        /// Entity or location reported inside this import.
        subject: Box<DiagnosticSubject>,
    },
    /// A named definition or node.
    Node {
        /// Authored name or stable node identity.
        node: String,
    },
    /// A source asset and optional source coordinates.
    Source {
        /// Logical asset path.
        path: Option<String>,
        /// One-based source line, when supplied by the importer.
        line: Option<usize>,
        /// One-based source column.
        column: Option<usize>,
        /// Half-open byte span expressed as `(start, end)`.
        byte_span: Option<(usize, usize)>,
    },
    /// An animation clip or channel.
    Animation {
        /// Stable clip identity in the source scene.
        clip: String,
        /// Zero-based channel within the clip.
        channel: Option<usize>,
    },
    /// A logical mesh.
    Mesh {
        /// Zero-based mesh index.
        mesh: usize,
    },
    /// A model primitive in one logical mesh.
    Primitive {
        /// Zero-based mesh index.
        mesh: usize,
        /// Zero-based primitive index within the mesh.
        primitive: usize,
    },
    /// A scene image.
    Image {
        /// Zero-based image index.
        image_index: usize,
    },
    /// A scene material.
    Material {
        /// Zero-based material index.
        material_index: usize,
    },
    /// Two bodies in canonical endpoint order.
    Contact {
        /// First endpoint in canonical order.
        a: ContactEndpoint,
        /// Second endpoint in canonical order.
        b: ContactEndpoint,
    },
    /// A diagnostic scoped to one external cleanup step in a recipe definition.
    Cleanup {
        /// Exact logical reference in the recipe.
        logical_ref: String,
        /// Authored name of the cleanup definition.
        def_name: String,
        /// Zero-based index of the authored cleanup step.
        step_index: usize,
        /// Entity reported by the step, or the whole step when no entity is known.
        subject: Box<DiagnosticSubject>,
    },
}

/// Collision-free, length-prefixed finding key. Its display fingerprint is abbreviated.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DiagnosticId(Vec<u8>);

impl DiagnosticId {
    /// Builds a key with stable structural framing. Contact keys ignore the classification code.
    pub fn new(code: &str, subject: &DiagnosticSubject, occurrence: usize) -> Self {
        match subject {
            DiagnosticSubject::Contact { a, b } => {
                let mut key = b"\x00".to_vec();
                let (a, b) = if a <= b { (a, b) } else { (b, a) };
                for endpoint in [a, b] {
                    frame(&mut key, endpoint.node_path_or_id.as_bytes());
                    frame(
                        &mut key,
                        endpoint
                            .instance_id
                            .map(u32::to_le_bytes)
                            .as_ref()
                            .map_or(&[][..], |id| id.as_slice()),
                    );
                    frame(&mut key, &(endpoint.placement_index as u64).to_le_bytes());
                }
                Self(key)
            }
            subject => {
                let mut key = b"\x01".to_vec();
                frame(&mut key, code.as_bytes());
                // This closed enum has a tagged, map-free wire representation with stable fields.
                frame(
                    &mut key,
                    &serde_json::to_vec(subject).expect("diagnostic subjects always serialize"),
                );
                frame(&mut key, &(occurrence as u64).to_le_bytes());
                Self(key)
            }
        }
    }

    /// Returns the full key for equality, sorting, and deduplication.
    pub fn canonical_key(&self) -> &[u8] {
        &self.0
    }

    /// Returns the 16-hex fingerprint used to display the finding.
    pub fn fingerprint(&self) -> String {
        sha256_hex(&self.0)[..16].to_owned()
    }
}

impl fmt::Display for DiagnosticId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.fingerprint())
    }
}

fn frame(key: &mut Vec<u8>, bytes: &[u8]) {
    key.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    key.extend_from_slice(bytes);
}

/// A diagnostic entry with its structured identity and optional measurement evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// Abbreviated display fingerprint.
    pub id: String,
    /// Machine-readable diagnostic rule or physical classification.
    pub code: String,
    /// Importance of this finding.
    pub severity: FindingSeverity,
    /// Location in the audited data.
    pub subject: DiagnosticSubject,
    /// Occurrence within otherwise identical non-contact keys.
    pub occurrence: usize,
    /// Human-readable details.
    pub message: String,
    /// Optional measured value.
    #[serde(default, deserialize_with = "optional_metric")]
    pub metric: Option<f64>,
    /// Optional guidance from the producer.
    pub hint: Option<String>,
    /// Measured world-meter witness on the first endpoint, when available.
    #[serde(default, deserialize_with = "optional_witness")]
    pub witness_a: Option<[f64; 3]>,
    /// Measured world-meter witness on the second endpoint, when available.
    #[serde(default, deserialize_with = "optional_witness")]
    pub witness_b: Option<[f64; 3]>,
}

#[derive(Deserialize)]
struct ExactFloat(#[serde(deserialize_with = "crate::revision::deserialize_float")] f64);

fn optional_metric<'de, D: Deserializer<'de>>(de: D) -> Result<Option<f64>, D::Error> {
    Option::<ExactFloat>::deserialize(de).map(|value| value.map(|value| value.0))
}

fn optional_witness<'de, D: Deserializer<'de>>(de: D) -> Result<Option<[f64; 3]>, D::Error> {
    Option::<[ExactFloat; 3]>::deserialize(de).map(|axes| axes.map(|axes| axes.map(|axis| axis.0)))
}

impl Finding {
    /// Computes the full identity used to compare finding sets.
    pub fn diagnostic_id(&self) -> DiagnosticId {
        DiagnosticId::new(&self.code, &self.subject, self.occurrence)
    }
}

/// A failed acceptance check, independent of whether its diagnostic changed from baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateFailure {
    /// Stable reason code.
    pub code: String,
    /// Human-readable details.
    pub message: String,
    /// Fingerprint of the associated finding, when one is available.
    pub finding_id: Option<String>,
    /// Measured witness on the first endpoint, if available.
    #[serde(default, deserialize_with = "optional_witness")]
    pub witness_a: Option<[f64; 3]>,
    /// Measured witness on the second endpoint, if available.
    #[serde(default, deserialize_with = "optional_witness")]
    pub witness_b: Option<[f64; 3]>,
}

impl GateFailure {
    pub(crate) fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            finding_id: None,
            witness_a: None,
            witness_b: None,
        }
    }
}

impl From<&Finding> for GateFailure {
    fn from(value: &Finding) -> Self {
        Self {
            code: value.code.clone(),
            message: value.message.clone(),
            finding_id: Some(value.id.clone()),
            witness_a: value.witness_a,
            witness_b: value.witness_b,
        }
    }
}

/// How much a receipt can establish about the change in findings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaMode {
    /// Both finding sets are complete and share a verified profile and baseline.
    Delta,
    /// At least one relevant finding set is incomplete.
    Partial,
    /// Findings are a full listing because there is no compatible baseline.
    #[default]
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AuditSnapshot {
    pub(crate) profile_key: String,
    #[serde(skip)]
    pub(crate) legacy_profile_key: Option<String>,
    pub(crate) recipe_rev: Option<String>,
    pub(crate) complete: bool,
    pub(crate) findings: Vec<Finding>,
}

impl AuditSnapshot {
    pub(crate) fn list_in(
        &self,
        receipt: &mut SessionReceipt,
        reference: Option<&Self>,
        baseline_rev: Option<&str>,
    ) {
        receipt.audit_profile_key = Some(self.profile_key.clone());
        receipt.audited_recipe_rev.clone_from(&self.recipe_rev);
        receipt.finding_set_complete = self.complete;
        let policy_matches = receipt
            .changed_parts
            .as_ref()
            .is_none_or(|parts| !parts.assets.import_policy_changed);
        let same_profile = reference.filter(|old| {
            policy_matches
                && (old.profile_key == self.profile_key
                    || self.legacy_profile_key.as_ref() == Some(&old.profile_key))
                && old.recipe_rev.as_deref() == baseline_rev
        });
        match same_profile {
            Some(old) if self.complete && old.complete => {
                receipt.delta_mode = DeltaMode::Delta;
                let mut old: BTreeMap<_, _> = old
                    .findings
                    .iter()
                    .map(|finding| (finding.diagnostic_id(), finding))
                    .collect();
                for finding in &self.findings {
                    match old.remove(&finding.diagnostic_id()) {
                        None => receipt.new_findings.push(finding.clone()),
                        Some(previous) if *previous != *finding => {
                            receipt.changed_findings.push(finding.clone());
                        }
                        Some(_) => {}
                    }
                }
                receipt.resolved_count = old.len();
            }
            _ => {
                receipt.delta_mode =
                    if !self.complete || same_profile.is_some_and(|old| !old.complete) {
                        DeltaMode::Partial
                    } else {
                        DeltaMode::Full
                    };
                receipt.new_findings.clone_from(&self.findings);
            }
        }
    }
}

pub(crate) struct Findings {
    complete: bool,
    entries: Vec<Finding>,
    occurrences: BTreeMap<DiagnosticId, usize>,
    gates: Vec<GateFailure>,
}

impl Default for Findings {
    fn default() -> Self {
        Self {
            complete: true,
            entries: Vec::new(),
            occurrences: BTreeMap::new(),
            gates: Vec::new(),
        }
    }
}

impl Findings {
    pub(crate) fn push(
        &mut self,
        code: impl Into<String>,
        severity: FindingSeverity,
        subject: DiagnosticSubject,
        message: impl Into<String>,
    ) -> &mut Finding {
        let code = code.into();
        let stem = DiagnosticId::new(&code, &subject, 0);
        let occurrence = self.occurrences.entry(stem).or_default();
        let id = DiagnosticId::new(&code, &subject, *occurrence).fingerprint();
        self.entries.push(Finding {
            id,
            code,
            severity,
            subject,
            occurrence: *occurrence,
            message: message.into(),
            metric: None,
            hint: None,
            witness_a: None,
            witness_b: None,
        });
        *occurrence += 1;
        self.entries.last_mut().expect("just inserted")
    }

    pub(crate) fn incomplete(&mut self) {
        self.complete = false;
    }

    pub(crate) fn observe_comparison(&mut self, baseline: &mut Self) {
        self.complete &= baseline.complete;
        self.gates.append(&mut baseline.gates);
    }

    pub(crate) fn gate(&mut self, code: &str, message: impl Into<String>) {
        self.gates.push(GateFailure::new(code, message));
    }

    pub(crate) fn producer(&mut self, diagnostic: baozi_import::Diagnostic) {
        self.producer_scoped(diagnostic, None);
    }

    pub(crate) fn producer_scoped(
        &mut self,
        diagnostic: baozi_import::Diagnostic,
        logical_ref: Option<String>,
    ) {
        use baozi_import::DiagnosticSubject as Subject;
        let subject = match diagnostic.subject {
            Some(Subject::Animation { clip, channel }) => DiagnosticSubject::Animation {
                clip: clip.to_string(),
                channel,
            },
            Some(Subject::Node { node }) => DiagnosticSubject::Node {
                node: node.to_string(),
            },
            Some(Subject::Primitive { mesh, primitive }) => {
                DiagnosticSubject::Primitive { mesh, primitive }
            }
            Some(Subject::Image { image_index }) => DiagnosticSubject::Image { image_index },
            _ => diagnostic
                .location
                .map_or(DiagnosticSubject::Scene, |location| {
                    DiagnosticSubject::Source {
                        path: location.path.map(|path| path.to_string()),
                        line: location.line,
                        column: location.column,
                        byte_span: location.byte_span.map(|span| (span.start, span.end)),
                    }
                }),
        };
        let subject = match logical_ref {
            Some(logical_ref) => DiagnosticSubject::Asset {
                logical_ref,
                subject: Box::new(subject),
            },
            None => subject,
        };
        self.push(
            diagnostic.code,
            diagnostic.severity.into(),
            subject,
            diagnostic.message,
        );
    }

    pub(crate) fn truncation(&mut self, truncated: bool, strict: bool, stage: &str) {
        if truncated {
            self.incomplete();
            if strict {
                self.gate(
                    "session.diagnostics_truncated",
                    format!("{stage} diagnostics were truncated"),
                );
            }
        }
    }

    pub(crate) fn cleanup(&mut self, report: &ExternalCleanupReport, strict: bool) {
        for step in &report.steps {
            let scope = |subject| DiagnosticSubject::Cleanup {
                logical_ref: report.logical_ref.clone(),
                def_name: report.def_name.clone(),
                step_index: step.step_index,
                subject: Box::new(subject),
            };
            if let Some(severity) = cleanup_omission_severity(step) {
                self.truncation(true, strict, "cleanup");
                self.push(
                    "session.cleanup_diagnostic_omitted",
                    severity.into(),
                    scope(DiagnosticSubject::Scene),
                    format!(
                        "Cleanup step {} ({}) omitted {} diagnostics",
                        step.step_index, step.step_name, step.dropped_diagnostics,
                    ),
                );
            }
            for diagnostic in &step.diagnostics {
                let subject = match (diagnostic.source_mesh, diagnostic.source_primitive) {
                    (Some(mesh), Some(primitive)) => DiagnosticSubject::Primitive {
                        mesh: mesh as usize,
                        primitive: primitive as usize,
                    },
                    (Some(mesh), None) => DiagnosticSubject::Mesh {
                        mesh: mesh as usize,
                    },
                    (None, _) => DiagnosticSubject::Scene,
                };
                self.push(
                    diagnostic.code.as_str(),
                    diagnostic.severity.into(),
                    scope(subject),
                    diagnostic.message.as_str(),
                );
            }
        }
    }

    pub(crate) fn host(&mut self, diagnostics: crate::HostDiagnostics, strict: bool, stage: &str) {
        self.truncation(diagnostics.diagnostics_truncated, strict, stage);
        if let Some(severity) = diagnostics.max_dropped_diagnostic_severity {
            self.incomplete();
            self.push(
                "session.host_diagnostic_omitted",
                severity.into(),
                DiagnosticSubject::Scene,
                format!("A {stage} diagnostic at this severity was omitted by the producer"),
            );
        }
        for diagnostic in diagnostics.diagnostics {
            self.producer(diagnostic);
        }
    }

    pub(crate) fn finish(
        mut self,
        profile_key: String,
        legacy_profile_key: Option<String>,
        recipe_rev: Option<String>,
        fail_on: FindingSeverity,
    ) -> (AuditSnapshot, Vec<GateFailure>) {
        self.gates.extend(
            self.entries
                .iter()
                .filter(|finding| finding.severity >= fail_on)
                .map(GateFailure::from),
        );
        (
            AuditSnapshot {
                profile_key,
                legacy_profile_key,
                recipe_rev,
                complete: self.complete,
                findings: self.entries,
            },
            self.gates,
        )
    }
}
