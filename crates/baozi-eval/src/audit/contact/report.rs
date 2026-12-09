use std::fmt;

use baozi_core::{MeshId, MeshInstanceId, NodeId};

use super::{ColliderProxySealsCavity, control::BudgetLimit};

/// Physical result of a two-body query, ordered from least to most severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum ContactClassification {
    /// No surface within the near-gap threshold and no detected material overlap.
    #[default]
    Disjoint,
    /// Surfaces are within contact tolerance with no proven material overlap.
    Contact,
    /// Surfaces are separated by more than contact tolerance but within the near-gap threshold.
    NearGap,
    /// The audit could not prove the pair clean.
    Unknown,
    /// Surfaces cross or the bodies occupy some of the same solid material.
    Intersecting,
}

/// Why a physical result could not be certified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ContactUnknownReason {
    /// A work or memory limit prevented the query from completing.
    BudgetExceeded,
    /// The current surface is degenerate or is not closed where occupancy must be tested.
    DegenerateGeometry,
    /// A numerical predicate, witness, or parity query could not be resolved.
    NumericIndeterminate,
    /// Some source geometry cannot be represented by supported surface triangles.
    UnsupportedPrimitive,
}

/// One mesh occurrence, including every primitive of the same placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContactBody {
    /// Source mesh definition.
    pub mesh: MeshId,
    /// Source instance, or `None` for the mesh-local fallback.
    pub instance: Option<MeshInstanceId>,
    /// Owning leaf node, if the body is placed.
    pub node: Option<NodeId>,
    /// Index within the placement list, or zero for an unbatched or unplaced mesh.
    pub placement_index: usize,
    /// Whether active skin influences or morph weights were detected during extraction.
    pub deformed: bool,
}

/// Stable source attribution for a triangle of a visible body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContactTriangleRef {
    /// Zero-based visible body index, in instance and placement order.
    pub body_index: usize,
    /// Primitive index in the source mesh.
    pub primitive_index: usize,
    /// Source face index before triangulation.
    pub source_face: usize,
    /// Zero-based fan triangle within a polygon, or zero for a triangle face.
    pub subtriangle: usize,
}

impl ContactTriangleRef {
    /// Forms a triangle attribution key in source order.
    pub const fn new(
        body_index: usize,
        primitive_index: usize,
        source_face: usize,
        subtriangle: usize,
    ) -> Self {
        Self {
            body_index,
            primitive_index,
            source_face,
            subtriangle,
        }
    }
}

/// Witnesses and classification for one unordered pair of visible bodies.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ContactPairReport {
    /// Index of the first body in [`ContactAuditReport::bodies`].
    pub body_a: usize,
    /// Index of the second body in [`ContactAuditReport::bodies`].
    pub body_b: usize,
    /// Display label of the first body, when retained within the report budget.
    pub label_a: Option<String>,
    /// Display label of the second body, when retained within the report budget.
    pub label_b: Option<String>,
    /// Physical result, independently of a mating exemption.
    pub classification: ContactClassification,
    /// Minimum surface distance in meters when measured within the search radius.
    pub min_surface_distance_m: Option<f64>,
    /// Distance from an interior witness to the enclosing surface, in meters.
    pub containment_clearance_m: Option<f64>,
    /// World-meter witness on A (or a point of A inside B in a containment query).
    pub witness_a: Option<[f64; 3]>,
    /// World-meter witness on B (or a point of B inside A in a containment query).
    pub witness_b: Option<[f64; 3]>,
    /// Whether all relevant witnesses are within a declared mating footprint and gap band.
    pub exempted_mating: bool,
    /// Whether an explicit collision filter exempted this pair from physical classification.
    pub exempted_filter: bool,
    /// Reason for an [`Unknown`](ContactClassification::Unknown) result.
    pub unknown_reason: Option<ContactUnknownReason>,
    /// Estimated absolute roundoff bound for the reported distance and witnesses, in meters.
    pub error_bound_m: f64,
}

impl ContactPairReport {
    pub(super) fn new(body_a: usize, body_b: usize) -> Self {
        Self {
            body_a,
            body_b,
            label_a: None,
            label_b: None,
            classification: ContactClassification::Disjoint,
            min_surface_distance_m: None,
            containment_clearance_m: None,
            witness_a: None,
            witness_b: None,
            exempted_mating: false,
            exempted_filter: false,
            unknown_reason: None,
            error_bound_m: 0.0,
        }
    }

    pub(super) fn unknown(&mut self, reason: ContactUnknownReason) {
        if self.classification != ContactClassification::Intersecting {
            self.classification = ContactClassification::Unknown;
            self.unknown_reason = Some(reason);
        }
    }
}

