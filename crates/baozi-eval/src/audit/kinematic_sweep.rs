use std::{collections::BTreeMap, f64::consts::PI, fmt::Write};

use baozi_core::{CancellationToken, KinematicJointKind, MetadataValue, NodeId, Scene};

use crate::pose::{JointCouplings, evaluate_joint_pose_into, prismatic_axis, validate_joint_scene};
use crate::{EvalError, ScenePose, check_cancelled, checkpoint};

use super::{
    ColliderProxySealsCavity, ContactAnalysis, ContactAuditConfig, ContactClassification,
    ContactPairReport, contact,
};

const DIAGNOSTIC_LABEL_BYTES: usize = 128;
const INTERSECTION_MESSAGE_BYTES: usize = 512;

mod diagnostics;
mod halton;
pub(super) mod movement;
mod pose_label;

use movement::are_direct_joint_neighbors;
use pose_label::PoseLabel;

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
    /// Number of samples per movable joint in Cartesian grids, in `2..=256`. Defaults to nine.
    pub samples_per_joint: usize,
    /// Samples joint combinations, using pair grids for two axes and Halton sampling for more.
    /// Enabled by default.
    pub check_pairs: bool,
    /// Maximum number of pairs for the two-axis grid. Defaults to six.
    pub max_joint_pairs: usize,
    /// Maximum number of pose evaluations to admit, including rest. Defaults to 256.
    pub max_pose_evaluations: usize,
    /// Allows direct parent-child joint neighbors to intersect while retaining their evidence.
    /// Disabled by default.
    pub exempt_direct_joint_neighbors: bool,
    /// Contact tolerances and mating exemptions, with memory shared by the sweep and each audit.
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
    /// The first confirmed non-exempt intersection, even if the sweep is incomplete or its
    /// collision records are truncated. Includes the pose and authored body names when available.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub intersection_message: Option<String>,
    /// Names of independent movable joints in scene order, including joints without a range.
    /// Admission failures can leave this empty.
    pub movable_joints: Vec<String>,
    /// Configured samples per joint for Cartesian grids. Hybrid sweeps sample each axis three times before Halton sampling.
    pub samples_per_joint: usize,
    /// Largest spacing in radians among the single-joint angular grids evaluated.
    pub max_step_rad: Option<f64>,
    /// Largest spacing in meters among the single-joint prismatic grids evaluated.
    pub max_step_m: Option<f64>,
    /// Number of completed pose evaluations, including any repeated grid values.
    pub pose_evaluations: usize,
    /// Number of body pairs exempted by explicit collision filters across all sampled poses.
    #[cfg_attr(feature = "serde", serde(default))]
    pub filtered_pairs: u64,
    /// Intersections retained by contact analysis, including exempted joint neighbors.
    pub collisions: Vec<KinematicSweepCollision>,
    /// The first sampled pose with a confirmed proxy-only intersection and its witness.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub collider_proxy_seals_cavity: Option<ColliderProxySealsCavity>,
}

