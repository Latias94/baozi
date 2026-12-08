use baozi_core::{GeometryRoleFilter, LogicalMesh, NodeId, TopologyKind};

use crate::audit::{ContactAnalysis, ContactClassification, ContactTriangleRef};
use crate::occurrence::{MeshPlacements, contact_owner};
use crate::{EvalError, checkpoint};

use super::PreviewError;
use super::budget::{reserve, within};
use super::raster::mix;
use super::scene::SceneInput;
use super::topology::visit_polygon_faces;

pub(super) struct ContactPaints<'a> {
    analysis: &'a ContactAnalysis,
    links: Vec<ContactClassification>,
}

impl<'a> ContactPaints<'a> {
    pub(super) fn new(
        analysis: &'a ContactAnalysis,
        input: &SceneInput<'_>,
        used_bytes: usize,
        limit: usize,
    ) -> Result<Self, PreviewError> {
        let scene = input.scene;
        let mut links = Vec::new();
        for (index, body) in analysis.report.bodies.iter().enumerate() {
            checkpoint(input.cancellation, index)?;
            let Some(instance) =
                body.instance
                    .and_then(|id| scene.mesh_instance(id))
                    .filter(|instance| {
                        let role = instance.collision_role;
                        role.is_collision() && !role.is_visual()
                    })
            else {
                continue;
            };
            let Some(owner) = link_owner(input, instance.node)? else {
                continue;
            };
            let owner = owner.index();
            if links.get(owner) == Some(&ContactClassification::Intersecting) {
                continue;
            }
            let mesh = scene.mesh(body.mesh).ok_or(EvalError::InvalidData(
                "contact body references an unknown mesh",
            ))?;
            let mark = proxy_classification(analysis, input, index, mesh)?;
            if mark == ContactClassification::Disjoint {
                continue;
            }
            if links.is_empty() {
                let nodes = scene.nodes.len();
                within(
                    "memory_bytes",
                    nodes
                        .checked_mul(size_of::<ContactClassification>())
                        .and_then(|bytes| used_bytes.checked_add(bytes)),
                    limit,
                )?;
                reserve(&mut links, nodes)?;
                links.resize(nodes, ContactClassification::Disjoint);
            }
            links[owner] = links[owner].max(mark);
        }
        Ok(Self { analysis, links })
    }

    pub(super) fn link_paint(
        &self,
        input: &SceneInput<'_>,
        source: MeshPlacements<'_>,
    ) -> Result<Option<ContactPaint>, EvalError> {
        let role = source.role();
        if self.links.is_empty()
            || role.is_collision()
            || !role.matches(GeometryRoleFilter::StructuralVisual)
        {
            return Ok(None);
        }
        let Some((_, instance)) = source.instance else {
            return Ok(None);
        };
        let Some(owner) = link_owner(input, instance.node)? else {
            return Ok(None);
        };
        let classification = self.links[owner.index()];
        Ok(match classification {
            ContactClassification::Disjoint => None,
            ContactClassification::Intersecting => Some(ContactPaint::Crossing),
            mark => Some(ContactPaint::from_body(mark)),
        })
    }

    pub(super) fn placement(
        &self,
        source: MeshPlacements<'_>,
        placement: usize,
        link: Option<ContactPaint>,
    ) -> PlacementContact<'a> {
        let role = source.role();
        if !role.is_collision() && !role.matches(GeometryRoleFilter::StructuralVisual) {
            return PlacementContact::Link(ContactPaint::Neutral);
        }
        let body = body_index(self.analysis, source, placement);
        if body == self.analysis.report.bodies.len()
            && let Some(paint) = link
        {
            return PlacementContact::Link(paint);
        }
        PlacementContact::Body(self.analysis, body)
    }
}

fn link_owner(input: &SceneInput<'_>, node: NodeId) -> Result<Option<NodeId>, EvalError> {
    let owner = contact_owner(input.scene, node);
    let mut current = owner;
    for depth in 0..input.scene.nodes.len() {
        checkpoint(input.cancellation, depth)?;
        let node = input.scene.node(current).ok_or(EvalError::InvalidData(
            "contact geometry references an unknown node",
        ))?;
        if node.rigid_body.is_some() || node.joint.is_some() {
            return Ok(Some(current));
        }
        let Some(parent) = node.parent else { break };
        current = parent;
    }
    // An imported geometry node can identify its link through its metadata.
    Ok((owner != node).then_some(owner))
}

