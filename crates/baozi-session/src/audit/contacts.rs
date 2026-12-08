use std::collections::BTreeMap;

use baozi_core::{NodeId, Scene};
use baozi_eval::audit::{
    ContactAnalysis, ContactAuditConfig, ContactAuditReport, ContactBody, ContactClassification,
    ContactPairReport, analyze_pose_contacts, analyze_scene_contacts,
};

use crate::diagnostics::Findings;
use crate::error::eval_error;
use crate::{ContactEndpoint, DiagnosticSubject, FindingSeverity, SessionError};

use super::{ContactConfig, Evaluation, PreparedScene};

impl Evaluation<'_, '_> {
    pub(crate) fn contact_config(
        &self,
        prepared: &PreparedScene,
        settings: &ContactConfig,
    ) -> ContactAuditConfig {
        let mut config = ContactAuditConfig::from(settings);
        config.mating_exemptions.clone_from(&prepared.build.mating);
        // Authored mating data is supplied through the remapped declarations above.
        config.read_scene_metadata_exemptions = config.mating_exemptions.is_empty();
        config.max_memory_bytes = config
            .max_memory_bytes
            .min(self.budget.model.max_memory_bytes);
        config.max_triangle_checks = config
            .max_triangle_checks
            .min(baozi_model::ModelLedger::new(&self.budget.model).max_work_steps());
        config.max_bodies = config.max_bodies.min(self.budget.model.max_instances);
        config
    }

    pub(crate) fn analyze_contacts(
        &self,
        prepared: &PreparedScene,
        settings: &ContactConfig,
    ) -> Result<ContactAnalysis, SessionError> {
        let config = self.contact_config(prepared, settings);
        let scene = &prepared.build.scene;
        let cancel = Some(&self.control.cancellation);
        match prepared.pose.as_ref() {
            Some(pose) => analyze_pose_contacts(scene, pose, &config, cancel),
            None => analyze_scene_contacts(scene, &config, cancel),
        }
        .map_err(eval_error)
    }

    pub(crate) fn audit_contacts(
        &self,
        prepared: &mut PreparedScene,
        settings: &ContactConfig,
    ) -> Result<(), SessionError> {
        let analysis = self.analyze_contacts(prepared, settings)?;
        record(
            &mut prepared.build.findings,
            &prepared.build.scene,
            &analysis.report,
            settings,
        );
        prepared.contacts = Some(analysis);
        Ok(())
    }
}

fn record(
    findings: &mut Findings,
    scene: &Scene,
    report: &ContactAuditReport,
    config: &ContactConfig,
) {
    use ContactClassification::{Contact, Disjoint, Intersecting, NearGap, Unknown};
    let mut endpoints = None;
    let mut reported_pairs = 0;
    let mut reported_intersections = 0;
    let mut reported_unknown = 0;
    let mut reported_warn_gaps = 0;
    for pair in &report.pairs {
        let (code, severity) = match pair.classification {
            Disjoint => continue,
            Contact => ("contact.touching", FindingSeverity::Info),
            NearGap => {
                if config.warn_on_near_gap && !pair.exempted_mating {
                    reported_warn_gaps += 1;
                    ("contact.near_gap", FindingSeverity::Warning)
                } else {
                    ("contact.near_gap", FindingSeverity::Info)
                }
            }
            Intersecting => {
                reported_intersections += 1;
                ("contact.intersecting", FindingSeverity::Error)
            }
            Unknown => {
                reported_unknown += 1;
                let severity = if config.fail_on_unknown {
                    FindingSeverity::Error
                } else {
                    FindingSeverity::Warning
                };
                ("contact.unknown", severity)
            }
        };
        reported_pairs += 1;
        let keys = endpoints.get_or_insert_with(|| ContactKeys::new(scene));
        record_pair(findings, report, keys, pair, code, severity);
    }
    let counts = report.status_counts;
    let all_relevant = counts.intersecting + counts.unknown + counts.near_gap + counts.contact;
    if reported_pairs < all_relevant {
        findings.incomplete();
        if counts.intersecting > reported_intersections {
            findings.gate(
                "contact.intersecting",
                format!("{} total body pairs intersect", counts.intersecting),
            );
        }
        if config.fail_on_unknown && counts.unknown > reported_unknown {
            findings.gate(
                "contact.unknown",
                format!("{} total body pairs remain unknown", counts.unknown),
            );
        }
        // Retained examples can omit a severity that is still present in the full counts.
        if !config.fail_on_unknown && counts.unknown > reported_unknown {
            findings.push(
                "contact.unknown_summary",
                FindingSeverity::Warning,
                DiagnosticSubject::Scene,
                format!("{} total body pairs remain unknown", counts.unknown),
            );
        }
        if config.warn_on_near_gap && report.non_exempted_near_gaps > reported_warn_gaps {
            findings.push(
                "contact.near_gap_summary",
                FindingSeverity::Warning,
                DiagnosticSubject::Scene,
                format!(
                    "{} total near-gap body pairs",
                    report.non_exempted_near_gaps
                ),
            );
        }
        findings.push(
            "contact.pairs_omitted",
            FindingSeverity::Info,
            DiagnosticSubject::Scene,
            format!(
                "{} detailed contact findings were omitted",
                all_relevant - reported_pairs
            ),
        );
    }
    if report.budget_incomplete
        || report.diagnostics.mating_budget_exceeded
        || report.unexamined_pairs > 0
    {
        findings.incomplete();
        findings.gate("contact.budget_incomplete", format!("Contact analysis exhausted a resource budget ({} unexamined pairs, mating budget exceeded: {})", report.unexamined_pairs, report.diagnostics.mating_budget_exceeded));
    }
}

