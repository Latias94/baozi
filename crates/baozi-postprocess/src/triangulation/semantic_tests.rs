use super::action_tests::record_event;
use super::*;

const POSITIONS: [[f64; 3]; 5] = [
    [0.0, 0.0, 0.0],
    [4.0, 0.0, 0.0],
    [4.0, 4.0, 0.0],
    [1.5, 1.0, 0.0],
    [0.0, 4.0, 0.0],
];

#[test]
fn triangulation_preserves_source_identity_and_ring_semantics() {
    let positions = POSITIONS;
    let mut scratch = [CornerScratch::default(); POSITIONS.len()];
    let mut output = [[usize::MAX; 3]; POSITIONS.len() - 2];
    let mut events = Vec::new();

    let written = triangulate_polygon(
        &positions,
        PLANAR_TOLERANCE_F64,
        &mut scratch,
        &mut output,
        &mut |event| {
            record_event(&mut events, event);
            Ok::<_, ()>(())
        },
    )
    .expect("the admitted simple polygon must triangulate");

    assert_eq!(written, POSITIONS.len() - 2);
    assert_eq!(events.first(), Some(&WorkEvent::Checkpoint));
    assert_eq!(events.last(), Some(&WorkEvent::Checkpoint));
    assert_eq!(positions, POSITIONS);

    let ring_area = (0..POSITIONS.len())
        .map(|index| {
            let next = ring_next(index, POSITIONS.len());
            orient(POSITIONS[index], POSITIONS[next], [0.0; 3])
        })
        .sum::<f64>();
    let mut seen = [false; POSITIONS.len()];
    for [a, b, c] in output {
        assert!(a != b && b != c && a != c);
        for ordinal in [a, b, c] {
            seen[ordinal] = true;
        }
        assert!(orient(POSITIONS[a], POSITIONS[b], POSITIONS[c]) * ring_area > 0.0);
    }
    assert!(seen.into_iter().all(|present| present));

    let mut postflight_scratch = [CornerScratch::default(); POSITIONS.len()];
    let mut postflight_events = Vec::new();
    validate_polygon_triangulation(&positions, &output, &mut postflight_scratch, &mut |event| {
        record_event(&mut postflight_events, event);
        Ok::<_, ()>(())
    })
    .expect("the emitted candidate must satisfy independent postflight");
    assert_eq!(postflight_events.first(), Some(&WorkEvent::Checkpoint));
    assert_eq!(postflight_events.last(), Some(&WorkEvent::Checkpoint));
}

#[test]
fn rejects_unresolved_final_triangle_and_output_contact() {
    let h = 2.0_f64.powi(-16);
    // The first ear is admissible, but the three remaining corners span too little area.
    let small_final = [
        [0.0, 0.0, 0.0],
        [1.0 - 2.0 * h, 0.0, 0.0],
        [1.0 - h, -h * h, 0.0],
        [1.0, h * h, 0.0],
    ];
    // All emitted areas pass. Two output edges leaving the same point have an
    // unresolved angle, even though the source boundary passes the pair tests.
    let close_edges = [
        [2.0_f64.powi(-14), 0.0, 0.0],
        [1.0, 2.0_f64.powi(-18), 0.0],
        [2.0_f64.powi(-14), 2.0_f64.powi(-31), 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0],
    ];
    for positions in [&small_final[..], &close_edges[..]] {
        let mut scratch = [CornerScratch::default(); 5];
        let mut output = [[usize::MAX; 3]; 3];
        assert_eq!(
            triangulate_polygon(
                positions,
                PLANAR_TOLERANCE_F64,
                &mut scratch,
                &mut output,
                &mut |_| Ok::<_, ()>(()),
            ),
            Err(PolygonError::InvalidTriangulation.into())
        );
    }
}