fn proxy_classification(
    analysis: &ContactAnalysis,
    input: &SceneInput<'_>,
    body: usize,
    mesh: &LogicalMesh,
) -> Result<ContactClassification, PreviewError> {
    use ContactClassification::Intersecting;
    let mut classification = analysis.body_classification(body);
    if !analysis.extracted_body(body) || classification == Intersecting {
        return Ok(classification);
    }
    // Contact, near-gap and surface crossings are recorded per triangle. Pair examples
    // may have been dropped, so use the same evidence as direct visual occurrences.
    for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
        checkpoint(input.cancellation, primitive_index)?;
        let mut consider = |face, count| {
            for subtriangle in 0..count {
                checkpoint(input.cancellation, subtriangle)?;
                let triangle = ContactTriangleRef::new(body, primitive_index, face, subtriangle);
                if let Some(mark) = analysis.triangle_mark(triangle) {
                    classification = classification.max(mark);
                }
                if classification == Intersecting {
                    break;
                }
            }
            Ok(())
        };
        match primitive.topology {
            TopologyKind::Polygons => {
                visit_polygon_faces(primitive, input.cancellation, |face, corners| {
                    consider(face, corners.map_or(0, |corners| corners.len() - 2))
                })?;
            }
            TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                for face in 0..primitive.face_count() {
                    consider(face, 1)?;
                }
            }
            _ => {}
        }
        if classification == Intersecting {
            break;
        }
    }
    Ok(classification)
}

fn body_index(analysis: &ContactAnalysis, source: MeshPlacements<'_>, placement: usize) -> usize {
    let key = (source.instance.map(|(id, _)| id), source.mesh, placement);
    let bodies = &analysis.report.bodies;
    // Visual and contact occurrences can select different instances. An unmatched
    // visual has no triangle evidence and still reflects incomplete extraction.
    bodies
        .binary_search_by_key(&key, |body| {
            (body.instance, body.mesh, body.placement_index)
        })
        .unwrap_or(bodies.len())
}

#[derive(Clone, Copy)]
pub(super) enum PlacementContact<'a> {
    Body(&'a ContactAnalysis, usize),
    Link(ContactPaint),
}

impl PlacementContact<'_> {
    pub(super) fn admitted(
        self,
        primitive_index: usize,
        face_index: usize,
        subtriangle: usize,
    ) -> Option<ContactPaint> {
        match self {
            Self::Body(analysis, body) => ContactPaint::admitted(
                analysis,
                ContactTriangleRef::new(body, primitive_index, face_index, subtriangle),
            ),
            Self::Link(paint) => Some(paint),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ContactPaint {
    Neutral,
    Contact,
    NearGap,
    Unknown,
    Crossing,
    Contained,
}

impl ContactPaint {
    fn admitted(analysis: &ContactAnalysis, triangle: ContactTriangleRef) -> Option<Self> {
        use ContactClassification::*;
        let mark = analysis.triangle_mark(triangle);
        if mark.is_none() && analysis.extracted_body(triangle.body_index) {
            return None;
        }
        if mark == Some(Intersecting) {
            return Some(Self::Crossing);
        }
        Some(Self::from_body(
            mark.unwrap_or_default()
                .max(analysis.body_classification(triangle.body_index)),
        ))
    }

    fn from_body(mark: ContactClassification) -> Self {
        use ContactClassification::*;
        match mark {
            Intersecting => Self::Contained,
            Unknown => Self::Unknown,
            NearGap => Self::NearGap,
            Contact => Self::Contact,
            Disjoint => Self::Neutral,
        }
    }

    pub(super) fn color(self, x: usize, y: usize, clay: [u8; 3]) -> [u8; 3] {
        match self {
            Self::Neutral => clay,
            Self::Contact => [30, 205, 170],
            Self::NearGap => [255, 177, 38],
            Self::Unknown => [238, 58, 220],
            Self::Crossing => [255, 44, 53],
            Self::Contained => mix(
                clay,
                [255, 44, 53],
                if (x + y) % 10 < 4 { 0.78 } else { 0.35 },
            ),
        }
    }
}
