use std::borrow::Cow;

use baozi_core::{GeometryRoleFilter, NodeId, Scene};

use crate::occurrence::MeshSources;
use crate::{ScenePose, WidePose};

use super::control::{self, Stop, Work, WorkResult};
use super::extract::{self, Source};
use super::{ContactAuditConfig, ContactBody, ContactPairReport, classify};

/// A collider intersection whose links have nonpenetrating structural visual geometry.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(tag = "code", rename = "physics.collider_proxy_seals_cavity")
)]
#[non_exhaustive]
pub struct ColliderProxySealsCavity {
    /// Owners of the intersecting contact geometry, in node ID order.
    pub links: [NodeId; 2],
    /// A point from the collider penetration witness, in world meters.
    pub witness_m: [f64; 3],
    /// Zero-based sampled pose index when reported by a kinematic sweep.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub pose_index: Option<usize>,
    /// Suggested adjustment to the collision proxy.
    pub hint: Cow<'static, str>,
}

impl ColliderProxySealsCavity {
    /// Stable audit diagnostic code.
    pub const CODE: &'static str = "physics.collider_proxy_seals_cavity";
}

#[derive(Clone, Copy)]
struct Candidate {
    links: [NodeId; 2],
    witness_m: [f64; 3],
}

#[derive(Default)]
pub(super) struct Candidates(Vec<Candidate>);

impl Candidates {
    pub(super) fn bytes(&self) -> usize {
        self.0.capacity() * size_of::<Candidate>()
    }

    pub(super) fn record(
        &mut self,
        scene: &Scene,
        pair: &ContactPairReport,
        owners: [Option<NodeId>; 2],
        bodies: [ContactBody; 2],
        work: &mut Work<'_>,
    ) {
        let [Some(a), Some(b)] = owners else { return };
        let Some(witness_m) = pair.witness_a.or(pair.witness_b) else {
            return;
        };
        let links = [a.min(b), a.max(b)];
        if a == b
            || self
                .0
                .last()
                .is_some_and(|previous| previous.links == links)
        {
            return;
        }
        let [Some(left), Some(right)] =
            bodies.map(|body| body.instance.map(|id| scene[id].collision_role))
        else {
            return;
        };
        let roles = [left, right];
        // Visual overlays can intersect a proxy in an all-roles audit without
        // providing evidence that the proxy blocks another physical part.
        if !roles
            .iter()
            .all(|role| role.is_collision() || role.is_structural_mass())
        {
            return;
        }
        let explicit_proxy = roles
            .into_iter()
            .any(|role| role.is_collision() && !role.matches(GeometryRoleFilter::StructuralVisual));
        if explicit_proxy && work.reserve(&mut self.0, 1).is_ok() {
            self.0.push(Candidate { links, witness_m });
        }
    }

