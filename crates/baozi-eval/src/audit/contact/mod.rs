use std::cmp::Reverse;

use baozi_core::{AuthoredTransform, CancellationToken, Mat4, NodeId, Scene};

use crate::{EvalError, SceneEvaluator, ScenePose, WidePose, check_cancelled};

use super::{AuditReport, AuditSeverity};

mod bvh;
mod classify;
mod control;
mod distance;
mod extract;
mod math;
mod mating;
mod occupancy;
mod predicates;
mod report;
mod shells;
mod tri_tri;

pub use mating::ContactMatingExemption;
pub use report::{
    ContactAnalysis, ContactAuditReport, ContactBody, ContactClassification, ContactDiagnostics,
    ContactPairReport, ContactStatusCounts, ContactTriangleRef, ContactUnknownReason,
};

use control::{Stop, Work, WorkResult};

/// Limits and physical thresholds for contact and clearance analysis.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ContactAuditConfig {
    /// Includes contact findings in the normal scene audit. Disabled by default.
    pub enabled: bool,
    /// Maximum surface distance counted as contact. Defaults to 0.1 mm.
    pub contact_tolerance_meters: f64,
    /// Maximum surface distance counted as a near gap. Defaults to 5 mm.
    pub near_gap_threshold_meters: f64,
    /// Raises non-exempted near-gap findings from info to warnings.
    pub warn_on_near_gap: bool,
    /// Raises unknown findings from warnings to errors. Enabled by default.
    pub fail_on_unknown: bool,
    /// Maximum visible occurrences to extract. Defaults to 4,096.
    pub max_bodies: usize,
    /// Maximum broad-phase candidates to examine. Defaults to 65,536.
    pub max_candidate_pairs: usize,
    /// Maximum triangle, ray-to-triangle, and point-to-triangle tests. Defaults to 5 million.
    pub max_triangle_checks: usize,
    /// Maximum pair examples retained, independent of the full counts. Defaults to 256.
    pub max_reported_pairs: usize,
    /// Maximum analysis-owned heap memory, including output and temporary work. Defaults to 64 MiB.
    pub max_memory_bytes: usize,
    /// Explicit mating exemptions supplied by the caller.
    pub mating_exemptions: Vec<ContactMatingExemption>,
    /// Reads `baozi_mating_relations_v1` from scene metadata and glTF `extras`. Enabled by default.
    pub read_scene_metadata_exemptions: bool,
}

impl Default for ContactAuditConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            contact_tolerance_meters: 1e-4,
            near_gap_threshold_meters: 5e-3,
            warn_on_near_gap: false,
            fail_on_unknown: true,
            max_bodies: 4096,
            max_candidate_pairs: 65_536,
            max_triangle_checks: 5_000_000,
            max_reported_pairs: 256,
            max_memory_bytes: 64 * 1024 * 1024,
            mating_exemptions: Vec::new(),
            read_scene_metadata_exemptions: true,
        }
    }
}

