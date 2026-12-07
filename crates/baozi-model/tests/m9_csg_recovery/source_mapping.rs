use crate::math::{IDENTITY, translate};
use crate::mesh::FaceId;

use super::*;

fn marked_source() -> SourceTriangle {
    SourceTriangle {
        local_positions: [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        local_uvs: [[0.125, 0.3], [0.875, 0.4], [0.25, 0.9]],
        face_id: FaceId(0),
        logical_face_id: FaceId(0),
        meta: Default::default(),
        edge_marks: [
            EdgeMarks::CONSTRUCTION | EdgeMarks::TRIANGULATION_DIAGONAL,
            EdgeMarks::default(),
            EdgeMarks::default(),
        ],
    }
}

#[test]
fn marked_segments_do_not_extend_to_a_nearby_parallel_cut() {
    let source = marked_source();
    // The perpendicular tolerance does not inherit this along-edge translation.
    let mapping = SourceMapping::new(&source, &translate([1e9, 0., 0.]));
    let restored = |y| {
        mapping.side_marks(
            [[1e9 + 0.2, y, 0.], [1e9 + 0.7, y, 0.], [1e9 + 0.2, 0.1, 0.]]
                .map(|p| mapping.locate(p)),
        )
    };
    assert_eq!(
        restored(0.),
        [
            source.edge_marks[0],
            EdgeMarks::default(),
            EdgeMarks::default()
        ]
    );
    assert_eq!(restored(5e-9), [EdgeMarks::default(); 3]);
    let mapping = SourceMapping::new(&source, &IDENTITY);
    let points = [[0.2, 0., 0.], [0.7, 0., 0.], [0.2, 0.1, 0.]];
    assert_eq!(
        mapping.side_marks(points.map(|p| mapping.locate(p)))[0],
        source.edge_marks[0]
    );
    let points = [[0.2, 5e-9, 0.], [0.7, 5e-9, 0.], points[2]];
    assert_eq!(
        mapping.side_marks(points.map(|p| mapping.locate(p))),
        [EdgeMarks::default(); 3]
    );
}

#[test]
fn shared_edges_sample_consistently_without_erasing_uv_islands() {
    let source = marked_source();
    let mut neighbor = marked_source();
    neighbor.local_positions.swap(0, 1);
    neighbor.local_positions[2][1] = -1.;
    neighbor.local_uvs.swap(0, 1);
    let sample = |source: &SourceTriangle, point| {
        let mapping = SourceMapping::new(source, &IDENTITY);
        mapping.uv(mapping.locate(point), point, &IDENTITY, &IDENTITY)
    };
    let split = [0.27, 0., 0.];
    assert_eq!(sample(&source, split), sample(&neighbor, split));
    let corner = source.local_positions[0];
    assert_eq!(sample(&source, corner), source.local_uvs[0]);
    neighbor.local_uvs[0][0] += 1.;
    assert_ne!(sample(&source, split), sample(&neighbor, split));
}