    pub(super) fn first_proven(
        mut self,
        scene: &Scene,
        (pose, wide, units): (&ScenePose, &WidePose<'_>, f64),
        config: &ContactAuditConfig,
        mut remaining_pairs: usize,
        work: &mut Work<'_>,
    ) -> WorkResult<Option<ColliderProxySealsCavity>> {
        if self.0.is_empty() {
            return Ok(None);
        }
        control::sort(&mut self.0, |candidate| candidate.links, work)?;
        let mut nodes = work.vec(self.0.len().checked_mul(2).ok_or(Stop::Budget)?)?;
        for candidate in &self.0 {
            work.step()?;
            nodes.extend(candidate.links);
        }
        control::sort(&mut nodes, |&node| node, work)?;

        // Include all authored structural placements of each implicated link. A hidden
        // surface can still be part of that link's actual structure.
        let sources = MeshSources::filtered(
            scene,
            Some(pose),
            GeometryRoleFilter::StructuralVisual,
            work.cancellation,
        );
        let mut placements = Vec::new();
        extract::visit_placements(scene, sources.selected(), work, |source, work| {
            let owner = source.link.or(source.identity().node);
            if let Some(owner) = owner.filter(|owner| nodes.binary_search(owner).is_ok()) {
                work.reserve(&mut placements, 1)?;
                placements.push((owner, source));
            }
            Ok(())
        })?;
        work.release(nodes);
        control::sort(&mut placements, |&(node, _)| node, work)?;

        for candidates in self.0.chunk_by(|a, b| a.links == b.links) {
            work.step()?;
            let candidate = candidates[0];
            let groups = candidate.links.map(|id| {
                let begin = placements.partition_point(|&(node, _)| node < id);
                let count = placements[begin..].partition_point(|&(node, _)| node == id);
                &placements[begin..begin + count]
            });
            let [left, right] = groups;
            if left.is_empty()
                || right.is_empty()
                || left.len().saturating_add(right.len()) > config.max_bodies
            {
                continue;
            }
            if work.scoped(|work| {
                clearance(
                    groups,
                    (pose, wide, units),
                    config,
                    &mut remaining_pairs,
                    work,
                )
            })? {
                return Ok(Some(ColliderProxySealsCavity {
                    links: candidate.links,
                    witness_m: candidate.witness_m,
                    pose_index: None,
                    hint: Cow::Borrowed(
                        "Use convex_decomposition, or increase convex_decomposition resolution and reduce margin_m to preserve the clearance.",
                    ),
                }));
            }
        }
        Ok(None)
    }
}

fn clearance(
    [left, right]: [&[(NodeId, Source<'_>)]; 2],
    (pose, wide, units): (&ScenePose, &WidePose<'_>, f64),
    config: &ContactAuditConfig,
    remaining_pairs: &mut usize,
    work: &mut Work<'_>,
) -> WorkResult<bool> {
    let mut bodies = work.vec(left.len() + right.len())?;
    for &(_, source) in left.iter().chain(right) {
        work.step()?;
        let (id, body, marks) = source.extract(pose, wide, units, 0, 0, work)?;
        if !body.closed {
            return Ok(false);
        }
        work.release(marks);
        bodies.push((body, id.deformed));
    }
    let (left, right) = bodies.split_at(left.len());
    for (a, deformed_a) in left {
        for (b, deformed_b) in right {
            work.step()?;
            if !classify::is_candidate(a, b, 0.0) {
                continue;
            }
            *remaining_pairs = remaining_pairs.checked_sub(1).ok_or(Stop::Budget)?;
            if !classify::penetration_free(
                [(a, *deformed_a), (b, *deformed_b)],
                config.contact_tolerance_meters,
                work,
            )? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use baozi_core::{GeometryRoleFlags, LogicalMesh, Node, Scene};

    use super::super::ContactClassification;
    use super::{Candidates, ContactBody, ContactPairReport, Work};

    #[test]
    fn proxy_cavity_candidates_require_two_physical_roles() {
        let mut scene = Scene::new();
        let mesh = scene.add_mesh(LogicalMesh::new(Vec::new()));
        let nodes = std::array::from_fn(|_| scene.add_root_node(Node::new()));
        let instances = nodes.map(|node| scene.add_mesh_instance(node, mesh).unwrap());
        let bodies = instances.map(|instance| ContactBody {
            mesh,
            instance: Some(instance),
            node: Some(scene[instance].node),
            placement_index: 0,
            deformed: false,
        });
        let mut pair = ContactPairReport::new(0, 1);
        pair.classification = ContactClassification::Intersecting;
        pair.witness_a = Some([0.0; 3]);
        for (other_role, expected) in [
            (GeometryRoleFlags::DECAL_OVERLAY, false),
            (GeometryRoleFlags::MANUFACTURABLE, false),
            (GeometryRoleFlags::STRUCTURAL_MASS, true),
            (GeometryRoleFlags::STRUCTURAL_VISUAL, true),
            (GeometryRoleFlags::SOLID_DEFAULT, true),
            (GeometryRoleFlags::COLLIDER_ONLY, true),
        ] {
            for proxy_side in [0, 1] {
                scene[instances[proxy_side]].collision_role = GeometryRoleFlags::COLLIDER_ONLY;
                scene[instances[1 - proxy_side]].collision_role = other_role;
                let mut candidates = Candidates::default();
                let mut work = Work::new(1024, 1, None);
                candidates.record(&scene, &pair, nodes.map(Some), bodies, &mut work);
                assert_eq!(
                    candidates.0.len(),
                    usize::from(expected),
                    "peer role {other_role:?}, proxy side {proxy_side}"
                );
            }
        }
    }
}
