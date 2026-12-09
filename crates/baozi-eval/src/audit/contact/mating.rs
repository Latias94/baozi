mod frame;
mod metadata;
mod polygons;

use baozi_core::{MetadataValue, NodeId, Scene};

use crate::WidePose;

use super::ContactAuditConfig;
use super::control::{Stop, Work, WorkResult, sort};
use super::distance::{Closest, Witness};
use super::extract::Body;
use super::report::{ContactBody, ContactClassification, ContactDiagnostics};
use super::tri_tri::Triangle;
use frame::{LocalFrame, WorldFrame};
use metadata::{Declaration, Leaves, as_map};

const KEY: &str = "baozi_mating_relations_v1";

/// An optional, bounded leaf-to-leaf mating declaration.
///
/// Positions, tangent axes, and footprint coordinates are in the reference node's local frame.
/// The local normal and tangent axes must form an orthonormal basis.
/// The expected normal gap and the allowed band are always in world meters.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactMatingExemption {
    /// Exact leaf nodes allowed on the target side.
    pub target_leaf_nodes: Vec<NodeId>,
    /// Exact leaf nodes allowed on the child side.
    pub child_leaf_nodes: Vec<NodeId>,
    /// Node defining the sampled mating frame.
    pub reference_node: NodeId,
    /// Point on the target mating surface in the reference frame.
    pub plane_point_local: [f64; 3],
    /// Unit normal pointing from the target toward the child.
    pub plane_normal_local: [f64; 3],
    /// Unit tangent for the first footprint coordinate.
    pub u_axis_local: [f64; 3],
    /// Unit tangent perpendicular to U and the normal for the second footprint coordinate.
    pub v_axis_local: [f64; 3],
    /// Lower UV limits of the mating footprint.
    pub footprint_min_uv: [f64; 2],
    /// Upper UV limits of the mating footprint.
    pub footprint_max_uv: [f64; 2],
    /// Authored normal gap in meters. A negative declaration can never exempt a pair.
    pub expected_gap_meters: f64,
    /// Tolerance for both the plane band and footprint border, in world meters.
    pub band_tolerance_meters: f64,
    /// Optional caller label.
    pub label: Option<String>,
}

const TARGET: u8 = 1;
const CHILD: u8 = 2;

#[derive(Clone, Copy)]
struct Membership {
    node: NodeId,
    relation: usize,
    sides: u8,
}

impl Membership {
    fn key(&self) -> (NodeId, usize) {
        (self.node, self.relation)
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    relation: usize,
    flip: bool,
    proof_radius: f64,
}

#[derive(PartialEq, Eq)]
enum Freshness {
    Explicit,
    Unobserved,
    Mismatch,
    Unresolved,
    Matched,
}

struct Relation {
    frame: WorldFrame,
    freshness: Freshness,
}

impl Relation {
    fn observe_mismatch(&mut self) {
        if self.freshness == Freshness::Unobserved {
            self.freshness = Freshness::Mismatch;
        }
    }
}

#[derive(Default)]
struct MatingWork(usize);

impl MatingWork {
    fn charge(&mut self, steps: usize) -> WorkResult<()> {
        self.0 = self.0.checked_sub(steps).ok_or(Stop::Budget)?;
        Ok(())
    }

    fn step(&mut self, work: &mut Work<'_>) -> WorkResult<()> {
        work.step()?;
        self.charge(1)
    }

    fn partition_point<T>(
        &mut self,
        items: &[T],
        before: impl Fn(&T) -> bool,
        work: &mut Work<'_>,
    ) -> WorkResult<usize> {
        let (mut lower, mut upper) = (0, items.len());
        while lower < upper {
            self.step(work)?;
            let middle = lower + (upper - lower) / 2;
            if before(&items[middle]) {
                lower = middle + 1;
            } else {
                upper = middle;
            }
        }
        Ok(lower)
    }

    fn memberships<'a>(
        &mut self,
        memberships: &'a [Membership],
        node: NodeId,
        work: &mut Work<'_>,
    ) -> WorkResult<&'a [Membership]> {
        let start = self.partition_point(memberships, |entry| entry.node < node, work)?;
        let rest = &memberships[start..];
        let count = self.partition_point(rest, |entry| entry.node == node, work)?;
        Ok(&rest[..count])
    }
}

#[derive(Default)]
pub(super) struct Relations {
    frames: Vec<Relation>,
    memberships: Vec<Membership>,
    candidates: Vec<Candidate>,
    budget: MatingWork,
    tracking_budget: MatingWork,
    budget_exceeded: bool,
    tracking_limited: bool,
}

