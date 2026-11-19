use super::*;

mod scene;

const REVERSING: [[f32; 3]; 3] = [
    [65536.0, 65536.0, 0.0],
    [
        f32::from_bits(0x4780_0006),
        f32::from_bits(0x4780_0005),
        0.0,
    ],
    [
        f32::from_bits(0x4780_0009),
        f32::from_bits(0x4780_0008),
        0.0,
    ],
];

fn signed_xy(points: [[f64; 3]; 3]) -> f64 {
    (points[1][0] - points[0][0]) * (points[2][1] - points[0][1])
        - (points[1][1] - points[0][1]) * (points[2][0] - points[0][0])
}

fn precision_fixture(
    payload: StoredAttributePayload,
    topology: TopologyKind,
    indices: Option<&[u32]>,
) -> GeometryFixture {
    fixture(|fixtures| {
        let mut source = empty();
        let mut attributes = Vec::new();
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            payload,
        );
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            3,
            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[
                0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
            ])),
        );
        let corners = indices.map_or(3, |values| values.len() as u32);
        let faces = match topology {
            TopologyKind::TriangleList => corners / 3,
            _ => 1,
        };
        finish_fixture(
            fixtures,
            &mut source,
            (attributes, Vec::new()),
            topology,
            [3, corners, faces],
            (topology == TopologyKind::Polygons).then_some(&[3]),
            indices,
        );
        source
    })
}

#[test]
fn rounded_f32_faces_reject_reversal_and_collapse_without_changing_source() {
    let cm = conversion(Handedness::Right, 0.01, FrontFaceWinding::CounterClockwise);
    // Integer edge numerators on the 1/128 source grid give (6*8-5*9)/16384.
    assert_eq!(
        signed_xy(REVERSING.map(|p| p.map(f64::from))),
        0.00018310546875
    );
    let rounded = REVERSING.map(|p| cm.point(p).unwrap());
    assert_eq!(
        rounded,
        [
            [6553600.0, 6553600.0, 0.0],
            [6553604.5, 6553604.0, 0.0],
            [6553607.0, 6553606.0, 0.0],
        ]
    );
    assert_eq!(signed_xy(rounded.map(|p| p.map(f64::from))), -1.0);
    let x = f32::from_bits(1.5_f32.to_bits() + 2);
    let adjacent = f32::from_bits(1.5_f32.to_bits() + 3);
    let collapsing = [[x, 0.0, 0.0], [adjacent, 0.0, 0.0], [x, 1.0, 0.0]];
    assert_eq!(
        signed_xy(collapsing.map(|p| p.map(f64::from))),
        f64::from(f32::EPSILON)
    );
    assert_eq!(cm.point(collapsing[0]), cm.point(collapsing[1]));
    // The source area is 2^76 although subtracting these coordinates directly in F64 loses it.
    // Centimeter rounding makes x and y identical at every vertex, collapsing the destination.
    let wide = [
        [x, adjacent, 0.0],
        [2.0_f32.powi(99), 2.0_f32.powi(99), 0.0],
        [2.0_f32.powi(100), 2.0_f32.powi(100), 0.0],
    ];
    assert_eq!(
        f64::from(wide[2][0] - wide[1][0]) * f64::from(adjacent - x),
        2.0_f64.powi(76)
    );
    assert!(
        wide.map(|p| cm.point(p).unwrap())
            .iter()
            .all(|p| p[0] == p[1])
    );

    for points in [REVERSING, collapsing, wide] {
        for topology in [
            TopologyKind::TriangleList,
            TopologyKind::TriangleStrip,
            TopologyKind::TriangleFan,
            TopologyKind::Polygons,
        ] {
            for indexed in [false, true] {
                for sparse in [false, true] {
                    let payload = if sparse {
                        StoredAttributePayload::SparseF32 {
                            indices: vec![1, 2],
                            values: FiniteScalarPool::fixture(points[1..].as_flattened()),
                            default: FiniteScalarPool::fixture(&points[0]),
                        }
                    } else {
                        StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(
                            points.as_flattened(),
                        ))
                    };
                    let source =
                        precision_fixture(payload, topology, indexed.then_some(&[2, 0, 1][..]));
                    assert_relations(&source);
                    let facts = geometry_facts(&source);
                    assert!(
                        matches!(
                            GeometrySpacePlan::try_new(&source, cm, &mut Control::default()),
                            Err(GeometrySpacePlanError::Numeric {
                                attribute: 0,
                                source: NumericConversionError::RoundedFaceOrientation {
                                    primitive: 0,
                                    face: 0,
                                },
                            })
                        ),
                        "{topology:?}, indexed={indexed}, sparse={sparse}"
                    );
                    facts.assert_unchanged(&source);
                }
            }
        }
    }
}

