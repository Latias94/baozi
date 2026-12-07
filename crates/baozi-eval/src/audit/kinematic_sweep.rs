use std::{collections::BTreeMap, f64::consts::PI, fmt::Write};

use baozi_core::{
    CancellationToken, KinematicJointKind, NodeId, Scene, physics::robotics_geometry_parent,
};

use crate::pose::{evaluate_joint_pose_into, validate_joint_scene};
use crate::{EvalError, ScenePose, check_cancelled, checkpoint};

use super::{ContactAuditConfig, ContactAuditReport, ContactClassification, contact};

/// How the kinematic sweep covers the joint domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum SweepCoverage {
    /// Contacts are evaluated at discrete joint samples.
    Sampled,
}

/// Sampling and contact limits for a kinematic sweep.
#[derive(Debug, Clone, PartialEq)]
pub struct KinematicSweepConfig {
    /// Number of samples per movable joint, in `2..=33`. Defaults to nine.
    pub samples_per_joint: usize,
    /// Samples joint pairs in scenes with two to four movable joints. Enabled by default.
    pub check_pairs: bool,
    /// Maximum number of joint pairs to sample in scene order. Defaults to six.
    pub max_joint_pairs: usize,
    /// Maximum number of pose evaluations to admit, including rest. Defaults to 256.
    pub max_pose_evaluations: usize,
    /// Allows direct parent-child joint neighbors to intersect while retaining their evidence.
    /// Disabled by default.
    pub exempt_direct_joint_neighbors: bool,
    /// Contact tolerances, mating exemptions, and per-pose budgets.
    pub contacts: ContactAuditConfig,
}

impl Default for KinematicSweepConfig {
    fn default() -> Self {
        Self {
            samples_per_joint: 9,
            check_pairs: true,
            max_joint_pairs: 6,
            max_pose_evaluations: 256,
            exempt_direct_joint_neighbors: false,
            contacts: ContactAuditConfig::default(),
        }
    }
}

/// A reported intersection at one sampled pose.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KinematicSweepCollision {
    /// Display label for the sampled values, or `rest` for the authored pose.
    pub pose_label: String,
    /// Joint state in radians and meters. Omitted joints are at zero.
    pub joint_values: BTreeMap<String, f64>,
    /// Index of the first body within this pose's contact report.
    pub body_a: usize,
    /// Index of the second body within this pose's contact report.
    pub body_b: usize,
    /// Owner of the first body.
    pub node_a: NodeId,
    /// Owner of the second body.
    pub node_b: NodeId,
    /// Contact occurrence label of the first body, when available.
    pub label_a: Option<String>,
    /// Contact occurrence label of the second body, when available.
    pub label_b: Option<String>,
    /// Whether either body's owner is the other's direct child via an authored joint.
    pub is_direct_joint_neighbor: bool,
    /// Measured minimum surface distance in meters, or a zero lower bound for containment
    /// when the contact audit reports no surface distance.
    pub min_surface_distance_m: f64,
    /// The sampled contact classification, always [`ContactClassification::Intersecting`].
    pub classification: ContactClassification,
}

/// Results and coverage of a discrete kinematic sweep.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KinematicSweepReport {
    /// The sweep's coverage, always [`SweepCoverage::Sampled`].
    pub coverage: SweepCoverage,
    /// Whether the sweep completed without non-exempted intersections.
    pub passed: bool,
    /// Whether a limit, missing range, or unresolved contact left results incomplete.
    pub incomplete: bool,
    /// The first diagnostic explaining incomplete results.
    pub incomplete_reason: Option<String>,
    /// Names of movable joints in scene node order, including joints with no sampled range.
    pub movable_joints: Vec<String>,
    /// Configured number of samples in each single-joint grid.
    pub samples_per_joint: usize,
    /// Largest spacing in radians among the single-joint angular grids evaluated.
    pub max_step_rad: Option<f64>,
    /// Largest spacing in meters among the single-joint prismatic grids evaluated.
    pub max_step_m: Option<f64>,
    /// Number of completed pose evaluations, including any repeated grid values.
    pub pose_evaluations: usize,
    /// Intersections retained by contact analysis, including exempted joint neighbors.
    pub collisions: Vec<KinematicSweepCollision>,
}