/// Checks the authored rest pose and discrete samples of movable joints for intersections.
///
/// Mimic joints follow their leader at every pose. With up to two independent joints, single
/// and pair grids retain the authored zero pose and the existing bounded grids or one revolution
/// without repeating its endpoint. With three or more and combination checks enabled, the sweep
/// checks rest first, then samples each axis's limits and midpoint with other axes at clamped
/// zero, and a deterministic Halton sequence up to the pose budget. Missing prismatic limits
/// leave the report incomplete. Later poses skip checks between undeformed, unskinned bodies in the
/// same rigid cluster. Each non-fixed joint starts a cluster, and roots share the world cluster.
///
/// The joint pair count, pose count, and sampling storage are admitted before evaluating poses.
/// Retained intersections share the memory budget with the pose and current contact audit.
/// Contact limits apply at each sample, and missing intersection details leave the report incomplete.
/// A rest-only sweep exposes a warning via [`KinematicSweepReport::no_joints_warning`].
/// Use the report to assess the sampled poses. Motion between samples is outside its coverage.
///
/// # Errors
///
/// Returns an error for invalid configuration or scene data, a pose that cannot be evaluated,
/// or cancellation.
pub fn analyze_kinematic_sweep<'scene>(
    scene: &'scene Scene,
    config: &KinematicSweepConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<KinematicSweepReport, EvalError> {
    check_cancelled(cancellation)?;
    let samples = config.samples_per_joint;
    if !(2..=256).contains(&samples) || config.max_pose_evaluations == 0 {
        return Err(EvalError::InvalidData(
            "kinematic sweep requires 2..=256 samples per joint and at least one pose evaluation",
        ));
    }
    let meters_per_unit = contact::validate(scene, &config.contacts)?;
    validate_joint_scene(scene, cancellation)?;

    let mut report = KinematicSweepReport {
        coverage: SweepCoverage::Sampled,
        passed: true,
        incomplete: false,
        incomplete_reason: None,
        intersection_message: None,
        movable_joints: Vec::new(),
        samples_per_joint: samples,
        max_step_rad: None,
        max_step_m: None,
        pose_evaluations: 0,
        filtered_pairs: 0,
        collisions: Vec::new(),
        collider_proxy_seals_cavity: None,
    };
    for (key, reason) in [
        (
            "baozi.robotics.collision_omitted",
            "source robotics collision geometry was omitted during import",
        ),
        (
            "baozi.usd.physics_omitted",
            "source OpenUSD physics was omitted during import",
        ),
    ] {
        if scene.metadata.get(key) == Some(&MetadataValue::Bool(true)) {
            report.mark_incomplete(|| reason.into());
            return Ok(report);
        }
    }

    let storage = joint_storage(scene, cancellation)?;
    let hybrid = config.check_pairs && storage.movable >= 3;
    let sampled_pairs = if config.check_pairs && !hybrid {
        let requested = pair_count(storage.movable);
        if requested > config.max_joint_pairs as u128 {
            report.mark_incomplete(|| {
                format!(
                    "requested joint pair count ({requested}) exceeds max_joint_pairs ({})",
                    config.max_joint_pairs
                )
            });
            return Ok(report);
        }
        pair_count(storage.grids)
    } else {
        0
    };
    let pair_samples = samples.min(3);
    let single_samples = if hybrid { 3 } else { samples };
    let planned = 1
        + storage.grids as u128 * single_samples as u128
        + sampled_pairs * (pair_samples * pair_samples) as u128;
    if planned > config.max_pose_evaluations as u128 {
        report.mark_incomplete(|| {
            format!(
                "planned pose count ({planned}) exceeds max_pose_evaluations ({})",
                config.max_pose_evaluations
            )
        });
        return Ok(report);
    }

    let sample_bytes = if hybrid {
        storage.grids.saturating_mul(halton::BYTES_PER_AXIS)
    } else {
        0
    };
    let Some(storage_bytes) = storage
        .bytes
        .and_then(|bytes| bytes.checked_add(sample_bytes))
        .and_then(|bytes| config.contacts.max_memory_bytes.checked_sub(bytes))
    else {
        report.mark_incomplete(|| {
            "joint names and sample grids exceed the contact audit memory budget".into()
        });
        return Ok(report);
    };
    let moved_joints = if hybrid {
        storage.grids
    } else if sampled_pairs > 0 {
        2
    } else {
        storage.grids.min(1)
    };
    let pose_bytes = crate::pose_memory::pose_bytes(scene, cancellation, "kinematic sweep pose")?;
    let pose_bytes = pose_bytes.saturating_add(
        (moved_joints + storage.followers).saturating_mul(size_of::<(usize, [[f64; 4]; 4])>()),
    );
    let Some(mut contact_bytes) = storage_bytes.checked_sub(pose_bytes) else {
        report.mark_incomplete(|| format!(
            "joint pose needs {pose_bytes} bytes, exceeding the remaining contact audit memory budget"
        ));
        return Ok(report);
    };
    contact_bytes = contact_bytes.saturating_sub(INTERSECTION_MESSAGE_BYTES);

    let grids = joint_grids(scene, &mut report, &storage, meters_per_unit, cancellation)?;
    for (index, grid) in grids.iter().enumerate() {
        checkpoint(cancellation, index)?;
        let largest = if grid.kind == KinematicJointKind::Prismatic {
            &mut report.max_step_m
        } else {
            &mut report.max_step_rad
        };
        let step = grid.step(if hybrid { 2 } else { grid.intervals });
        if !step.is_finite() {
            return Err(EvalError::NonFinite("kinematic sweep step"));
        }
        *largest = Some(largest.map_or(step, |current| current.max(step)));
    }

    let mut pose = ScenePose::default();
    let mut couplings = JointCouplings::new(scene, cancellation)?;
    let mut rigid_clusters = None;
    let mut sampled_state = Vec::new();
    if storage.followers != 0 {
        sampled_state.try_reserve_exact(storage.followers + moved_joints)?;
    }
    let mut sample = |values: &[(&'scene str, f64)]| -> Result<bool, EvalError> {
        check_cancelled(cancellation)?;
        let at_rest = report.pose_evaluations == 0;
        if !at_rest && rigid_clusters.is_none() {
            // Build clusters after the rest audit and charge only the retained table thereafter.
            let over_budget = "rigid clusters exceed the contact audit memory budget";
            if movement::traversal_bytes(scene).is_none_or(|bytes| bytes > contact_bytes) {
                report.mark_incomplete(|| over_budget.into());
                return Ok(false);
            }
            let clusters = movement::rigid_clusters(scene, cancellation)?;
            let bytes = clusters.capacity() * size_of::<movement::RigidClusterId>();
            let Some(remaining) = contact_bytes.checked_sub(bytes) else {
                report.mark_incomplete(|| over_budget.into());
                return Ok(false);
            };
            contact_bytes = remaining;
            rigid_clusters = Some(clusters);
        }
        evaluate_joint_pose_into(
            scene,
            values.len(),
            |name| {
                values
                    .iter()
                    .find_map(|&(joint, q)| (name == joint).then_some(q))
            },
            meters_per_unit,
            &mut pose,
            &mut couplings,
            cancellation,
        )?;
        let mut intersection = None;
        let mut observe = |pair: &ContactPairReport, nodes| {
            if intersection.is_none()
                && !pair.exempted_mating
                && !(config.exempt_direct_joint_neighbors
                    && are_direct_joint_neighbors(scene, nodes, cancellation)?)
            {
                intersection = Some(Intersection {
                    bodies: [pair.body_a, pair.body_b],
                    distance: pair.min_surface_distance_m,
                });
            }
            Ok(())
        };
        let observer = report
            .intersection_message
            .is_none()
            .then_some(&mut observe as &mut contact::IntersectionObserver<'_>);
        let mut analysis = contact::analyze_pose_contacts_with_memory(
            scene,
            &pose,
            &config.contacts,
            (contact_bytes, rigid_clusters.as_deref()),
            observer,
            report.collider_proxy_seals_cavity.is_none(),
            cancellation,
        )?;
        if let Some(mut cavity) = analysis.report.collider_proxy_seals_cavity.take() {
            cavity.pose_index = Some(report.pose_evaluations);
            report.collider_proxy_seals_cavity = Some(cavity);
        }
        report.pose_evaluations += 1;
        report.filtered_pairs = report
            .filtered_pairs
            .saturating_add(analysis.report.filtered_pairs);
        if !analysis.report.incomplete && analysis.report.status_counts.intersecting == 0 {
            return Ok(true);
        }
        let available = contact_bytes.saturating_sub(analysis.bytes().unwrap_or(usize::MAX));
        let mut record_bytes = available;
        let sampled_values = if storage.followers == 0 {
            values
        } else {
            sampled_state.clear();
            sampled_state.extend_from_slice(values);
            sampled_state.extend(couplings.followers(scene));
            sampled_state.sort_unstable_by_key(|&(name, _)| name);
            &sampled_state
        };
        let can_continue = report.record_contacts(
            scene,
            PoseLabel::new(sampled_values, at_rest),
            &analysis,
            intersection,
            &mut record_bytes,
            cancellation,
        )?;
        contact_bytes -= available - record_bytes;
        Ok(can_continue)
    };
    'sweep: {
        if !sample(&[])? {
            break 'sweep;
        }
        if hybrid && !grids.is_empty() {
            halton::sample(
                &grids,
                config.max_pose_evaluations - 1,
                &mut sample,
                cancellation,
            )?;
            break 'sweep;
        }
        for grid in &grids {
            for index in 0..samples {
                if !sample(&[(grid.name, grid.sample(index))])? {
                    break 'sweep;
                }
            }
        }
        if sampled_pairs > 0 {
            let coarse = &[0, samples / 2, samples - 1][..pair_samples];
            for (a, b) in joint_pairs(&grids) {
                // Keep pair labels in name order while sampling combinations in scene order.
                for &left in coarse {
                    for &right in coarse {
                        let mut values = [(a.name, a.sample(left)), (b.name, b.sample(right))];
                        if a.name > b.name {
                            values.swap(0, 1);
                        }
                        if !sample(&values)? {
                            break 'sweep;
                        }
                    }
                }
            }
        }
    }
    check_cancelled(cancellation)?;
    Ok(report)
}

fn pair_count(joints: usize) -> u128 {
    joints as u128 * joints.saturating_sub(1) as u128 / 2
}

struct JointStorage {
    movable: usize,
    followers: usize,
    grids: usize,
    bytes: Option<usize>,
}

fn joint_storage(
    scene: &Scene,
    cancellation: Option<&CancellationToken>,
) -> Result<JointStorage, EvalError> {
    let mut storage = JointStorage {
        movable: 0,
        followers: 0,
        grids: 0,
        bytes: Some(0),
    };
    for (index, node) in scene.nodes.iter().enumerate() {
        checkpoint(cancellation, index)?;
        let Some(joint) = &node.joint else {
            continue;
        };
        if joint.mimic.is_some() {
            storage.followers += 1;
            continue;
        }
        let has_grid = match joint.kind {
            KinematicJointKind::Fixed => continue,
            KinematicJointKind::Continuous | KinematicJointKind::Revolute => true,
            KinematicJointKind::Prismatic => joint.limits.is_some(),
            _ => return Err(EvalError::Unsupported("kinematic joint kind")),
        };
        storage.movable += 1;
        storage.grids += usize::from(has_grid);
        let overhead = size_of::<String>() + usize::from(has_grid) * size_of::<JointGrid<'_>>();
        storage.bytes = storage
            .bytes
            .and_then(|bytes| bytes.checked_add(overhead)?.checked_add(joint.name.len()));
    }
    if storage.followers != 0 {
        storage.bytes = storage.bytes.and_then(|bytes| {
            bytes.checked_add(
                scene
                    .nodes
                    .len()
                    .checked_mul(JointCouplings::BYTES_PER_NODE + size_of::<(&str, f64)>())?,
            )
        });
    }
    check_cancelled(cancellation)?;
    Ok(storage)
}

struct JointGrid<'a> {
    name: &'a str,
    kind: KinematicJointKind,
    lower: f64,
    upper: f64,
    intervals: usize,
}