#[test]
fn rounded_orientation_error_names_the_later_face_in_each_surface_topology() {
    for topology in [
        TopologyKind::TriangleList,
        TopologyKind::TriangleStrip,
        TopologyKind::TriangleFan,
        TopologyKind::Polygons,
    ] {
        let points = if matches!(
            topology,
            TopologyKind::TriangleList | TopologyKind::Polygons
        ) {
            vec![
                REVERSING[0],
                REVERSING[0],
                REVERSING[0],
                REVERSING[0],
                REVERSING[1],
                REVERSING[2],
            ]
        } else {
            vec![REVERSING[0], REVERSING[0], REVERSING[1], REVERSING[2]]
        };
        let source = fixture(|fixtures| {
            let mut source = empty();
            let mut attributes = Vec::new();
            attribute(
                fixtures,
                &mut attributes,
                StoredAttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                points.len() as u32,
                StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(points.as_flattened())),
            );
            finish_fixture(
                fixtures,
                &mut source,
                (attributes, Vec::new()),
                topology,
                [points.len() as u32, points.len() as u32, 2],
                (topology == TopologyKind::Polygons).then_some(&[3, 3]),
                None,
            );
            source
        });
        assert_relations(&source);
        let facts = geometry_facts(&source);
        assert!(matches!(
            GeometrySpacePlan::try_new(
                &source,
                conversion(Handedness::Right, 0.01, FrontFaceWinding::CounterClockwise),
                &mut Control::default(),
            ),
            Err(GeometrySpacePlanError::Numeric {
                attribute: 0,
                source: NumericConversionError::RoundedFaceOrientation {
                    primitive: 0,
                    face: 1,
                },
            })
        ));
        facts.assert_unchanged(&source);
    }
}

#[test]
fn rounded_f32_face_qualification_is_admitted_and_allocates_nothing() {
    let source = precision_fixture(
        StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(REVERSING.as_flattened())),
        TopologyKind::TriangleList,
        Some(&[2, 0, 1]),
    );
    let cm = conversion(Handedness::Right, 0.01, FrontFaceWinding::CounterClockwise);
    let facts = geometry_facts(&source);
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            GeometrySpacePlan::try_new(&source, cm, &mut control),
            Err(GeometrySpacePlanError::Numeric { .. })
        ));
    });
    assert_eq!(allocations.count_total, 0);
    let stop = control.completed - 1;
    let mut control = Control {
        reject_before: Some(stop),
        ..Control::default()
    };
    assert!(matches!(
        GeometrySpacePlan::try_new(&source, cm, &mut control),
        Err(GeometrySpacePlanError::Control(actual)) if actual == stop
    ));
    facts.assert_unchanged(&source);
}

#[test]
fn same_f32_skinny_triangle_accepts_exact_scaling_without_changing_normals_or_indices() {
    let source = precision_fixture(
        StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(REVERSING.as_flattened())),
        TopologyKind::TriangleList,
        Some(&[2, 0, 1]),
    );
    let (output, facts) = converted(
        source,
        conversion(
            Handedness::Right,
            1.0 / 128.0,
            FrontFaceWinding::CounterClockwise,
        ),
    );
    let values = dense_f32(&output, 0);
    let points = std::array::from_fn(|vertex| {
        std::array::from_fn(|axis| f64::from(values[vertex * 3 + axis]))
    });
    assert_eq!(signed_xy(points), 3.0);
    assert_eq!(output.primitives()[0].indices(), Some(&[2, 0, 1][..]));
    assert!(std::ptr::eq(
        output.primitives()[0].attributes()[1].payload.as_ref(),
        facts.primitives()[0].attributes()[1].payload.as_ref(),
    ));
    assert_relations(&output);
}