impl Relations {
    pub(super) fn load(
        scene: &Scene,
        wide: &WidePose<'_>,
        config: &ContactAuditConfig,
        units: f64,
        diagnostics: &mut ContactDiagnostics,
        work: &mut Work<'_>,
    ) -> WorkResult<Self> {
        let result = work.transaction(|work| {
            let mut relations = Self {
                // Match the scale of the physical work cap with an independent allowance.
                budget: MatingWork(config.max_triangle_checks),
                tracking_budget: MatingWork(config.max_triangle_checks),
                ..Self::default()
            };
            relations.read_declarations(scene, wide, config, units, diagnostics, work)?;
            relations.build_index(work)?;
            Ok(relations)
        });
        match result {
            Err(Stop::Budget) => Ok(Self {
                budget_exceeded: true,
                ..Self::default()
            }),
            result => result,
        }
    }

    fn read_declarations(
        &mut self,
        scene: &Scene,
        wide: &WidePose<'_>,
        config: &ContactAuditConfig,
        units: f64,
        diagnostics: &mut ContactDiagnostics,
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        for exemption in &config.mating_exemptions {
            self.budget.step(work)?;
            let declaration = LocalFrame::from(exemption)
                .to_world(wide, units)
                .map(|frame| Declaration {
                    frame,
                    leaves: [
                        Leaves::Explicit(&exemption.target_leaf_nodes),
                        Leaves::Explicit(&exemption.child_leaf_nodes),
                    ],
                    polygons: None,
                });
            self.insert(declaration, Freshness::Explicit, scene, diagnostics, work)?;
        }
        if config.read_scene_metadata_exemptions {
            let extras = scene.metadata.get("extras").and_then(as_map);
            for value in [scene.metadata.get(KEY), extras.and_then(|map| map.get(KEY))]
                .into_iter()
                .flatten()
            {
                self.budget.step(work)?;
                let MetadataValue::Array(values) = value else {
                    diagnostics.invalid_mating_exemptions += 1;
                    continue;
                };
                for value in values {
                    self.budget.step(work)?;
                    let declaration = metadata::read(value, wide, units);
                    self.insert(declaration, Freshness::Unobserved, scene, diagnostics, work)?;
                }
            }
        }
        Ok(())
    }

    fn insert(
        &mut self,
        declaration: Option<Declaration<'_>>,
        freshness: Freshness,
        scene: &Scene,
        diagnostics: &mut ContactDiagnostics,
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        let Some(Declaration {
            mut frame,
            leaves,
            polygons,
        }) = declaration
        else {
            diagnostics.invalid_mating_exemptions += 1;
            return Ok(());
        };
        let [targets, children] = leaves.map(Leaves::len);
        if targets == 0 || children == 0 {
            diagnostics.invalid_mating_exemptions += 1;
            return Ok(());
        }
        for leaf in leaves {
            for index in 0..leaf.len() {
                self.budget.step(work)?;
                if leaf.node(index).and_then(|id| scene.node(id)).is_none() {
                    diagnostics.invalid_mating_exemptions += 1;
                    return Ok(());
                }
            }
        }

        if let Some(polygons) = polygons {
            let start = work.bytes;
            let Some(footprint) = polygons::read(polygons, &mut self.budget, work)? else {
                work.bytes = start;
                diagnostics.invalid_mating_exemptions += 1;
                return Ok(());
            };
            frame.footprint = footprint;
        }

        let count = targets.checked_add(children).ok_or(Stop::Budget)?;
        self.budget.charge(count)?;
        work.reserve(&mut self.frames, 1)?;
        work.reserve(&mut self.memberships, count)?;
        let relation = self.frames.len();
        self.frames.push(Relation { frame, freshness });
        for (leaf, sides) in leaves.into_iter().zip([TARGET, CHILD]) {
            for index in 0..leaf.len() {
                work.step()?;
                let node = leaf
                    .node(index)
                    .expect("leaf IDs validated before indexing");
                self.memberships.push(Membership {
                    node,
                    relation,
                    sides,
                });
            }
        }
        Ok(())
    }

    fn build_index(&mut self, work: &mut Work<'_>) -> WorkResult<()> {
        let count = self.memberships.len();
        if count == 0 {
            return Ok(());
        }
        // Heap construction has at most count sift steps. Each removal costs
        // one step plus a sift of at most log2(count) steps.
        self.budget
            .charge(count.saturating_mul(2 + count.ilog2() as usize))?;
        sort(&mut self.memberships, Membership::key, work)?;
        let (mut unique, mut start, mut largest) = (0, 0, 0);
        for read in 0..count {
            self.budget.step(work)?;
            let entry = self.memberships[read];
            if let Some(previous) = self.memberships[..unique].last_mut() {
                if previous.key() == entry.key() {
                    previous.sides |= entry.sides;
                    continue;
                }
                if previous.node != entry.node {
                    start = unique;
                }
            }
            self.memberships[unique] = entry;
            unique += 1;
            largest = largest.max(unique - start);
        }
        self.memberships.truncate(unique);
        self.candidates = work.vec(largest)?;
        Ok(())
    }