impl JointGrid<'_> {
    fn step(&self, intervals: usize) -> f64 {
        let intervals = intervals as f64;
        let span = self.upper - self.lower;
        if span.is_finite() {
            span / intervals
        } else {
            self.upper / intervals - self.lower / intervals
        }
    }

    fn sample(&self, index: usize) -> f64 {
        self.at_fraction(index as f64 / self.intervals as f64)
    }

    fn at_fraction(&self, fraction: f64) -> f64 {
        if fraction == 0.0 {
            return self.lower;
        }
        if fraction == 1.0 {
            return self.upper;
        }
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
    storage: &JointStorage,
    meters_per_unit: f64,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<JointGrid<'a>>, EvalError> {
    let mut grids = Vec::new();
    grids.try_reserve_exact(storage.grids)?;
    report.movable_joints.try_reserve_exact(storage.movable)?;
    for (index, node) in scene.nodes.iter().enumerate() {
        checkpoint(cancellation, index)?;
        let Some(joint) = &node.joint else {
            continue;
        };
        if joint.kind == KinematicJointKind::Fixed || joint.mimic.is_some() {
            continue;
        }
        report.movable_joints.push(copy_text(&joint.name)?);
        let (lower, upper, intervals) = match joint.limits {
            Some(limits) if joint.kind == KinematicJointKind::Prismatic => {
                let (_, scale) =
                    prismatic_axis(scene, node, joint.axis, meters_per_unit, cancellation)?;
                (
                    limits.lower * scale,
                    limits.upper * scale,
                    report.samples_per_joint - 1,
                )
            }
            Some(limits) => (limits.lower, limits.upper, report.samples_per_joint - 1),
            None if joint.kind == KinematicJointKind::Prismatic => {
                report.mark_incomplete(|| {
                    if joint.name.len() <= DIAGNOSTIC_LABEL_BYTES {
                        format!("prismatic joint {} has no limits", joint.name)
                    } else {
                        "a prismatic joint has no limits".into()
                    }
                });
                continue;
            }
            None => (-PI, PI, report.samples_per_joint),
        };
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

struct Intersection {
    bodies: [usize; 2],
    distance: Option<f64>,
}

impl KinematicSweepReport {
    fn mark_incomplete(&mut self, reason: impl FnOnce() -> String) {
        self.passed = false;
        self.incomplete = true;
        self.incomplete_reason.get_or_insert_with(reason);
    }

    fn record_contacts(
        &mut self,
        scene: &Scene,
        label: PoseLabel<'_>,
        analysis: &ContactAnalysis,
        intersection: Option<Intersection>,
        remaining: &mut usize,
        cancellation: Option<&CancellationToken>,
    ) -> Result<bool, EvalError> {
        let contacts = &analysis.report;
        let values = label.values;
        let diagnostic_label = label.diagnostic();
        let label_bytes = label.bytes();
        if let Some(Intersection {
            bodies: [a, b],
            distance,
        }) = intersection
        {
            let a = contact::diagnostic_body_label(scene, contacts, a, cancellation)?;
            let b = contact::diagnostic_body_label(scene, contacts, b, cancellation)?;
            let mut message = String::new();
            message.try_reserve_exact(INTERSECTION_MESSAGE_BYTES)?;
            write!(
                message,
                "Kinematic sweep found an intersection at {diagnostic_label}: "
            )
            .expect("writing to String succeeds");
            contact::write_intersection(&mut message, [a, b], distance)
                .expect("writing to String succeeds");
            self.intersection_message = Some(message);
            self.passed = false;
        }
        if contacts.incomplete {
            self.mark_incomplete(|| {
                format!(
                    "contact audit incomplete at {diagnostic_label}: {}",
                    analysis.incomplete_details()
                )
            });
        }
        // Allow for spare slots and bookkeeping in the BTreeMap as well as key bytes.
        let map_bytes = values.len().div_ceil(4).saturating_mul(512);
        let payload_bytes = label_bytes.and_then(|bytes| {
            values
                .iter()
                .try_fold(bytes.checked_add(map_bytes)?, |bytes, (name, _)| {
                    bytes.checked_add(name.len())
                })
        });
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
                    format!("intersecting contact bodies lack an owning node at {diagnostic_label}")
                });
                continue;
            };
            let node_a = contact::link_owner(scene, a, || check_cancelled(cancellation))?;
            let node_b = contact::link_owner(scene, b, || check_cancelled(cancellation))?;
            let is_direct_joint_neighbor =
                are_direct_joint_neighbors(scene, [Some(node_a), Some(node_b)], cancellation)?;
            let [label_a, label_b] = contacts.pair_labels(pair);
            let bytes = payload_bytes.and_then(|bytes| {
                bytes
                    .checked_add(label_a.map_or(0, str::len))?
                    .checked_add(label_b.map_or(0, str::len))
            });
            if !self.reserve_collision(bytes, remaining)? {
                let reason =
                    "kinematic sweep collision records exceed the contact audit memory budget";
                let earlier = self.incomplete_reason.take();
                self.mark_incomplete(|| match earlier {
                    Some(earlier) => format!("{reason}. {earlier}"),
                    None => reason.into(),
                });
                return Ok(false);
            }
            let mut pose_label = String::new();
            pose_label.try_reserve_exact(label_bytes.expect("label bytes were admitted"))?;
            write!(pose_label, "{label}").expect("writing to String succeeds");
            let mut joint_values = BTreeMap::new();
            for &(name, q) in values {
                joint_values.insert(copy_text(name)?, q);
            }
            self.collisions.push(KinematicSweepCollision {
                pose_label,
                joint_values,
                body_a: pair.body_a,
                body_b: pair.body_b,
                node_a,
                node_b,
                label_a: label_a.map(copy_text).transpose()?,
                label_b: label_b.map(copy_text).transpose()?,
                is_direct_joint_neighbor,
                min_surface_distance_m: pair.min_surface_distance_m.unwrap_or(0.0),
                classification: pair.classification,
            });
        }
        if retained < contacts.status_counts.intersecting {
            self.mark_incomplete(|| {
                format!("contact audit omitted intersection details at {diagnostic_label}")
            });
        }
        Ok(true)
    }

    fn reserve_collision(
        &mut self,
        payload_bytes: Option<usize>,
        remaining: &mut usize,
    ) -> Result<bool, EvalError> {
        let Some(available) = payload_bytes.and_then(|bytes| remaining.checked_sub(bytes)) else {
            return Ok(false);
        };
        let size = size_of::<KinematicSweepCollision>();
        let capacity = self.collisions.capacity();
        if self.collisions.len() == capacity {
            // A reallocation can briefly hold both buffers. Charge the whole replacement
            // against the remaining budget before releasing the old capacity.
            let target = (available / size).min(capacity.saturating_mul(2).max(1));
            if target <= capacity {
                return Ok(false);
            }
            self.collisions.try_reserve_exact(target - capacity)?;
        }
        *remaining = available - (self.collisions.capacity() - capacity) * size;
        Ok(true)
    }
}

fn copy_text(source: &str) -> Result<String, EvalError> {
    let mut text = String::new();
    text.try_reserve_exact(source.len())?;
    text.push_str(source);
    Ok(text)
}
