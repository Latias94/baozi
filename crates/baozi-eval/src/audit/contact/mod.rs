use std::fmt::{self, Write};

use baozi_core::{
    CancellationToken, GeometryRoleFilter, KinematicJointKind, MetadataValue, NodeId, Scene,
};

use crate::occurrence::{LabelBudget, Labels, MeshSources, contact_owner};
use crate::{EvalError, ScenePose, WidePose, check_cancelled, checkpoint};

use super::kinematic_sweep::movement::RigidClusterId;
use super::{AuditReport, AuditSeverity};

mod bvh;
mod cavity;
mod classify;
mod collect;
mod control;
mod distance;
mod extract;
pub(super) mod mass;
mod math;
mod mating;
mod occupancy;
mod planar_patch;
mod predicates;
mod report;
mod shells;
mod tri_tri;

pub use cavity::ColliderProxySealsCavity;
pub use mating::ContactMatingExemption;
pub use report::{
    ContactAnalysis, ContactAuditReport, ContactBody, ContactClassification, ContactDiagnostics,
    ContactPairReport, ContactStatusCounts, ContactTriangleRef, ContactUnknownReason,
};

use control::{BudgetLimit, Stop, Work, WorkResult};

pub(super) type IntersectionObserver<'a> =
    dyn FnMut(&ContactPairReport, [Option<NodeId>; 2]) -> Result<(), EvalError> + 'a;

/// Limits and physical thresholds for contact and clearance analysis.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ContactAuditConfig {
    /// Includes contact findings in the normal scene audit. Disabled by default.
    pub enabled: bool,
    /// Maximum surface separation counted as contact. Defaults to 0.1 mm.
    /// Flush penetration uses a separate roundoff allowance of 10 nm to 1 µm for
    /// `f64` positions or 2 to 10 µm when either body stores `f32` positions.
    pub contact_tolerance_meters: f64,
    /// Maximum surface distance counted as a near gap. Defaults to 5 mm.
    pub near_gap_threshold_meters: f64,
    /// Raises non-exempted near-gap findings from info to warnings.
    pub warn_on_near_gap: bool,
    /// Raises ambiguous classifications from warnings to errors. Enabled by default.
    /// Budget exhaustion always produces an error finding.
    pub fail_on_unknown: bool,
    /// Maximum visible occurrences to extract. Defaults to 4,096.
    pub max_bodies: usize,
    /// Maximum broad-phase candidates to examine. Defaults to 65,536.
    pub max_candidate_pairs: usize,
    /// Maximum triangle, ray-to-triangle, and point-to-triangle tests. Defaults to 5 million.
    /// Optional mating metadata and matching have a separate allowance of this many steps.
    pub max_triangle_checks: usize,
    /// Maximum pair examples retained, independent of the full counts. Defaults to 256.
    pub max_reported_pairs: usize,
    /// Maximum analysis-owned heap memory, including output and temporary work. Defaults to 64 MiB.
    pub max_memory_bytes: usize,
    /// Explicit mating exemptions supplied by the caller.
    pub mating_exemptions: Vec<ContactMatingExemption>,
    /// Reads `baozi_mating_relations_v1` from scene metadata and glTF `extras`. Enabled by default.
    pub read_scene_metadata_exemptions: bool,
    /// Overrides automatic collider selection with an explicit geometry role filter.
    pub role_filter: Option<GeometryRoleFilter>,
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
            role_filter: None,
        }
    }
}

impl ContactAuditConfig {
    /// Selects explicit geometry roles. Pass `None` for automatic collider selection.
    #[must_use]
    pub fn with_role_filter(mut self, filter: Option<GeometryRoleFilter>) -> Self {
        self.role_filter = filter;
        self
    }
}

