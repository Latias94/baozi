use baozi_model::material::{FaceMeta, TagInterner};
use baozi_model::math::Vec3D;
use baozi_model::mesh::{Corner, EdgeId, Face, FaceId, ManifoldSummary, PolyMesh, VertId};
use baozi_model::ops::make_bevel_edges;
use baozi_model::selector::{AdjacentFaceMatch, EdgeSelector, SelectorAssertion};
use baozi_model::{ModelBudget, ModelError, ModelLedger};

pub(super) fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

pub(super) fn bevel(
    mesh: &PolyMesh,
    selector: &EdgeSelector,
    width: f64,
    segments: u32,
    count: usize,
) -> Result<PolyMesh, ModelError> {
    make_bevel_edges(
        mesh,
        selector,
        width,
        segments,
        &SelectorAssertion::ExactCount(count),
        &mut ledger(),
        None,
    )
}

pub(super) fn validate(mesh: &PolyMesh) -> ManifoldSummary {
    mesh.validate_surface_mesh(&mut ledger(), None).unwrap()
}

pub(super) fn close(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() <= tol,
        "expected {expected} ± {tol}, got {actual}"
    );
}

pub(super) fn tag(name: &str) -> EdgeSelector {
    EdgeSelector::FaceTag {
        tag: name.into(),
        match_mode: AdjacentFaceMatch::Any,
    }
}

pub(super) fn rim(name: &str) -> EdgeSelector {
    EdgeSelector::And(vec![tag(name), EdgeSelector::DihedralAngleGt(1.0)])
}

pub(super) fn face(ids: impl IntoIterator<Item = usize>) -> Face {
    Face {
        corners: ids
            .into_iter()
            .map(|id| Corner {
                vertex: VertId(id as u32),
                uv0: [0.0; 2],
            })
            .collect(),
        meta: FaceMeta::default(),
    }
}

pub(super) fn polygon_mesh(positions: Vec<Vec3D>, faces: Vec<Face>) -> PolyMesh {
    PolyMesh::new(positions, faces, TagInterner::default()).unwrap()
}

pub(super) fn triangles(mesh: &PolyMesh) -> usize {
    (0..mesh.faces.len())
        .map(|id| mesh.triangulate_face(FaceId(id as u32)).unwrap().len())
        .sum()
}

pub(super) fn point(mesh: &PolyMesh, vertex: VertId) -> Vec3D {
    mesh.positions[vertex.0 as usize]
}

pub(super) fn tagged_faces<'a>(
    mesh: &'a PolyMesh,
    name: &str,
) -> impl Iterator<Item = (FaceId, &'a Face)> {
    let tag = mesh
        .tags
        .get(name)
        .unwrap_or_else(|| panic!("missing tag {name:?}"));
    mesh.faces
        .iter()
        .enumerate()
        .filter(move |(_, face)| face.meta.tags.contains(&tag))
        .map(|(id, face)| (FaceId(id as u32), face))
}

pub(super) fn face_points<'a>(
    mesh: &'a PolyMesh,
    face: &'a Face,
) -> impl Iterator<Item = Vec3D> + 'a {
    face.corners.iter().map(|corner| point(mesh, corner.vertex))
}

pub(super) fn assert_euler(mesh: &PolyMesh, expected: isize) {
    let summary = validate(mesh);
    assert_eq!(
        summary.vertex_count as isize - summary.edge_count as isize + summary.face_count as isize,
        expected
    );
}

pub(super) fn incident_faces(mesh: &PolyMesh, edge: EdgeId) -> [FaceId; 2] {
    let &[a, b] = mesh.edge_half_edges(edge).unwrap() else {
        panic!("expected a two-sided edge {edge:?}");
    };
    [a, b].map(|id| mesh.half_edges()[id.0 as usize].face)
}

pub(super) fn select_edges(
    mesh: &mut PolyMesh,
    mut matches: impl FnMut([Vec3D; 2]) -> bool,
) -> EdgeSelector {
    let selected: Vec<_> = mesh
        .edges()
        .iter()
        .enumerate()
        .filter(|(_, edge)| matches(edge.vertices.map(|v| point(mesh, v))))
        .map(|(id, _)| incident_faces(mesh, EdgeId(id as u32)))
        .collect();
    EdgeSelector::Or(
        selected
            .into_iter()
            .enumerate()
            .map(|(id, faces)| {
                let name = format!("selected_edge_{id}");
                let tag = mesh.tags.intern(&name);
                for face in faces {
                    mesh.faces[face.0 as usize].meta.tags.push(tag);
                }
                EdgeSelector::FaceTag {
                    tag: name,
                    match_mode: AdjacentFaceMatch::Both,
                }
            })
            .collect(),
    )
}

pub(super) fn append_faces(dst: &mut Vec<Face>, src: Vec<Face>, offset: u32, reversed: bool) {
    dst.extend(src.into_iter().map(|mut face| {
        if reversed {
            face.corners.reverse();
        }
        for corner in &mut face.corners {
            corner.vertex.0 += offset;
        }
        face
    }));
}