    pub(super) fn start_pair(
        &mut self,
        bodies: [ContactBody; 2],
        classification: ContactClassification,
        [distance, contact_tolerance]: [f64; 2],
        diagnostics: &mut ContactDiagnostics,
        work: &mut Work<'_>,
    ) -> WorkResult<Active<'_>> {
        self.candidates.clear();
        if !self.memberships.is_empty()
            && matches!(
                classification,
                ContactClassification::Contact | ContactClassification::NearGap
            )
        {
            match self.collect_candidates(
                bodies,
                classification,
                [distance, contact_tolerance],
                diagnostics,
                work,
            ) {
                Err(Stop::Budget) => {
                    self.budget_exceeded = true;
                    self.candidates.clear();
                }
                result => result?,
            }
        }
        let proof_radius = self
            .candidates
            .iter()
            .map(|c| c.proof_radius)
            .fold(0.0, f64::max);
        Ok(Active {
            relations: self,
            proof_radius,
            classification,
        })
    }

    fn collect_candidates(
        &mut self,
        [a, b]: [ContactBody; 2],
        classification: ContactClassification,
        [distance, contact_tolerance]: [f64; 2],
        diagnostics: &mut ContactDiagnostics,
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        let deformed = a.deformed || b.deformed;
        let mut deformed_eligible = false;
        visit_matches(
            &self.memberships,
            [a.node, b.node],
            &mut self.budget,
            work,
            |index, flip, _, _| {
                let relation = &mut self.frames[index];
                relation.observe_mismatch();
                let frame = &relation.frame;
                if frame.eligible(classification, distance) {
                    if deformed {
                        deformed_eligible = true;
                    } else {
                        self.candidates.push(Candidate {
                            relation: index,
                            flip,
                            proof_radius: frame.proof_radius(
                                classification,
                                contact_tolerance,
                                distance,
                            ),
                        });
                    }
                }
                Ok(())
            },
        )?;
        diagnostics.deformed_mating_pairs += usize::from(deformed_eligible);
        Ok(())
    }

    pub(super) fn observe_non_contact_pair(
        &mut self,
        nodes: [Option<NodeId>; 2],
        bodies: [&Body; 2],
        classification: ContactClassification,
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        if self.tracking_limited
            || self
                .frames
                .last()
                .is_none_or(|last| last.freshness == Freshness::Explicit)
            || matches!(
                classification,
                ContactClassification::Contact | ContactClassification::NearGap
            )
        {
            return Ok(());
        }
        let result = visit_matches(
            &self.memberships,
            nodes,
            &mut self.tracking_budget,
            work,
            |index, _, budget, work| {
                let relation = &mut self.frames[index];
                if classification == ContactClassification::Unknown
                    && matches!(
                        relation.freshness,
                        Freshness::Unobserved | Freshness::Mismatch
                    )
                {
                    relation.freshness = Freshness::Unresolved;
                }
                if relation.freshness == Freshness::Unobserved
                    && (classification == ContactClassification::Intersecting
                        || separated_beyond(bodies, relation.frame.max_gap(), budget, work)?)
                {
                    relation.observe_mismatch();
                }
                Ok(())
            },
        );
        match result {
            Err(Stop::Budget | Stop::TriangleChecks) => {
                self.tracking_limited = true;
                Ok(())
            }
            result => result,
        }
    }

    pub(super) fn finish(
        &self,
        complete: bool,
        diagnostics: &mut ContactDiagnostics,
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        diagnostics.mating_budget_exceeded = self.budget_exceeded || self.tracking_limited;
        if complete && !diagnostics.mating_budget_exceeded {
            for relation in &self.frames {
                work.step()?;
                diagnostics.stale_mating_relations +=
                    usize::from(relation.freshness == Freshness::Mismatch);
            }
        }
        Ok(())
    }
}

