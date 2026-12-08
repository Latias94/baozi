use baozi_core::{CancellationToken, GeometryRoleFilter, NodeId, Scene};

use crate::occurrence::MeshSources;
use crate::{EvalError, ScenePose, WidePose, check_cancelled};

use super::super::{AuditReport, AuditSeverity};
use super::control::{self, Stop, Work, WorkResult};
use super::extract::{self, Source};
use super::mating::Relations;
use super::{
    ContactAnalysis, ContactAuditConfig, ContactBody, ContactClassification, ContactPairReport,
    DiagnosticLabel, classify,
};

pub(in crate::audit) fn audit(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &ContactAuditConfig,
    report: &mut AuditReport,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    if scene.mesh_instances.is_empty() || !scene.nodes.iter().any(|node| node.rigid_body.is_some())
    {
        return Ok(());
    }
    let units = super::validate(scene, config)?;
    let mut work = Work::new(
        config.max_memory_bytes,
        config.max_triangle_checks,
        cancellation,
    );
    let result = run(scene, pose, config, units, report, &mut work);
    check_cancelled(cancellation)?;
    match result {
        Ok(()) => Ok(()),
        Err(Stop::Budget | Stop::TriangleChecks) => {
            report.push_finding(
                AuditSeverity::Warning,
                "physics.mass_overlap_incomplete",
                "The intra-link mass overlap audit reached its work or report limit",
                None,
                None,
            );
            Ok(())
        }
        Err(stop) => Err(stop.into_eval()),
    }
}

fn run(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &ContactAuditConfig,
    units: f64,
    report: &mut AuditReport,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let sources = MeshSources::filtered(
        scene,
        pose,
        GeometryRoleFilter::VisualOnly,
        work.cancellation,
    );
    let mut entries = Vec::new();
    extract::visit_placements(scene, sources.selected(), work, |source, work| {
        if let Some(link) = source.link.filter(|&id| scene[id].rigid_body.is_some()) {
            work.reserve(&mut entries, 1)?;
            entries.push((link, entries.len(), source));
        }
        Ok(())
    })?;
    control::sort(&mut entries, |&(link, ordinal, _)| (link, ordinal), work)?;
    let mut groups = entries
        .chunk_by(|a, b| a.0 == b.0)
        .filter(|entries| entries.len() > 1)
        .peekable();
    if groups.peek().is_none() {
        return Ok(());
    }
    let rest = if pose.is_none() {
        work.charge(Some(
            crate::pose_memory::wide_inputs_bytes(scene, work.cancellation, "mass overlap audit")
                .map_err(Stop::occurrence)?,
        ))?;
        Some(ScenePose::prepare_rest_for_wide(scene, work.cancellation).map_err(Stop::occurrence)?)
    } else {
        None
    };
    let pose = pose.or(rest.as_ref()).expect("rest or sampled pose");
    work.charge(Some(
        WidePose::bytes(scene, work.cancellation).map_err(Stop::occurrence)?,
    ))?;
    let wide = WidePose::new(scene, pose, work.cancellation).map_err(Stop::occurrence)?;
    let mut candidates = 0;
    let mut findings = 0;
    for entries in groups {
        if entries.len() > config.max_bodies {
            return Err(Stop::Budget);
        }
        work.scoped(|work| {
            let mut analysis = ContactAnalysis::default();
            analysis.report.bodies = work.vec(entries.len())?;
            analysis.body_marks = work.vec(entries.len())?;
            let mut bodies = work.vec(entries.len())?;
            for (index, &(_, _, source)) in entries.iter().enumerate() {
                let (id, body, mut marks) =
                    source.extract(pose, &wide, units, index, analysis.triangles.len(), work)?;
                work.reserve(&mut analysis.triangles, marks.len())?;
                analysis.triangles.append(&mut marks);
                work.release(marks);
                analysis.report.bodies.push(id);
                analysis.body_marks.push(Default::default());
                bodies.push(body);
            }
            for (left, a) in bodies.iter().enumerate() {
                for (right, b) in bodies.iter().enumerate().skip(left + 1) {
                    work.step()?;
                    if !a.closed || !b.closed || !classify::is_candidate(a, b, 0.0) {
                        continue;
                    }
                    if candidates == config.max_candidate_pairs {
                        return Err(Stop::Budget);
                    }
                    candidates += 1;
                    let mut pair = ContactPairReport::new(left, right);
                    work.scoped(|work| {
                        classify::pair(
                            &mut pair,
                            [a, b],
                            config,
                            &mut analysis,
                            &mut Relations::default(),
                            work,
                        )
                    })?;
                    if pair.classification == ContactClassification::Intersecting {
                        if findings == config.max_reported_pairs {
                            return Err(Stop::Budget);
                        }
                        findings += 1;
                        record(
                            scene,
                            entries,
                            [left, right].map(|i| analysis.report.bodies[i]),
                            report,
                        );
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn record(
    scene: &Scene,
    entries: &[(NodeId, usize, Source<'_>)],
    bodies: [ContactBody; 2],
    report: &mut AuditReport,
) {
    let link = entries[0].0;
    let link_name = DiagnosticLabel(scene[link].name.as_deref().unwrap_or("unnamed link"), 128);
    let mesh = |body: ContactBody| {
        DiagnosticLabel(
            scene[body.mesh]
                .name
                .as_deref()
                .or_else(|| body.node.and_then(|id| scene[id].name.as_deref()))
                .unwrap_or("unnamed mesh"),
            128,
        )
    };
    let [a, b] = bodies;
    let instance = |body: ContactBody| body.instance.expect("mass solid is placed").index();
    report.push_finding(AuditSeverity::Warning, "physics.overlapping_mass_solids",
        format!("Rigid link {link_name} (node {link}) has overlapping mass solids {} (instance {}, placement {}) and {} (instance {}, placement {})",
            mesh(a), instance(a), a.placement_index, mesh(b), instance(b), b.placement_index), None, None);
}