/// Analyzes contacts at the authored rest pose, irrespective of the audit opt-in flag.
///
/// By default each link contributes its explicit collision instances when it has any, or its
/// structural visual instances otherwise. Imported robotics attachments use their source roles.
/// [`ContactAuditConfig::role_filter`] selects roles directly. Collision proxies inherit visibility
/// from their link. The audit compares distinct links, allowing overlapping pieces of one link.
///
/// Returns an error for cancellation, invalid thresholds, or incompatible scene data. The report
/// records budget exhaustion as incomplete analysis.
pub fn analyze_scene_contacts(
    scene: &Scene,
    config: &ContactAuditConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<ContactAnalysis, EvalError> {
    analyze(
        scene,
        (None, None),
        config,
        (config.max_memory_bytes, None),
        None,
        true,
        cancellation,
    )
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
    analyze_pose_contacts_with_memory(
        scene,
        pose,
        config,
        (config.max_memory_bytes, None),
        None,
        true,
        cancellation,
    )
}

pub(super) fn analyze_pose_contacts_with_memory(
    scene: &Scene,
    pose: &ScenePose,
    config: &ContactAuditConfig,
    admission: (usize, Option<&[RigidClusterId]>),
    observer: Option<&mut IntersectionObserver<'_>>,
    check_cavity: bool,
    cancellation: Option<&CancellationToken>,
) -> Result<ContactAnalysis, EvalError> {
    analyze(
        scene,
        (Some(pose), None),
        config,
        admission,
        observer,
        check_cavity,
        cancellation,
    )
}

fn analyze(
    scene: &Scene,
    (pose, wide): (Option<&ScenePose>, Option<&WidePose<'_>>),
    config: &ContactAuditConfig,
    (memory_limit, node_clusters): (usize, Option<&[RigidClusterId]>),
    mut observer: Option<&mut IntersectionObserver<'_>>,
    check_cavity: bool,
    cancellation: Option<&CancellationToken>,
) -> Result<ContactAnalysis, EvalError> {
    check_cancelled(cancellation)?;
    let units = validate(scene, config)?;
    if let Some(pose) = pose {
        pose.check_scene_match(scene)?;
    }
    let mut work = Work::new(memory_limit, config.max_triangle_checks, cancellation);
    let explicit_nodes;
    let sources = if let Some(filter) = config.role_filter {
        MeshSources::contact_filtered(scene, pose, filter, cancellation)
    } else {
        explicit_nodes = match collision_nodes(scene, pose, &mut work) {
            Ok(nodes) => nodes,
            Err(Stop::Budget) => {
                let mut analysis = ContactAnalysis::default();
                collect::omitted(&mut analysis, 0, BudgetLimit::Memory);
                check_cancelled(cancellation)?;
                return Ok(analysis);
            }
            Err(stop) => return Err(stop.into_eval()),
        };
        MeshSources::contact(scene, pose, &explicit_nodes, cancellation)
    };
    let mut analysis = count_bodies(sources, &mut work).map_err(Stop::into_eval)?;
    if analysis.report.body_count == 0 {
        check_cancelled(cancellation)?;
        return Ok(analysis);
    }
    let rest = (|| {
        if pose.is_some() {
            return Ok(None);
        }
        let bytes = crate::pose_memory::wide_inputs_bytes(scene, cancellation, "contact audit")?;
        work.charge(Some(bytes)).map_err(Stop::into_eval)?;
        ScenePose::prepare_rest_for_wide(scene, cancellation).map(Some)
    })();
    let result = rest.and_then(|rest| {
        let sampled = pose
            .or(rest.as_ref())
            .expect("rest inputs or a sampled pose");
        work.charge(Some(WidePose::bytes(scene, cancellation)?))
            .map_err(Stop::into_eval)?;
        let built = wide
            .is_none()
            .then(|| WidePose::new(scene, sampled, cancellation))
            .transpose()?;
        let wide = wide.or(built.as_ref()).expect("wide pose is available");
        let pose_bytes = work.bytes;
        let mut candidates = cavity::Candidates::default();
        collect::run(
            sources,
            (sampled, wide),
            units,
            (config, node_clusters),
            &mut analysis,
            &mut |pair, owners, bodies, work| {
                if let Some(observer) = observer.as_deref_mut() {
                    observer(pair, owners).map_err(Stop::occurrence)?;
                }
                if check_cavity {
                    candidates.record(scene, pair, owners, bodies, work);
                }
                Ok(())
            },
            &mut work,
        )
        .map_err(Stop::into_eval)?;
        let report_bytes = analysis.bytes().expect("retained bytes were charged");
        work.bytes = pose_bytes + report_bytes + candidates.bytes();
        let remaining_pairs = config.max_candidate_pairs - analysis.report.candidate_pairs;
        match candidates.first_proven(
            scene,
            (sampled, wide, units),
            config,
            remaining_pairs,
            &mut work,
        ) {
            Ok(cavity) => analysis.report.collider_proxy_seals_cavity = cavity,
            Err(Stop::Budget | Stop::TriangleChecks | Stop::Invalid(_)) => (),
            Err(stop) => return Err(stop.into_eval()),
        }
        // All geometry and scratch storage have been released before retaining labels.
        work.bytes = pose_bytes + report_bytes;
        match retain_body_labels(sources, &mut analysis.report, &mut work) {
            Ok(()) | Err(Stop::Budget) => (),
            Err(stop) => return Err(stop.into_eval()),
        }
        work.bytes = pose_bytes + analysis.bytes().expect("retained bytes were charged");
        retain_pair_labels(&mut analysis.report, &mut work).map_err(Stop::into_eval)
    });
    if let Err(error) = result {
        match Stop::from_eval(error)? {
            Stop::Budget => collect::omitted(&mut analysis, 0, BudgetLimit::Memory),
            stop => return Err(stop.into_eval()),
        }
    }
    check_cancelled(cancellation)?;
    Ok(analysis)
}

fn collision_nodes(
    scene: &Scene,
    pose: Option<&ScenePose>,
    work: &mut Work<'_>,
) -> WorkResult<Vec<bool>> {
    let mut nodes = Vec::new();
    if scene.mesh_instances.is_empty() {
        return Ok(nodes);
    }
    let sources = MeshSources::contact_filtered(
        scene,
        pose,
        GeometryRoleFilter::CollisionOnly,
        work.cancellation,
    );
    for source in sources.visible() {
        work.step()?;
        let (_, instance) = source
            .map_err(Stop::occurrence)?
            .instance
            .expect("unplaced meshes have no explicit collision role");
        if nodes.is_empty() {
            nodes = work.vec(scene.nodes.len())?;
            nodes.resize(scene.nodes.len(), false);
        }
        let owner = link_owner(scene, instance.node, || work.step())?;
        for node in [owner, contact_owner(scene, instance.node)] {
            let explicit = nodes.get_mut(node.index()).ok_or(Stop::Invalid(
                "collision mesh instance references an unknown node",
            ))?;
            *explicit = true;
        }
    }
    if !nodes.is_empty() {
        // MeshSources resolves roles at the geometry node (or its robotics link).
        // Propagate collider ownership to the attachment nodes of rigid links.
        for instance in &scene.mesh_instances {
            work.step()?;
            let owner = link_owner(scene, instance.node, || work.step())?;
            if nodes.get(owner.index()) == Some(&true) {
                nodes[contact_owner(scene, instance.node).index()] = true;
            }
        }
    }
    Ok(nodes)
}

pub(crate) fn link_owner<E>(
    scene: &Scene,
    node: NodeId,
    mut step: impl FnMut() -> Result<(), E>,
) -> Result<NodeId, E> {
    let mut owner = contact_owner(scene, node);
    let mut current = owner;
    for _ in 0..scene.nodes.len() {
        step()?;
        let Some(node) = scene.node(current) else {
            break;
        };
        if node.rigid_body.is_some() {
            return Ok(current);
        }
        if let Some(joint) = &node.joint {
            if joint.kind != KinematicJointKind::Fixed
                || !matches!(node.metadata.get("urdf.joint.type"), Some(MetadataValue::String(kind)) if kind == "fixed")
            {
                return Ok(current);
            }
            // URDF represents massless rigid attachments as fixed links. Their parent
            // supplies the link identity even when the parent has no inertial element.
            owner = node.parent.unwrap_or(current);
        }
        let Some(parent) = node.parent else { break };
        current = parent;
    }
    Ok(owner)
}

fn retain_body_labels(
    sources: MeshSources<'_>,
    report: &mut ContactAuditReport,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    if report.bodies.is_empty() {
        return Ok(());
    }
    let mut budget = LabelBudget::default();
    for source in sources.visible() {
        work.step()?;
        budget
            .count(source.map_err(Stop::occurrence)?)
            .map_err(Stop::occurrence)?;
    }
    work.charge(budget.bytes())?;
    let mut names = work.vec(report.bodies.len())?;
    names.resize_with(report.bodies.len(), String::new);
    let mut shortest_skipped = usize::MAX;
    let labels = Labels::build(sources, budget, |bytes| {
        // An owned path must leave enough room for at least one retained copy.
        if work
            .leave_available(bytes, |work| work.charge(Some(bytes)))
            .is_ok()
        {
            true
        } else {
            shortest_skipped = shortest_skipped.min(bytes);
            false
        }
    })
    .map_err(Stop::occurrence)?;
    // Skipped paths cannot affect disambiguation of shorter final labels.
    for (source, label) in labels.iter() {
        work.step()?;
        if let Some(name) = names.get_mut(source)
            && label.len() < shortest_skipped
        {
            match work.transaction(|work| {
                work.charge(Some(label.len()))?;
                label.to_owned().map_err(Stop::occurrence)
            }) {
                Ok(label) => *name = label,
                Err(Stop::Budget) => (),
                Err(stop) => return Err(stop),
            }
        }
    }
    report.body_labels = names;
    Ok(())
}

fn retain_pair_labels(report: &mut ContactAuditReport, work: &mut Work<'_>) -> WorkResult<()> {
    for pair in &mut report.pairs {
        work.step()?;
        for (index, slot) in [
            (pair.body_a, &mut pair.label_a),
            (pair.body_b, &mut pair.label_b),
        ] {
            let Some(label) = report
                .body_labels
                .get(index)
                .filter(|label| !label.is_empty())
            else {
                continue;
            };
            if let Ok(copy) = work.transaction(|work| {
                work.charge(Some(label.len()))?;
                let mut copy = String::new();
                copy.try_reserve_exact(label.len())
                    .map_err(|_| Stop::Budget)?;
                copy.push_str(label);
                Ok(copy)
            }) {
                *slot = Some(copy);
            }
        }
    }
    Ok(())
}

pub(crate) fn analyze_wide_contacts(
    scene: &Scene,
    pose: &ScenePose,
    wide: &WidePose<'_>,
    config: &ContactAuditConfig,
    preview_memory_bytes: usize,
    cancellation: Option<&CancellationToken>,
) -> Result<ContactAnalysis, EvalError> {
    analyze(
        scene,
        (Some(pose), Some(wide)),
        config,
        (preview_memory_bytes.min(config.max_memory_bytes), None),
        None,
        true,
        cancellation,
    )
}

pub(super) fn validate(scene: &Scene, config: &ContactAuditConfig) -> Result<f64, EvalError> {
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

fn count_bodies(sources: MeshSources<'_>, work: &mut Work<'_>) -> WorkResult<ContactAnalysis> {
    let mut analysis = ContactAnalysis::default();
    extract::visit_sources(sources, work, |_, _| {
        analysis.report.body_count = analysis
            .report
            .body_count
            .checked_add(1)
            .ok_or(Stop::Budget)?;
        Ok(())
    })?;
    Ok(analysis)
}

pub(super) fn findings(
    scene: &Scene,
    report: &mut AuditReport,
    contact: ContactAuditReport,
    config: &ContactAuditConfig,
) {
    let counts = contact.status_counts;
    if counts.intersecting > 0 {
        let mut message = format!("{} body pairs intersect", counts.intersecting);
        if let Some(example) = contact.pairs.iter().find_map(|pair| {
            (pair.classification == ContactClassification::Intersecting)
                .then(|| {
                    describe_intersection(contact.pair_labels(pair), pair.min_surface_distance_m)
                })
                .flatten()
        }) {
            message.push_str(": ");
            message.push_str(&example);
        }
        report
            .push_finding(
                AuditSeverity::Error,
                "contact.intersecting",
                message,
                None,
                None,
            )
            .witness_m = contact
            .pairs
            .iter()
            .filter(|pair| pair.classification == ContactClassification::Intersecting)
            .find_map(|pair| pair.witness_a.or(pair.witness_b));
    }
    if let Some(cavity) = &contact.collider_proxy_seals_cavity {
        let [a, b] = cavity.links.map(|id| {
            let node = scene.node(id);
            DiagnosticLabel(
                node.and_then(|node| node.name.as_deref())
                    .unwrap_or("unnamed link"),
                128,
            )
        });
        let [x, y, z] = cavity.witness_m;
        report.push_finding(
            AuditSeverity::Warning,
            ColliderProxySealsCavity::CODE,
            format!("Collision proxy geometry intersects between {a} and {b} near world ({x:.6}, {y:.6}, {z:.6}) m even though their structural surfaces have clearance."),
            None,
            Some(cavity.hint.to_string()),
        ).witness_m = Some(cavity.witness_m);
    }
    let budget_incomplete = contact.budget_incomplete || contact.unexamined_pairs != 0;
    if counts.unknown != 0 || budget_incomplete {
        let message = if counts.unknown != 0 {
            format!(
                "Contact analysis is incomplete ({} unknown pairs, {} unexamined within limits)",
                counts.unknown, contact.unexamined_pairs
            )
        } else {
            "Contact analysis exceeded its budget".to_owned()
        };
        report.push_finding(
            if budget_incomplete || config.fail_on_unknown {
                AuditSeverity::Error
            } else {
                AuditSeverity::Warning
            },
            "contact.unknown",
            message,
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
    if contact.filtered_pairs > 0 {
        report.push_finding(
            AuditSeverity::Info,
            "contact.filtered_pairs",
            format!(
                "Authored collision filters exempted {} body pairs",
                contact.filtered_pairs
            ),
            None,
            None,
        );
    }
    let diagnostics = contact.diagnostics;
    if diagnostics.stale_mating_relations > 0 {
        report.push_finding(
            AuditSeverity::Warning,
            "contacts.stale_mating_relation",
            format!(
                "{} scene mating declarations no longer match their audited geometry",
                diagnostics.stale_mating_relations
            ),
            None,
            None,
        );
    }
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

fn describe_intersection(labels: [Option<&str>; 2], distance: Option<f64>) -> Option<String> {
    let [Some(a), Some(b)] = labels else {
        return None;
    };
    let mut text = String::new();
    write_intersection(
        &mut text,
        [a, b].map(|name| DiagnosticLabel(name, 256)),
        distance,
    )
    .expect("writing to String succeeds");
    Some(text)
}

pub(super) fn write_intersection(
    out: &mut impl Write,
    [a, b]: [impl fmt::Display; 2],
    distance: Option<f64>,
) -> fmt::Result {
    write!(out, "{a} <-> {b}")?;
    if let Some(distance) = distance {
        write!(out, " (dist {:.3} mm)", distance * 1000.0)
    } else {
        out.write_str(" (containment)")
    }
}

pub(super) struct DiagnosticLabel<'a>(pub(super) &'a str, pub(super) usize);

impl fmt::Display for DiagnosticLabel<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let end = self.0.floor_char_boundary(self.1);
        out.write_str(&self.0[..end])?;
        if end < self.0.len() {
            out.write_char('…')?;
        }
        Ok(())
    }
}

pub(super) fn diagnostic_body_label<'a>(
    scene: &'a Scene,
    report: &'a ContactAuditReport,
    index: usize,
    cancellation: Option<&CancellationToken>,
) -> Result<impl fmt::Display + 'a, EvalError> {
    const BODY_LABEL_BYTES: usize = 128;
    struct BodyLabel<'a>(Option<&'a str>, ContactBody);

    impl fmt::Display for BodyLabel<'_> {
        fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            if let Some(name) = self.0 {
                write!(out, "{}", DiagnosticLabel(name, BODY_LABEL_BYTES))
            } else if let Some(node) = self.1.node {
                write!(out, "node_{node}")
            } else {
                write!(out, "mesh_{}", self.1.mesh)
            }
        }
    }

    let body = report.bodies[index];
    let retained = report.body_label(index);
    if let Some(name) = retained.filter(|name| {
        name.len() <= BODY_LABEL_BYTES
            && name
                .strip_prefix("mesh_")
                .and_then(|suffix| suffix.split('#').next()?.parse::<usize>().ok())
                != Some(body.mesh.index())
    }) {
        return Ok(BodyLabel(Some(name), body));
    }
    let leaf = body.node.and_then(|id| scene.node(id));
    let leaf_name = leaf.and_then(|node| node.name.as_deref());
    let mesh_name = scene.mesh(body.mesh).and_then(|mesh| mesh.name.as_deref());
    if let Some(name) = [leaf_name, mesh_name]
        .into_iter()
        .flatten()
        .find(|name| !name.is_empty())
    {
        return Ok(BodyLabel(Some(name), body));
    }
    let mut next = leaf.and_then(|node| node.parent);
    for depth in 0..scene.nodes.len() {
        checkpoint(cancellation, depth)?;
        let Some(node) = next.and_then(|id| scene.node(id)) else {
            break;
        };
        if let Some(name) = node.name.as_deref().filter(|name| !name.is_empty()) {
            return Ok(BodyLabel(Some(name), body));
        }
        next = node.parent;
    }
    Ok(BodyLabel(retained, body))
}