/// Checks the authored rest pose and discrete samples of movable joints for intersections.
///
/// Bounded joints include both limits. Continuous and unbounded revolute joints cover one
/// revolution without repeating its endpoint. A prismatic joint without limits leaves the
/// report incomplete. Pair grids use the first, middle, and last samples of each joint
/// where available. Single-joint and pair grids leave all other joints at zero.
///
/// The pose count and pose storage are admitted before any pose is evaluated. Contact
/// limits apply at each sample, and missing intersection details leave the report incomplete.
/// Use the report to assess the sampled poses. Motion between samples is outside its coverage.
///
/// # Errors
///
/// Returns an error for invalid configuration or scene data, a pose that cannot be evaluated,
/// or cancellation.
pub fn analyze_kinematic_sweep(
    scene: &Scene,
    config: &KinematicSweepConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<KinematicSweepReport, EvalError> {
    check_cancelled(cancellation)?;
    let samples = config.samples_per_joint;
    if !(2..=33).contains(&samples) || config.max_pose_evaluations == 0 {
        return Err(EvalError::InvalidData(
            "kinematic sweep requires 2..=33 samples per joint and at least one pose evaluation",
        ));
    }
    let meters_per_unit = contact::validate(scene, &config.contacts)?;
    validate_joint_scene(scene, cancellation)?;

    let mut report = KinematicSweepReport {
        coverage: SweepCoverage::Sampled,
        passed: true,
        incomplete: false,
        incomplete_reason: None,
        movable_joints: Vec::new(),
        samples_per_joint: samples,
        max_step_rad: None,
        max_step_m: None,
        pose_evaluations: 0,
        collisions: Vec::new(),
    };
    let grids = joint_grids(scene, &mut report, meters_per_unit, cancellation)?;
    let pair_cap = if config.check_pairs && report.movable_joints.len() <= 4 {
        config.max_joint_pairs
    } else {
        0
    };
    let pairs = || joint_pairs(&grids).take(pair_cap);
    let pair_samples = samples.min(3);
    let planned = grids.len().checked_mul(samples).and_then(|singles| {
        // At most six pairs can contribute, each with up to nine combinations.
        singles.checked_add(1 + pairs().count() * pair_samples * pair_samples)
    });
    if planned.is_none_or(|count| count > config.max_pose_evaluations) {
        let count = planned.map_or_else(|| "overflowed".into(), |count| count.to_string());
        report.reject_admission(format!(
            "planned pose count ({count}) exceeds max_pose_evaluations ({})",
            config.max_pose_evaluations
        ));
        return Ok(report);
    }

    let moved_joints = if pairs().next().is_some() {
        2
    } else {
        grids.len().min(1)
    };
    let pose_bytes = crate::pose_memory::pose_bytes(scene, cancellation, "kinematic sweep pose")?;
    let pose_bytes = pose_bytes.saturating_add(moved_joints * size_of::<(usize, [[f64; 4]; 4])>());
    let Some(contact_bytes) = config.contacts.max_memory_bytes.checked_sub(pose_bytes) else {
        report.reject_admission(format!(
            "joint pose needs {pose_bytes} bytes, exceeding the contact audit memory budget"
        ));
        return Ok(report);
    };
    for (index, grid) in grids.iter().enumerate() {
        checkpoint(cancellation, index)?;
        let largest = if grid.kind == KinematicJointKind::Prismatic {
            &mut report.max_step_m
        } else {
            &mut report.max_step_rad
        };
        let step = grid.step();
        if !step.is_finite() {
            return Err(EvalError::NonFinite("kinematic sweep step"));
        }
        *largest = Some(largest.map_or(step, |current| current.max(step)));
    }

    let mut pose = ScenePose::default();
    let mut sample = |values| {
        check_cancelled(cancellation)?;
        evaluate_joint_pose_into(scene, &values, meters_per_unit, &mut pose, cancellation)?;
        let analysis = contact::analyze_pose_contacts_with_memory(
            scene,
            &pose,
            &config.contacts,
            contact_bytes,
            cancellation,
        )?;
        report.pose_evaluations += 1;
        report.record_contacts(
            scene,
            &values,
            &analysis.report,
            config.exempt_direct_joint_neighbors,
            cancellation,
        )
    };
    sample(BTreeMap::new())?;
    for grid in &grids {
        for index in 0..samples {
            sample(BTreeMap::from([(grid.name, grid.sample(index))]))?;
        }
    }
    let coarse = &[0, samples / 2, samples - 1][..pair_samples];
    for (a, b) in pairs() {
        for &left in coarse {
            for &right in coarse {
                sample(BTreeMap::from([
                    (a.name, a.sample(left)),
                    (b.name, b.sample(right)),
                ]))?;
            }
        }
    }
    check_cancelled(cancellation)?;
    Ok(report)
}

struct JointGrid<'a> {
    name: &'a str,
    kind: KinematicJointKind,
    lower: f64,
    upper: f64,
    intervals: usize,
}

impl JointGrid<'_> {
    fn step(&self) -> f64 {
        let intervals = self.intervals as f64;
        let span = self.upper - self.lower;
        if span.is_finite() {
            span / intervals
        } else {
            self.upper / intervals - self.lower / intervals
        }
    }

    fn sample(&self, index: usize) -> f64 {
        if index == 0 {
            return self.lower;
        }
        if index == self.intervals {
            return self.upper;
        }
        let fraction = index as f64 / self.intervals as f64;
        let span = self.upper - self.lower;
        let q = if span.is_finite() {
            span.mul_add(fraction, self.lower)
        } else {
            (1.0 - fraction) * self.lower + fraction * self.upper
        };
        q.clamp(self.lower, self.upper)
    }
}

