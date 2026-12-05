use std::collections::BTreeSet;

use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

use super::{
    Adjacency, Edge, EdgeId, Face, FaceId, HalfEdge, HalfEdgeId, VertId, canonical_edge,
    face_edges, non_manifold,
};

impl Adjacency {
    pub(super) fn build(vertex_count: usize, faces: &[Face]) -> Result<Self, ModelError> {
        Self::build_with_control(vertex_count, faces, CsgControl::default())
    }

    pub(super) fn build_with_control(
        vertex_count: usize,
        faces: &[Face],
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        checked_index(vertex_count)?;
        checked_index(faces.len())?;
        let count = faces.iter().try_fold(0_usize, |count, face| {
            control.check()?;
            count
                .checked_add(face.corners.len())
                .ok_or_else(index_overflow)
        })?;
        checked_index(count)?;
        let mut half_edges = Vec::with_capacity(count);
        let mut outgoing = vec![None; vertex_count];
        for (index, face) in faces.iter().enumerate() {
            let first = half_edges.len();
            let face_id = FaceId(index as u32);
            validate_face_indices(face, vertex_count, face_id)?;
            for (index, (corner, next)) in face_edges(face).enumerate() {
                control.check()?;
                let id = HalfEdgeId(half_edges.len() as u32);
                outgoing[corner.vertex.0 as usize].get_or_insert(id);
                half_edges.push(HalfEdge {
                    origin: corner.vertex,
                    destination: next.vertex,
                    face: face_id,
                    next: HalfEdgeId((first + (index + 1) % face.corners.len()) as u32),
                    edge: EdgeId(0),
                    twin: None,
                });
            }
        }
        let mut edge_incidences: Vec<_> = (0..count as u32).map(HalfEdgeId).collect();
        edge_incidences.sort_unstable_by_key(|&id| (endpoints(half_edges[id.0 as usize]), id));
        let mut edges = Vec::new();
        let mut start = 0;
        while start < edge_incidences.len() {
            control.check()?;
            let edge = EdgeId(edges.len() as u32);
            let vertices = endpoints(half_edges[edge_incidences[start].0 as usize]);
            let mut end = start + 1;
            while end < edge_incidences.len()
                && endpoints(half_edges[edge_incidences[end].0 as usize]) == vertices
            {
                end += 1;
            }
            let group = &edge_incidences[start..end];
            edges.push(Edge {
                vertices,
                incidences: start..end,
            });
            start = end;
            for id in group {
                half_edges[id.0 as usize].edge = edge;
            }
            if let [a, b] = *group
                && half_edges[a.0 as usize].origin == half_edges[b.0 as usize].destination
            {
                half_edges[a.0 as usize].twin = Some(b);
                half_edges[b.0 as usize].twin = Some(a);
            }
        }
        Ok(Self {
            half_edges,
            edges,
            edge_incidences,
            outgoing,
        })
    }
}

fn endpoints(edge: HalfEdge) -> [VertId; 2] {
    canonical_edge(edge.origin, edge.destination)
}

fn validate_face_indices(face: &Face, vertex_count: usize, id: FaceId) -> Result<(), ModelError> {
    let corners = &face.corners;
    if corners.len() < 3
        || corners
            .iter()
            .any(|corner| corner.vertex.0 as usize >= vertex_count)
    {
        return Err(non_manifold(format!(
            "face {} has too few corners or an invalid vertex index",
            id.0
        )));
    }
    let has_duplicate = if corners.len() <= 8 {
        corners.iter().enumerate().any(|(index, corner)| {
            corners[..index]
                .iter()
                .any(|previous| previous.vertex == corner.vertex)
        })
    } else {
        let mut seen = BTreeSet::new();
        corners.iter().any(|corner| !seen.insert(corner.vertex))
    };
    if has_duplicate {
        return Err(non_manifold(format!("face {} repeats a vertex", id.0)));
    }
    Ok(())
}

fn checked_index(count: usize) -> Result<u32, ModelError> {
    u32::try_from(count).map_err(|_| index_overflow())
}

fn index_overflow() -> ModelError {
    ModelError::new(
        ModelErrorKind::BudgetExceeded,
        "mesh index capacity exceeded",
    )
}