fn record_pair(
    findings: &mut Findings,
    report: &ContactAuditReport,
    keys: &ContactKeys<'_>,
    pair: &ContactPairReport,
    code: &str,
    severity: FindingSeverity,
) {
    let Some(body_a) = report.bodies.get(pair.body_a) else {
        findings.incomplete();
        return;
    };
    let Some(body_b) = report.bodies.get(pair.body_b) else {
        findings.incomplete();
        return;
    };
    let (a, stable_a) = keys.endpoint(body_a);
    let (b, stable_b) = keys.endpoint(body_b);
    if !stable_a || !stable_b {
        findings.incomplete();
    }
    let (a, b, witness_a, witness_b) = if a <= b {
        (a, b, pair.witness_a, pair.witness_b)
    } else {
        (b, a, pair.witness_b, pair.witness_a)
    };
    let message = match pair.unknown_reason {
        Some(reason) => format!("{:?} ({reason:?})", pair.classification),
        None if pair.exempted_mating => format!(
            "{:?} within a declared mating exemption",
            pair.classification
        ),
        None => format!("{:?}", pair.classification),
    };
    let finding = findings.push(code, severity, DiagnosticSubject::Contact { a, b }, message);
    finding.metric = pair
        .min_surface_distance_m
        .or(pair.containment_clearance_m)
        .filter(|value| value.is_finite());
    finding.witness_a = witness_a.filter(|point| point.iter().all(|axis| axis.is_finite()));
    finding.witness_b = witness_b.filter(|point| point.iter().all(|axis| axis.is_finite()));
}

struct ContactKeys<'a> {
    scene: &'a Scene,
    parents: Vec<Option<NodeId>>,
    name_counts: BTreeMap<&'a str, usize>,
    instance_ordinals: Vec<u32>,
}

impl<'a> ContactKeys<'a> {
    fn new(scene: &'a Scene) -> Self {
        let mut parents = vec![None; scene.nodes.len()];
        let mut name_counts = BTreeMap::new();
        for (id, node) in scene.nodes_iter() {
            if let Some(name) = &node.name {
                *name_counts.entry(name.as_str()).or_default() += 1;
            }
            for child in &node.children {
                parents[child.index()] = Some(id);
            }
        }
        let mut counts = vec![0; scene.nodes.len()];
        let instance_ordinals = scene
            .mesh_instances_iter()
            .map(|(_, instance)| {
                let count = &mut counts[instance.node.index()];
                let ordinal = *count;
                *count += 1;
                ordinal
            })
            .collect();
        Self {
            scene,
            parents,
            name_counts,
            instance_ordinals,
        }
    }

    fn path(&self, node: NodeId) -> Option<String> {
        let name = self.scene[node]
            .name
            .as_deref()
            .filter(|name| !name.is_empty())?;
        // Authored placement names are unique. Ambiguous imported names and unnamed
        // endpoints cannot establish correspondence with an earlier revision.
        if self.name_counts.get(name) != Some(&1) {
            return None;
        }
        let mut names = Vec::new();
        let mut cursor = Some(node);
        while let Some(id) = cursor {
            if let Some(name) = &self.scene[id].name {
                names.push(name);
            }
            cursor = self.parents[id.index()];
        }
        let mut path = String::new();
        for name in names.into_iter().rev() {
            path.push('/');
            path.push_str(&name.replace('~', "~0").replace('/', "~1"));
        }
        Some(path)
    }

    fn endpoint(&self, body: &ContactBody) -> (ContactEndpoint, bool) {
        let path = body.node.and_then(|node| self.path(node));
        let stable = path.is_some();
        let instance_id = body.instance.map(|id| {
            if stable {
                self.instance_ordinals[id.index()]
            } else {
                id.0
            }
        });
        let node_path_or_id = path.unwrap_or_else(|| self.fallback(body));
        (
            ContactEndpoint {
                node_path_or_id,
                instance_id,
                placement_index: body.placement_index,
            },
            stable,
        )
    }

    fn fallback(&self, body: &ContactBody) -> String {
        let id = body.node.map_or_else(
            || format!("mesh:{}", body.mesh),
            |node| format!("node:{node}"),
        );
        let name = std::iter::successors(body.node, |node| self.parents[node.index()])
            .filter_map(|node| self.scene[node].name.as_deref())
            .chain(self.scene[body.mesh].name.as_deref())
            .find(|name| !name.is_empty());
        match name {
            Some(name) => format!("{} ({id})", &name[..name.floor_char_boundary(128)]),
            None => id,
        }
    }
}