fn joint_grids<'a>(
    scene: &'a Scene,
    report: &mut KinematicSweepReport,
    meters_per_unit: f64,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<JointGrid<'a>>, EvalError> {
    let mut grids = Vec::new();
    for (index, node) in scene.nodes.iter().enumerate() {
        checkpoint(cancellation, index)?;
        let Some(joint) = &node.joint else {
            continue;
        };
        match joint.kind {
            KinematicJointKind::Fixed => continue,
            KinematicJointKind::Revolute
            | KinematicJointKind::Continuous
            | KinematicJointKind::Prismatic => (),
            _ => return Err(EvalError::Unsupported("kinematic joint kind")),
        }
        report.movable_joints.try_reserve(1)?;
        report.movable_joints.push(joint.name.clone());
        let (lower, upper, intervals) = match joint.limits {
            Some(limits) if joint.kind == KinematicJointKind::Prismatic => (
                limits.lower * meters_per_unit,
                limits.upper * meters_per_unit,
                report.samples_per_joint - 1,
            ),
            Some(limits) => (limits.lower, limits.upper, report.samples_per_joint - 1),
            None if joint.kind == KinematicJointKind::Prismatic => {
                report.mark_incomplete(|| format!("prismatic joint {} has no limits", joint.name));
                continue;
            }
            None => (-PI, PI, report.samples_per_joint),
        };
        grids.try_reserve(1)?;
        grids.push(JointGrid {
            name: &joint.name,
            kind: joint.kind,
            lower,
            upper,
            intervals,
        });
    }
    check_cancelled(cancellation)?;
    Ok(grids)
}

fn joint_pairs<'a, 'scene>(
    grids: &'a [JointGrid<'scene>],
) -> impl Iterator<Item = (&'a JointGrid<'scene>, &'a JointGrid<'scene>)> {
    grids
        .iter()
        .enumerate()
        .flat_map(|(index, a)| grids[index + 1..].iter().map(move |b| (a, b)))
}

impl KinematicSweepReport {
    fn mark_incomplete(&mut self, reason: impl FnOnce() -> String) {
        self.passed = false;
        self.incomplete = true;
        self.incomplete_reason.get_or_insert_with(reason);
    }

    fn reject_admission(&mut self, reason: String) {
        let earlier = self.incomplete_reason.take();
        self.mark_incomplete(|| match earlier {
            Some(earlier) => format!("{reason}. {earlier}"),
            None => reason,
        });
    }

    fn record_contacts(
        &mut self,
        scene: &Scene,
        values: &BTreeMap<&str, f64>,
        contacts: &ContactAuditReport,
        exempt_neighbors: bool,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        if !contacts.incomplete && contacts.status_counts.intersecting == 0 {
            return Ok(());
        }
        let label = pose_label(values);
        if contacts.incomplete {
            self.mark_incomplete(|| format!("contact audit incomplete at {label}"));
        }
        let mut retained = 0;
        for (index, pair) in contacts.pairs.iter().enumerate() {
            checkpoint(cancellation, index)?;
            if pair.classification != ContactClassification::Intersecting {
                break;
            }
            retained += 1;
            let (Some(a), Some(b)) = (
                contacts.bodies[pair.body_a].node,
                contacts.bodies[pair.body_b].node,
            ) else {
                self.mark_incomplete(|| {
                    format!("intersecting contact bodies lack an owning node at {label}")
                });
                continue;
            };
            let node_a = robotics_geometry_parent(&scene[a]).unwrap_or(a);
            let node_b = robotics_geometry_parent(&scene[b]).unwrap_or(b);
            let is_direct_joint_neighbor =
                direct_joint(scene, node_a, node_b) || direct_joint(scene, node_b, node_a);
            self.passed &= pair.exempted_mating || (exempt_neighbors && is_direct_joint_neighbor);
            self.collisions.try_reserve(1)?;
            self.collisions.push(KinematicSweepCollision {
                pose_label: label.clone(),
                joint_values: values.iter().map(|(&name, &q)| (name.into(), q)).collect(),
                body_a: pair.body_a,
                body_b: pair.body_b,
                node_a,
                node_b,
                label_a: contacts.body_label(pair.body_a).map(str::to_owned),
                label_b: contacts.body_label(pair.body_b).map(str::to_owned),
                is_direct_joint_neighbor,
                min_surface_distance_m: pair.min_surface_distance_m.unwrap_or(0.0),
                classification: pair.classification,
            });
        }
        if retained < contacts.status_counts.intersecting {
            self.mark_incomplete(|| {
                format!("contact audit omitted intersection details at {label}")
            });
        }
        Ok(())
    }
}

fn direct_joint(scene: &Scene, child: NodeId, parent: NodeId) -> bool {
    scene[child].parent == Some(parent) && scene[child].joint.is_some()
}

fn pose_label(values: &BTreeMap<&str, f64>) -> String {
    if values.is_empty() {
        return "rest".into();
    }
    let mut label = String::new();
    for (name, q) in values {
        if !label.is_empty() {
            label.push(',');
        }
        write!(label, "{name}={q:.4}").expect("writing to String succeeds");
    }
    label
}