/// Counts for all unordered visible body pairs, before report truncation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContactStatusCounts {
    /// Proven intersections.
    pub intersecting: u64,
    /// Unresolved pairs, including those not reached within budget.
    pub unknown: u64,
    /// Near gaps, including exempted mating gaps.
    pub near_gap: u64,
    /// Surface contacts, including exempted mating contacts.
    pub contact: u64,
    /// Pairs proven disjoint at the configured thresholds.
    pub disjoint: u64,
}

impl ContactStatusCounts {
    pub(super) fn record(&mut self, classification: ContactClassification) {
        *match classification {
            ContactClassification::Intersecting => &mut self.intersecting,
            ContactClassification::Unknown => &mut self.unknown,
            ContactClassification::NearGap => &mut self.near_gap,
            ContactClassification::Contact => &mut self.contact,
            ContactClassification::Disjoint => &mut self.disjoint,
        } += 1;
    }
}

/// Aggregated diagnostics for mating declarations and matching.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContactDiagnostics {
    /// Invalid or unmappable explicit or metadata mating declarations.
    pub invalid_mating_exemptions: usize,
    /// Physically eligible pairs for which active deformation prevents mating exemptions.
    pub deformed_mating_pairs: usize,
    /// Metadata declarations with evaluated leaf pairs and no successful mating exemption.
    pub stale_mating_relations: usize,
    /// Whether a work or memory limit interrupted mating preparation or matching.
    pub mating_budget_exceeded: bool,
}

/// A bounded contact report with counts independent of retained examples.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ContactAuditReport {
    /// Total visible body count, including bodies not extracted within budget.
    pub body_count: usize,
    /// Body identities in stable source order, including identities used by retained examples
    /// of omitted pairs. May be a prefix of all visible bodies.
    pub bodies: Vec<ContactBody>,
    /// Retained pairs, sorted by decreasing severity and then increasing body IDs.
    pub pairs: Vec<ContactPairReport>,
    /// Counts for all unordered pairs, independent of how many details were retained.
    pub status_counts: ContactStatusCounts,
    /// Body pairs excluded by authored collision filters, outside the physical status counts.
    pub filtered_pairs: u64,
    /// Indices into [`Self::bodies`] proven isolated from other visible bodies or rigid links.
    /// All sub-hulls of a link share its isolation result. Near gaps connect linked bodies.
    /// A sole body or rigid link and groups with unresolved pairs are excluded.
    pub floating_body_indices: Vec<usize>,
    /// Number of proven floating bodies, independent of the pair-example limit.
    pub floating_bodies_total: usize,
    /// Whether physical ambiguity or a work limit left isolation classification incomplete.
    pub floating_incomplete: bool,
    /// Physically near-gap pairs not covered by a mating exemption.
    pub non_exempted_near_gaps: u64,
    /// Pairs marked unknown because body, work, or memory limits prevented evaluation.
    pub unexamined_pairs: u64,
    /// Number of broad-phase candidates admitted to the narrow phase.
    pub candidate_pairs: usize,
    /// Number of charged triangle-pair and point/ray-to-triangle tests.
    pub triangle_checks: usize,
    /// Whether a limit or ambiguity left any physical contact work unresolved.
    pub incomplete: bool,
    /// Whether a limit prevented physical contact work from completing.
    pub budget_incomplete: bool,
    /// Reasons that mating declarations could not be applied.
    pub diagnostics: ContactDiagnostics,
    /// One confirmed proxy-only intersection, when the structural comparison could prove it.
    /// Independent of the pair-example limit. The physical intersection still counts.
    pub collider_proxy_seals_cavity: Option<ColliderProxySealsCavity>,
    pub(super) body_labels: Vec<String>,
}

impl ContactAuditReport {
    /// Returns the display labels of a pair in A and B order, when retained.
    pub fn pair_labels(&self, pair: &ContactPairReport) -> [Option<&str>; 2] {
        [pair.body_a, pair.body_b].map(|index| self.body_label(index))
    }

    /// Returns the occurrence label within the selected contact bodies in source order.
    ///
    /// `None` means the identity or its label could not be retained within the audit limits.
    pub fn body_label(&self, body_index: usize) -> Option<&str> {
        self.body_labels
            .get(body_index)
            .filter(|label| !label.is_empty())
            .map(String::as_str)
    }
}

