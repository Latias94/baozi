mod frame;

use baozi_core::{MetadataMap, MetadataValue, NodeId, Scene};

use crate::WidePose;

use super::ContactAuditConfig;
use super::control::{Stop, Work, WorkResult, sort};
use super::distance::{Closest, Witness};
use super::report::{ContactBody, ContactClassification, ContactDiagnostics};
use super::tri_tri::Triangle;
use frame::{LocalFrame, WorldFrame};

const KEY: &str = "baozi_mating_relations_v1";
const DEFAULT_METADATA_BAND_M: f64 = 0.0002;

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
    frames: Vec<WorldFrame>,
    memberships: Vec<Membership>,
    candidates: Vec<Candidate>,
    budget: MatingWork,
    pub(super) budget_exceeded: bool,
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
                .map(|frame| {
                    let leaves = [
                        Leaves::Explicit(&exemption.target_leaf_nodes),
                        Leaves::Explicit(&exemption.child_leaf_nodes),
                    ];
                    (frame, leaves)
                });
            self.insert(declaration, scene, diagnostics, work)?;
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
                    let declaration = as_map(value).and_then(|map| {
                        let frame = read_frame(map)?.to_world(wide, units)?;
                        let target = Leaves::from_metadata(map.get("target_leaf_nodes")?)?;
                        let child = Leaves::from_metadata(map.get("child_leaf_nodes")?)?;
                        Some((frame, [target, child]))
                    });
                    self.insert(declaration, scene, diagnostics, work)?;
                }
            }
        }
        Ok(())
    }

    fn insert(
        &mut self,
        declaration: Option<(WorldFrame, [Leaves<'_>; 2])>,
        scene: &Scene,
        diagnostics: &mut ContactDiagnostics,
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        let Some((frame, leaves)) = declaration else {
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

        let count = targets.checked_add(children).ok_or(Stop::Budget)?;
        self.budget.charge(count)?;
        work.reserve(&mut self.frames, 1)?;
        work.reserve(&mut self.memberships, count)?;
        let relation = self.frames.len();
        self.frames.push(frame);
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
        let (Some(a_node), Some(b_node)) = (a.node, b.node) else {
            return Ok(());
        };
        if a_node == b_node {
            return Ok(());
        }
        let deformed = a.deformed || b.deformed;
        let a_members = self.budget.memberships(&self.memberships, a_node, work)?;
        let b_members = self.budget.memberships(&self.memberships, b_node, work)?;
        let swapped = a_members.len() > b_members.len();
        let (shorter, mut longer) = if swapped {
            (b_members, a_members)
        } else {
            (a_members, b_members)
        };
        for entry in shorter {
            self.budget.step(work)?;
            if longer
                .first()
                .is_some_and(|other| other.relation < entry.relation)
            {
                let index = self.budget.partition_point(
                    longer,
                    |other| other.relation < entry.relation,
                    work,
                )?;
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
            let frame = &self.frames[entry.relation];
            if (forward || reverse) && frame.eligible(classification, distance) {
                if deformed {
                    diagnostics.deformed_mating_pairs += 1;
                    break;
                }
                if self.candidates.len() == self.candidates.capacity() {
                    return Err(Stop::Budget);
                }
                self.candidates.push(Candidate {
                    relation: entry.relation,
                    flip: !forward,
                    proof_radius: frame.proof_radius(classification, contact_tolerance, distance),
                });
            }
        }
        Ok(())
    }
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
        self.retain(work, |frame, candidate| {
            let pair = if candidate.flip {
                witness.flip()
            } else {
                witness
            };
            frame.matches(pair.a, pair.b, pair.distance)
        })
    }

    pub(super) fn observe_features(
        &mut self,
        zone: &Closest,
        [a, b]: [&Triangle; 2],
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        let near_gap = self.classification == ContactClassification::NearGap;
        self.retain(work, |frame, candidate| {
            let limit = candidate.proof_radius;
            if zone.lower > limit {
                return true;
            }
            let (target, child) = if candidate.flip { (b, a) } else { (a, b) };
            let footprint_limit = near_gap.then_some(zone.upper.min(limit));
            frame.covers_region(target.points, child.points, limit, footprint_limit)
                && zone.witnesses(limit).all(|witness| {
                    let pair = if candidate.flip {
                        witness.flip()
                    } else {
                        witness
                    };
                    frame.matches(pair.a, pair.b, pair.distance)
                })
        })
    }

    fn retain(
        &mut self,
        work: &mut Work<'_>,
        keep: impl Fn(&WorldFrame, Candidate) -> bool,
    ) -> WorkResult<()> {
        let mut index = 0;
        while index < self.relations.candidates.len() && self.check_candidate(work)? {
            let candidate = self.relations.candidates[index];
            if keep(&self.relations.frames[candidate.relation], candidate) {
                index += 1;
            } else {
                self.relations.candidates.swap_remove(index);
            }
        }
        Ok(())
    }
}

fn as_map(value: &MetadataValue) -> Option<&MetadataMap> {
    match value {
        MetadataValue::Map(map) => Some(map),
        _ => None,
    }
}

fn number(value: &MetadataValue) -> Option<f64> {
    Some(match value {
        MetadataValue::Float(value) => *value,
        MetadataValue::Int(value) => *value as f64,
        MetadataValue::Uint(value) => *value as f64,
        _ => return None,
    })
}

fn node_id(value: &MetadataValue) -> Option<NodeId> {
    let index = match value {
        MetadataValue::Int(value) => u32::try_from(*value).ok()?,
        MetadataValue::Uint(value) => u32::try_from(*value).ok()?,
        _ => return None,
    };
    Some(NodeId::new(index))
}

#[derive(Clone, Copy)]
enum Leaves<'a> {
    Explicit(&'a [NodeId]),
    Metadata(&'a [MetadataValue]),
}

impl<'a> Leaves<'a> {
    fn from_metadata(value: &'a MetadataValue) -> Option<Self> {
        match value {
            MetadataValue::Array(values) => Some(Self::Metadata(values)),
            _ => None,
        }
    }

    fn len(self) -> usize {
        match self {
            Self::Explicit(nodes) => nodes.len(),
            Self::Metadata(values) => values.len(),
        }
    }

    fn node(self, index: usize) -> Option<NodeId> {
        match self {
            Self::Explicit(nodes) => Some(nodes[index]),
            Self::Metadata(values) => node_id(&values[index]),
        }
    }
}

fn coordinates<const N: usize>(value: &MetadataValue) -> Option<[f64; N]> {
    let mut coordinates = [0.0; N];
    match value {
        MetadataValue::Vec2(values) if N == 2 => {
            for (out, &value) in coordinates.iter_mut().zip(values) {
                *out = f64::from(value);
            }
        }
        MetadataValue::Vec3(values) if N == 3 => {
            for (out, &value) in coordinates.iter_mut().zip(values) {
                *out = f64::from(value);
            }
        }
        MetadataValue::Array(values) if values.len() == N => {
            for (out, value) in coordinates.iter_mut().zip(values) {
                *out = number(value)?;
            }
        }
        _ => return None,
    }
    Some(coordinates)
}

fn read_frame(map: &MetadataMap) -> Option<LocalFrame> {
    Some(LocalFrame {
        node: node_id(map.get("reference_node")?)?,
        point: coordinates(map.get("plane_point_local")?)?,
        normal: coordinates(map.get("plane_normal_local")?)?,
        u: coordinates(map.get("u_axis_local")?)?,
        v: coordinates(map.get("v_axis_local")?)?,
        min: coordinates(map.get("footprint_min_uv")?)?,
        max: coordinates(map.get("footprint_max_uv")?)?,
        gap: number(map.get("expected_gap_meters")?)?,
        band: match map.get("band_tolerance_meters") {
            Some(value) => number(value)?,
            None => DEFAULT_METADATA_BAND_M,
        },
    })
}