#[test]
fn same_geometry_retained_as_f64_can_convert_to_centimeters() {
    let positions = REVERSING.map(|p| p.map(f64::from));
    let source = precision_fixture(
        StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(positions.as_flattened())),
        TopologyKind::TriangleList,
        Some(&[2, 0, 1]),
    );
    let (output, _) = converted(
        source,
        conversion(Handedness::Right, 0.01, FrontFaceWinding::CounterClockwise),
    );
    let attributes = output.primitives()[0].attributes();
    let StoredAttributePayload::DenseF64(values) = attributes[0].payload.as_ref() else {
        panic!("position width must remain F64")
    };
    assert_eq!(
        values.as_chunks::<3>().0,
        &positions.map(|p| p.map(|v| v * 100.0))
    );
    assert_eq!(
        signed_xy(values.as_chunks::<3>().0.try_into().unwrap()),
        1.8310546875
    );
    assert_eq!(output.primitives()[0].indices(), Some(&[2, 0, 1][..]));
    assert_relations(&output);
}

#[test]
fn zero_face_strips_and_fans_preserve_corner_streams_during_conversion() {
    for topology in [TopologyKind::TriangleStrip, TopologyKind::TriangleFan] {
        for corners in [1, 2] {
            for indexed in [false, true] {
                let source =
                    fixture(|fixtures| {
                        let mut source = empty();
                        let mut attributes = Vec::new();
                        attribute(
                            fixtures,
                            &mut attributes,
                            StoredAttributeSemantic::Position,
                            AttributeDomain::Vertex,
                            3,
                            corners,
                            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&vec![
                            1.0;
                            corners as usize * 3
                        ])),
                        );
                        attribute(
                            fixtures,
                            &mut attributes,
                            StoredAttributeSemantic::Texcoord(0),
                            AttributeDomain::Corner,
                            2,
                            corners,
                            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&vec![
                            2.0;
                            corners as usize * 2
                        ])),
                        );
                        finish_fixture(
                            fixtures,
                            &mut source,
                            (attributes, Vec::new()),
                            topology,
                            [corners, corners, 0],
                            None,
                            indexed.then_some(&[0, 1][..corners as usize]),
                        );
                        source
                    });
                assert_relations(&source);
                for conversion in [reflected(), winding_only()] {
                    let plan =
                        GeometrySpacePlan::try_new(&source, conversion, &mut Control::default())
                            .unwrap();
                    if !conversion.changes_coordinates() {
                        assert_eq!(plan.changed_primitives, 0);
                    }
                }
                let (output, facts) = converted(source, reflected());
                assert_eq!(output.primitives()[0].face_count, 0);
                assert_eq!(output.primitives()[0].corner_count, corners);
                assert_eq!(output.primitives()[0].topology, topology);
                assert_eq!(
                    output.primitives()[0].indices(),
                    facts.primitives()[0].indices()
                );
                assert_eq!(
                    output.primitives()[0]
                        .topology_payload()
                        .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
                    facts.primitives()[0].topology_backing
                );
                assert!(std::ptr::eq(
                    output.primitives()[0].attributes()[1].payload.as_ref(),
                    facts.primitives()[0].attributes()[1].payload.as_ref()
                ));
                assert_relations(&output);
            }
        }
    }
}

#[test]
fn exact_axis_conversion_work_is_independent_of_shared_f64_triangle_count() {
    let conversion = SpaceConversion::try_new(
        &SceneSpace::STANDARD_TARGET,
        TargetSpace::try_new(
            Handedness::Right,
            Axis::PositiveZ,
            Axis::PositiveY,
            1.0,
            FrontFaceWinding::CounterClockwise,
        )
        .unwrap(),
        None,
    )
    .unwrap();
    let work = |faces| {
        let indices = [0, 1, 2].repeat(faces);
        let source = precision_fixture(
            StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(&[
                0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0,
            ])),
            TopologyKind::TriangleList,
            Some(&indices),
        );
        let mut control = Control::default();
        let plan = GeometrySpacePlan::try_new(&source, conversion, &mut control).unwrap();
        assert_eq!(plan.changed_primitives, 1);
        control.completed
    };
    assert_eq!(work(32), work(4096));
}