/// Contact report plus source attribution, independent of the pair report limit.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ContactAnalysis {
    /// Physical results and budget diagnostics.
    pub report: ContactAuditReport,
    pub(super) body_marks: Vec<BodyMark>,
    pub(super) triangles: Vec<ContactTriangleMark>,
    pub(super) extraction_incomplete: bool,
    pub(super) budget_limit: Option<BudgetLimit>,
}

pub(super) type ContactTriangleMark = (ContactTriangleRef, ContactClassification);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct BodyMark {
    visual: ContactClassification,
    pub(super) connected: bool,
    pub(super) has_unknown: bool,
}

impl ContactAnalysis {
    pub(in crate::audit) fn incomplete_details(&self) -> impl fmt::Display + '_ {
        fmt::from_fn(|out| {
            let report = &self.report;
            if let Some(limit) = self.budget_limit {
                write!(out, "exceeded {limit}; ")?;
            }
            write!(
                out,
                "{} unknown pairs, {} unexamined pairs, {} candidate pairs, {} triangle checks",
                report.status_counts.unknown,
                report.unexamined_pairs,
                report.candidate_pairs,
                report.triangle_checks,
            )
        })
    }

    /// Returns visualization severity for a whole body, including containment and unknown work.
    pub fn body_classification(&self, body_index: usize) -> ContactClassification {
        let mark = self
            .body_marks
            .get(body_index)
            .map_or_else(Default::default, |mark| mark.visual);
        if self.extraction_incomplete {
            mark.max(ContactClassification::Unknown)
        } else {
            mark
        }
    }

    /// Returns visualization severity for a source triangle.
    ///
    /// Exempted near gaps are shown as contact without altering the physical pair report.
    pub fn triangle_classification(&self, triangle: ContactTriangleRef) -> ContactClassification {
        self.triangle_mark(triangle)
            .unwrap_or_default()
            .max(self.body_classification(triangle.body_index))
    }

    pub(crate) fn triangle_mark(
        &self,
        triangle: ContactTriangleRef,
    ) -> Option<ContactClassification> {
        self.triangles
            .binary_search_by_key(&triangle, |&(key, _)| key)
            .ok()
            .map(|index| self.triangles[index].1)
    }

    pub(crate) fn extracted_body(&self, body_index: usize) -> bool {
        body_index < self.body_marks.len()
    }

    pub(crate) fn bytes(&self) -> Option<usize> {
        self.report
            .bodies
            .capacity()
            .checked_mul(size_of::<ContactBody>())?
            .checked_add(
                self.report
                    .pairs
                    .capacity()
                    .checked_mul(size_of::<ContactPairReport>())?,
            )?
            .checked_add(self.report.pairs.iter().try_fold(0_usize, |bytes, pair| {
                bytes
                    .checked_add(pair.label_a.as_ref().map_or(0, String::capacity))?
                    .checked_add(pair.label_b.as_ref().map_or(0, String::capacity))
            })?)?
            .checked_add(
                self.body_marks
                    .capacity()
                    .checked_mul(size_of::<BodyMark>())?,
            )?
            .checked_add(
                self.report
                    .floating_body_indices
                    .capacity()
                    .checked_mul(size_of::<usize>())?,
            )?
            .checked_add(
                self.report
                    .body_labels
                    .capacity()
                    .checked_mul(size_of::<String>())?,
            )?
            .checked_add(
                self.report
                    .body_labels
                    .iter()
                    .try_fold(0_usize, |bytes, label| bytes.checked_add(label.capacity()))?,
            )?
            .checked_add(
                self.triangles
                    .capacity()
                    .checked_mul(size_of::<ContactTriangleMark>())?,
            )
    }

    pub(super) fn mark_body(&mut self, body: usize, mark: ContactClassification) {
        let visual = &mut self.body_marks[body].visual;
        *visual = (*visual).max(mark);
    }

    pub(super) fn record_pair(&mut self, pair: &ContactPairReport, links: [Option<NodeId>; 2]) {
        use ContactClassification::{Contact, Intersecting, NearGap, Unknown};
        let indices = [pair.body_a, pair.body_b];
        match pair.classification {
            Contact | Intersecting | NearGap => {
                for (index, link) in indices.into_iter().zip(links) {
                    self.body_marks[index].connected |=
                        pair.classification != NearGap || link.is_some();
                }
            }
            Unknown => {
                for index in indices {
                    self.body_marks[index].has_unknown = true;
                    self.mark_body(index, Unknown);
                }
                self.report.incomplete = true;
            }
            _ => {}
        }
    }

    pub(super) fn mark_triangle(&mut self, index: usize, mark: ContactClassification) {
        self.triangles[index].1 = self.triangles[index].1.max(mark);
    }
}