/// Analyzes contacts at the authored rest pose, irrespective of the audit opt-in flag.
///
/// Returns an error for cancellation, invalid thresholds, or incompatible scene data. The report
/// records budget exhaustion as incomplete analysis.
pub fn analyze_scene_contacts(
    scene: &Scene,
    config: &ContactAuditConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<ContactAnalysis, EvalError> {
    analyze(scene, None, None, config, cancellation)
}

/// Analyzes contacts at the supplied sample, irrespective of the audit opt-in flag.
///
/// Uses sampled visibility, morphs, transforms and skinning. Failure and budget behavior follow
/// [`analyze_scene_contacts`]. The sample must have been evaluated from this scene.
pub fn analyze_pose_contacts(
    scene: &Scene,
    pose: &ScenePose,
    config: &ContactAuditConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<ContactAnalysis, EvalError> {
    analyze(scene, Some(pose), None, config, cancellation)
}

fn analyze(
    scene: &Scene,
    pose: Option<&ScenePose>,
    wide: Option<&WidePose<'_>>,
    config: &ContactAuditConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<ContactAnalysis, EvalError> {
    check_cancelled(cancellation)?;
    let units = validate(scene, config)?;
    if let Some(pose) = pose {
        pose.check_scene_match(scene)?;
    }
    let mut work = Work::new(
        config.max_memory_bytes,
        config.max_triangle_checks,
        cancellation,
    );
    let mut analysis = count_bodies(scene, pose, &mut work).map_err(Stop::into_eval)?;
    if analysis.report.body_count == 0 {
        check_cancelled(cancellation)?;
        return Ok(analysis);
    }
    let mut rest = ScenePose::default();
    let posed = if pose.is_none() {
        rest_bytes(scene, &mut work)
            .map_err(Stop::into_eval)
            .and_then(|()| {
                SceneEvaluator::new().evaluate_rest_with_cancellation(
                    scene,
                    &mut rest,
                    cancellation,
                )
            })
    } else {
        Ok(())
    };
    let pose = pose.unwrap_or(&rest);
    let prepared = posed.and_then(|()| {
        work.charge(Some(WidePose::bytes(scene, cancellation)?))
            .map_err(Stop::into_eval)?;
        wide.is_none()
            .then(|| WidePose::new(scene, pose, cancellation))
            .transpose()
    });
    let total_pairs = pairs(analysis.report.body_count);
    match prepared {
        Ok(built) => {
            let wide = wide.or(built.as_ref()).expect("wide pose is available");
            run(scene, pose, wide, units, config, &mut analysis, &mut work)?;
        }
        Err(error) => match Stop::from_eval(error)? {
            Stop::Budget => omitted(&mut analysis, total_pairs),
            stop => return Err(stop.into_eval()),
        },
    }
    check_cancelled(cancellation)?;
    Ok(analysis)
}

pub(crate) fn analyze_wide_contacts(
    scene: &Scene,
    pose: &ScenePose,
    wide: &WidePose<'_>,
    config: &ContactAuditConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<ContactAnalysis, EvalError> {
    analyze(scene, Some(pose), Some(wide), config, cancellation)
}

fn rest_bytes(scene: &Scene, work: &mut Work<'_>) -> WorkResult<()> {
    let per_node = size_of::<AuthoredTransform>()
        + size_of::<Mat4>()
        + 2 * size_of::<bool>()
        + 2 * size_of::<(NodeId, Option<NodeId>)>();
    work.charge(scene.nodes.len().max(4).checked_mul(per_node))?;
    work.charge(
        scene
            .mesh_instances
            .len()
            .checked_mul(size_of::<Vec<f32>>()),
    )?;
    work.charge(scene.skins.len().checked_mul(size_of::<Vec<Mat4>>()))?;
    for instance in &scene.mesh_instances {
        work.step()?;
        let weights = instance.morph_weights.as_ref().or_else(|| {
            scene
                .mesh(instance.mesh)
                .map(|mesh| &mesh.default_morph_weights)
        });
        work.charge(weights.map_or(Some(0), |weights| {
            weights.len().checked_mul(size_of::<f32>())
        }))?;
    }
    for skin in &scene.skins {
        work.step()?;
        work.charge(skin.joints.len().checked_mul(size_of::<Mat4>()))?;
    }
    Ok(())
}

fn validate(scene: &Scene, config: &ContactAuditConfig) -> Result<f64, EvalError> {
    let [contact, near] = [
        config.contact_tolerance_meters,
        config.near_gap_threshold_meters,
    ];
    if !contact.is_finite() || !near.is_finite() || contact < 0.0 || near < contact {
        return Err(EvalError::InvalidData(
            "contact thresholds require finite 0 <= contact <= near gap",
        ));
    }
    let units = scene.space.unit_scale_to_meters.unwrap_or(1.0);
    if !units.is_finite() || units <= 0.0 {
        return Err(EvalError::InvalidData(
            "contact analysis requires a positive finite meter scale",
        ));
    }
    Ok(units)
}

fn count_bodies(
    scene: &Scene,
    pose: Option<&ScenePose>,
    work: &mut Work<'_>,
) -> WorkResult<ContactAnalysis> {
    let mut analysis = ContactAnalysis::default();
    extract::visit_sources(scene, pose, work, |_, _| {
        analysis.report.body_count = analysis
            .report
            .body_count
            .checked_add(1)
            .ok_or(Stop::Budget)?;
        Ok(())
    })?;
    Ok(analysis)
}

fn run(
    scene: &Scene,
    pose: &ScenePose,
    wide: &WidePose<'_>,
    units: f64,
    config: &ContactAuditConfig,
    analysis: &mut ContactAnalysis,
    work: &mut Work<'_>,
) -> Result<(), EvalError> {
    let total = analysis.report.body_count;
    let result = collect(scene, pose, wide, units, config, analysis, work);
    match result {
        Ok(()) => {}
        Err(Stop::Budget) => {
            omitted(analysis, pairs(total));
            analysis.report.bodies.clear();
            analysis.body_marks.clear();
            analysis.triangles.clear();
        }
        Err(stop) => return Err(stop.into_eval()),
    }
    analysis.report.triangle_checks = work.triangle_checks;
    Ok(())
}

fn collect(
    scene: &Scene,
    pose: &ScenePose,
    wide: &WidePose<'_>,
    units: f64,
    config: &ContactAuditConfig,
    analysis: &mut ContactAnalysis,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let total = analysis.report.body_count;
    let maximum = total.min(config.max_bodies);
    let capacity = config
        .max_reported_pairs
        .min(usize::try_from(pairs(total)).unwrap_or(usize::MAX));
    analysis.report.pairs = work.vec(capacity)?;
    analysis.report.bodies = work.vec(maximum)?;
    analysis.body_marks = work.vec(maximum)?;
    let mut relations = mating::load(
        scene,
        wide,
        config,
        units,
        &mut analysis.report.diagnostics,
        work,
    )?;
    let mut bodies = work.vec(maximum)?;
    let extraction = extract::visit_sources(scene, Some(pose), work, |source, work| {
        if bodies.len() == maximum {
            return Err(Stop::Budget);
        }
        let previous = analysis.triangles.len();
        let (identity, body) = match source.extract(pose, wide, units, analysis, work) {
            Ok(output) => output,
            Err(error) => {
                analysis.triangles.truncate(previous);
                return Err(error);
            }
        };
        bodies.push(body);
        analysis.report.bodies.push(identity);
        analysis.body_marks.push(ContactClassification::Disjoint);
        Ok(())
    });
    match extraction {
        Ok(()) => {}
        Err(Stop::Budget) => omitted(analysis, pairs(total) - pairs(bodies.len())),
        Err(stop) => return Err(stop),
    }
    let mut exhausted = false;
    for (left, body_a) in bodies.iter().enumerate() {
        for (right, body_b) in bodies.iter().enumerate().skip(left + 1) {
            work.step()?;
            let mut report = ContactPairReport::new(left, right);
            if classify::is_candidate(body_a, body_b, config.near_gap_threshold_meters) {
                if exhausted || analysis.report.candidate_pairs == config.max_candidate_pairs {
                    mark_unexamined(analysis, &mut report);
                } else {
                    analysis.report.candidate_pairs += 1;
                    match work.scoped(|work| {
                        classify::pair(
                            &mut report,
                            [body_a, body_b],
                            config,
                            analysis,
                            &mut relations,
                            work,
                        )
                    }) {
                        Ok(()) => {}
                        Err(Stop::Budget) => {
                            exhausted = true;
                            mark_unexamined(analysis, &mut report);
                        }
                        Err(stop) => return Err(stop),
                    }
                }
            }
            if report.classification == ContactClassification::Unknown {
                analysis.mark_body(left, ContactClassification::Unknown);
                analysis.mark_body(right, ContactClassification::Unknown);
                analysis.report.incomplete = true;
            }
            if report.classification == ContactClassification::NearGap && !report.exempted_mating {
                analysis.report.non_exempted_near_gaps += 1;
            }
            analysis.report.status_counts.record(report.classification);
            retain(&mut analysis.report.pairs, capacity, report);
        }
    }
    control::sort(&mut analysis.report.pairs, |row| Reverse(rank(row)), work)?;
    Ok(())
}

fn pairs(body_count: usize) -> u64 {
    let bodies = body_count as u128;
    (bodies * bodies.saturating_sub(1) / 2).min(u128::from(u64::MAX)) as u64
}

fn omitted(analysis: &mut ContactAnalysis, count: u64) {
    analysis.extraction_incomplete = true;
    analysis.report.incomplete = true;
    analysis.report.status_counts.unknown += count;
    analysis.report.unexamined_pairs += count;
}

fn mark_unexamined(analysis: &mut ContactAnalysis, report: &mut ContactPairReport) {
    report.unknown(ContactUnknownReason::BudgetExceeded);
    analysis.report.incomplete = true;
    analysis.report.unexamined_pairs +=
        u64::from(report.classification == ContactClassification::Unknown);
}

fn rank(pair: &ContactPairReport) -> (ContactClassification, Reverse<[usize; 2]>) {
    (pair.classification, Reverse([pair.body_a, pair.body_b]))
}

fn retain(buffer: &mut Vec<ContactPairReport>, maximum: usize, row: ContactPairReport) {
    if maximum == 0 {
        return;
    }
    if buffer.len() < maximum {
        let mut index = buffer.len();
        buffer.push(row);
        while index > 0 && rank(&buffer[index]) < rank(&buffer[(index - 1) / 2]) {
            buffer.swap(index, (index - 1) / 2);
            index = (index - 1) / 2;
        }
    } else if rank(&row) > rank(&buffer[0]) {
        buffer[0] = row;
        let mut index = 0;
        while index < buffer.len() / 2 {
            let left = index * 2 + 1;
            let right = left + 1;
            let next = if right < buffer.len() && rank(&buffer[right]) < rank(&buffer[left]) {
                right
            } else {
                left
            };
            if rank(&buffer[index]) <= rank(&buffer[next]) {
                break;
            }
            buffer.swap(index, next);
            index = next;
        }
    }
}

pub(super) fn findings(
    report: &mut AuditReport,
    contact: ContactAuditReport,
    config: &ContactAuditConfig,
) {
    let counts = contact.status_counts;
    if counts.intersecting > 0 {
        report.push_finding(
            AuditSeverity::Error,
            "contact.intersecting",
            format!("{} body pairs intersect", counts.intersecting),
            None,
            None,
        );
    }
    if contact.incomplete {
        report.push_finding(
            if config.fail_on_unknown {
                AuditSeverity::Error
            } else {
                AuditSeverity::Warning
            },
            "contact.unknown",
            format!(
                "Contact analysis is incomplete ({} unknown pairs, {} unexamined within limits)",
                counts.unknown, contact.unexamined_pairs
            ),
            None,
            None,
        );
    }
    if contact.non_exempted_near_gaps > 0 {
        report.push_finding(
            if config.warn_on_near_gap {
                AuditSeverity::Warning
            } else {
                AuditSeverity::Info
            },
            "contact.near_gap",
            format!(
                "{} body pairs have a non-exempted near gap",
                contact.non_exempted_near_gaps
            ),
            None,
            None,
        );
    }
    let diagnostics = contact.diagnostics;
    if diagnostics.invalid_mating_exemptions > 0 {
        report.push_finding(
            AuditSeverity::Warning,
            "contact.mating_invalid",
            format!(
                "Ignored {} invalid mating declarations",
                diagnostics.invalid_mating_exemptions
            ),
            None,
            None,
        );
    }
    if diagnostics.deformed_mating_pairs > 0 {
        report.push_finding(
            AuditSeverity::Info,
            "contact.mating_deformed",
            format!(
                "Active deformation disabled mating exemptions for {} pairs",
                diagnostics.deformed_mating_pairs
            ),
            None,
            None,
        );
    }
    report.contacts = Some(contact);
}