fn visit_matches(
    memberships: &[Membership],
    nodes: [Option<NodeId>; 2],
    budget: &mut MatingWork,
    work: &mut Work<'_>,
    mut visit: impl FnMut(usize, bool, &mut MatingWork, &mut Work<'_>) -> WorkResult<()>,
) -> WorkResult<()> {
    let [Some(a), Some(b)] = nodes else {
        return Ok(());
    };
    if a == b {
        return Ok(());
    }
    let a_members = budget.memberships(memberships, a, work)?;
    let b_members = budget.memberships(memberships, b, work)?;
    let swapped = a_members.len() > b_members.len();
    let (shorter, mut longer) = if swapped {
        (b_members, a_members)
    } else {
        (a_members, b_members)
    };
    for entry in shorter {
        budget.step(work)?;
        if longer
            .first()
            .is_some_and(|other| other.relation < entry.relation)
        {
            let index =
                budget.partition_point(longer, |other| other.relation < entry.relation, work)?;
            longer = &longer[index..];
        }
        let Some((other, rest)) = longer.split_first() else {
            break;
        };
        if other.relation != entry.relation {
            continue;
        }
        longer = rest;
        let (a, b) = if swapped {
            (other, entry)
        } else {
            (entry, other)
        };
        let forward = a.sides & TARGET != 0 && b.sides & CHILD != 0;
        let reverse = a.sides & CHILD != 0 && b.sides & TARGET != 0;
        if forward || reverse {
            visit(entry.relation, !forward, budget, work)?;
        }
    }
    Ok(())
}

fn separated_beyond(
    [a, b]: [&Body; 2],
    limit: f64,
    budget: &mut MatingWork,
    work: &Work<'_>,
) -> WorkResult<bool> {
    let Some((a_bounds, b_bounds)) = a.bounds.zip(b.bounds) else {
        return Ok(false);
    };
    if a_bounds.distance_lower(b_bounds) > limit {
        return Ok(true);
    }
    if a.unbounded
        || b.unbounded
        || a.problem.or(b.problem).is_some()
        || a.triangles.is_empty()
        || b.triangles.is_empty()
    {
        return Ok(false);
    }
    // A declared gap can exceed the physical near-gap horizon. Prove that the
    // surfaces are past the band with the optional mating allowance in that case.
    let mut query = Work::new(0, budget.0, work.cancellation);
    let nearest = a
        .tree
        .nearest_pair(&b.tree, [&a.triangles, &b.triangles], limit, &mut query);
    budget.charge(query.triangle_checks)?;
    Ok(matches!(nearest?, Ok(None)))
}

pub(super) struct Active<'a> {
    relations: &'a mut Relations,
    pub(super) proof_radius: f64,
    classification: ContactClassification,
}

impl Active<'_> {
    pub(super) fn is_active(&self) -> bool {
        !self.relations.candidates.is_empty()
    }

    pub(super) fn reject(&mut self) {
        self.relations.candidates.clear();
    }

    pub(super) fn check_candidate(&mut self, work: &mut Work<'_>) -> WorkResult<bool> {
        if !self.is_active() {
            return Ok(false);
        }
        match self.relations.budget.step(work) {
            Ok(()) => Ok(true),
            Err(Stop::Budget) => {
                self.relations.budget_exceeded = true;
                self.reject();
                Ok(false)
            }
            Err(stop) => Err(stop),
        }
    }

    pub(super) fn observe(&mut self, witness: Witness, work: &mut Work<'_>) -> WorkResult<()> {
        self.retain(work, |frame, candidate, budget, work| {
            let pair = if candidate.flip {
                witness.flip()
            } else {
                witness
            };
            frame.matches(pair.a, pair.b, pair.distance, budget, work)
        })
    }

    pub(super) fn observe_features(
        &mut self,
        zone: &Closest,
        [a, b]: [&Triangle; 2],
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        let near_gap = self.classification == ContactClassification::NearGap;
        self.retain(work, |frame, candidate, budget, work| {
            let limit = candidate.proof_radius;
            if zone.lower > limit {
                return Ok(true);
            }
            let (target, child) = if candidate.flip { (b, a) } else { (a, b) };
            let footprint_limit = near_gap.then_some(zone.upper.min(limit));
            if !frame.covers_region(target.points, child.points, limit, footprint_limit) {
                return Ok(false);
            }
            for witness in zone.witnesses(limit) {
                let pair = if candidate.flip {
                    witness.flip()
                } else {
                    witness
                };
                if !frame.matches(pair.a, pair.b, pair.distance, budget, work)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }

    pub(super) fn record_exemption(&mut self, work: &mut Work<'_>) -> WorkResult<()> {
        for candidate in &self.relations.candidates {
            work.step()?;
            let relation = &mut self.relations.frames[candidate.relation];
            if relation.freshness != Freshness::Explicit {
                relation.freshness = Freshness::Matched;
            }
        }
        Ok(())
    }

    fn retain(
        &mut self,
        work: &mut Work<'_>,
        keep: impl Fn(&WorldFrame, Candidate, &mut MatingWork, &mut Work<'_>) -> WorkResult<bool>,
    ) -> WorkResult<()> {
        let mut index = 0;
        while index < self.relations.candidates.len() && self.check_candidate(work)? {
            let candidate = self.relations.candidates[index];
            match keep(
                &self.relations.frames[candidate.relation].frame,
                candidate,
                &mut self.relations.budget,
                work,
            ) {
                Ok(true) => index += 1,
                Ok(false) => {
                    self.relations.candidates.swap_remove(index);
                }
                Err(Stop::Budget) => {
                    self.relations.budget_exceeded = true;
                    self.reject();
                }
                Err(stop) => return Err(stop),
            }
        }
        Ok(())
    }
}
