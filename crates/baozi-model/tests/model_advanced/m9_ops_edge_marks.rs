use baozi_model::ModelLedger;
use baozi_model::mesh::{EdgeMarks, FaceId, PolyMesh, VertId};
use baozi_model::ops::{Axis, make_bevel_edges, slice_along_axis};
use baozi_model::primitives::make_box;
use baozi_model::selector::{EdgeSelector, FaceSelector, SelectorAssertion};

const TRIANGLES: [[u32; 3]; 2] = [[0, 1, 3], [1, 2, 3]];
const MARK_BYTES: usize = 64;

fn top(mesh: &PolyMesh) -> FaceId {
    FaceSelector::Tag("cap_top".into()).select(mesh).unwrap()[0]
}

fn diagonal(mesh: &PolyMesh) -> [VertId; 2] {
    let face = &mesh.faces[top(mesh).0 as usize];
    [1, 3].map(|i| face.corners[i].vertex)
}

fn source() -> PolyMesh {
    let mut mesh = make_box([2.; 3]).unwrap();
    mesh.set_face_tessellation(top(&mesh), TRIANGLES.into())
        .unwrap();
    mesh
}

fn marks() -> EdgeMarks {
    EdgeMarks::HARD
        | EdgeMarks::BOOLEAN_SEAM
        | EdgeMarks::CONSTRUCTION
        | EdgeMarks::TRIANGULATION_DIAGONAL
}

#[test]
fn slice_bills_an_uncut_internal_mark_once() {
    let mut mesh = source();
    let slice = |mesh: &PolyMesh| {
        let mut ledger = ModelLedger::new(&Default::default());
        let result = slice_along_axis(mesh, Axis::Y, 2, &mut ledger, None).unwrap();
        (result, ledger.usage().memory_bytes)
    };
    let (_, unmarked_bytes) = slice(&mesh);
    let [a, b] = diagonal(&mesh);
    mesh.mark_edge_categories(a, b, marks());
    let (out, marked_bytes) = slice(&mesh);
    assert_eq!(out.edge_marks([a, b]), marks());
    assert_eq!(marked_bytes - unmarked_bytes, 4 * MARK_BYTES);
}

#[test]
fn slice_splits_a_marked_diagonal_even_with_planar_affine_uvs() {
    let mut mesh = source();
    let [a, b] = diagonal(&mesh);
    mesh.mark_edge_categories(a, b, marks());
    let out = slice_along_axis(
        &mesh,
        Axis::X,
        2,
        &mut ModelLedger::new(&Default::default()),
        None,
    )
    .unwrap();
    let midpoint = out
        .positions
        .iter()
        .position(|p| *p == [0., 1., 0.])
        .unwrap();
    let midpoint = VertId(midpoint as u32);
    for end in [a, b] {
        assert!(
            out.edges()
                .iter()
                .any(|edge| edge.vertices.contains(&end) && edge.vertices.contains(&midpoint))
        );
        assert_eq!(out.edge_marks([end, midpoint]), marks());
    }
}

#[test]
fn bevel_retains_the_marks_on_an_untouched_face_tessellation() {
    let mut mesh = source();
    let [a, b] = diagonal(&mesh);
    mesh.mark_edge_categories(a, b, marks());
    let out = make_bevel_edges(
        &mesh,
        &EdgeSelector::BottomRim,
        0.125,
        1,
        &SelectorAssertion::ExactCount(4),
        &mut ModelLedger::new(&Default::default()),
        None,
    )
    .unwrap();
    assert_eq!(
        out.triangulate_face(top(&out)).unwrap(),
        TRIANGLES.map(|t| t.map(|i| i as usize))
    );
    assert_eq!(out.edge_marks(diagonal(&out)), marks());
}
