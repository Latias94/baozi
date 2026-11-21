#![cfg(all(feature = "format-obj", feature = "postprocess"))]

use std::fmt::Write as _;

use baozi::{
    AttributeData, AttributeDomain, AttributeElement, Importer, TopologyKind,
    postprocess::{
        ExistingNormals, NormalMode, NormalOptions, PostProcessControl, PostProcessOutcome,
        TrianglePreparationOptions, prepare_triangles,
    },
};

#[test]
fn smooth_fold_cancels_opposite_projections_in_every_axis_order() {
    let positions = [
        [0.0, -1.016_439_5e-20_f32, -0.46875],
        [-1.084_202_2e-19, 1.525_878_9e-5, 1.540_744e-32],
        [-5.421_011e-20, -1.0, -1.818_989_4e-12],
        [5.421_011e-20, 1.525_878_9e-5, 1.540_744e-32],
    ];
    // The two triangles have opposite YZ determinants and equal projections onto YZ.
    // These are the rounded components of their exact stored-F32 area-vector sum.
    let normal = [0.0, 0.424_433_9, 0.905_458_9];
    let importer = Importer::new().unwrap();
    for rotation in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        let mut obj = String::from("o fold\ns 1\n");
        for position in positions {
            let [x, y, z] = rotation.map(|axis| position[axis]);
            writeln!(obj, "v {x} {y} {z}").unwrap();
        }
        obj.push_str("f 1 2 3\nf 1 3 4\n");
        let (mut scene, _) = importer
            .read_bytes("fold.obj", obj.as_bytes())
            .unwrap()
            .into_parts();
        let id = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let report = prepare_triangles(
            &mut scene,
            &[id],
            TrianglePreparationOptions {
                normals: Some(NormalOptions {
                    mode: NormalMode::Smooth,
                    existing: ExistingNormals::Replace,
                }),
                ..TrianglePreparationOptions::default()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        let PostProcessOutcome::Geometry(geometry) = report.outcome() else {
            panic!("expected generated normals");
        };
        let primitive = geometry.resolve_primitive(&scene, id).unwrap();
        let normals = primitive.normals(AttributeDomain::Vertex).unwrap();
        let indices = primitive.indices().unwrap();
        let expected = rotation.map(|axis| normal[axis]);
        for corner in [0, 2, 3, 4] {
            let Some(AttributeElement::F32(rows)) = normals.element(indices[corner] as usize)
            else {
                panic!("missing normal for shared vertex");
            };
            assert_eq!(rows.len(), 3);
            for (&actual, expected) in rows.iter().zip(expected) {
                assert!((actual - expected).abs() <= 2.0 * f32::EPSILON, "{rows:?}");
            }
        }
    }
}

#[test]
fn obj_smooth_is_invariant_to_unrelated_sharing_and_source_ordinals() {
    const A: &str = "17592186044416 1.7763568394002505e-14 0";
    const B: &str = "-1152921504606846976 -2097152 0";
    const C: &str = "-0.01171875 -540431955284459520 0";
    const POSITIONS: [&str; 7] = [
        A,
        B,
        C,
        A,
        B,
        "-0.01171875 -540431955284459520 1",
        "0.98828125 -540431955284459520 0",
    ];
    let y = [0.0, 1.0, 0.0];
    let z = [0.0, 0.0, 1.0];
    let negative_z = [0.0, 0.0, -1.0];
    let diagonal = [
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let importer = Importer::new().unwrap();

    for order in [[2, 3, 4, 0, 1, 5, 6], [0, 1, 2, 3, 4, 5, 6]] {
        let mut obj = String::from("o smoothing\n");
        let mut ordinals = [0; 7];
        for (index, vertex) in order.into_iter().enumerate() {
            writeln!(obj, "v {}", POSITIONS[vertex]).unwrap();
            ordinals[vertex] = index + 1;
        }
        obj.push_str("v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nvt 0 0\nvt 1 0\nvt 0 1\ns 1\n");
        // The two large, opposed triangles share only C. Their exact sum there leaves +Y.
        for vertices in [[2, 3, 4], [0, 2, 1], [2, 5, 6]] {
            let [a, b, c] = vertices.map(|vertex| ordinals[vertex]);
            writeln!(obj, "f {a} {b} {c}").unwrap();
        }
        obj.push_str("s 2\nf 8 9 10\nl 8 9\n");

        for (select_both, last_group) in [(false, 2), (true, 3), (true, 2)] {
            let bytes = format!("{obj}s {last_group}\nf 8/1 11/2 9/3\n");
            let (mut scene, _) = importer
                .read_bytes("smoothing.obj", bytes.as_bytes())
                .unwrap()
                .into_parts();
            let primitives = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .collect::<Vec<_>>();
            assert_eq!(primitives.len(), 3);
            assert_eq!(primitives[1].topology(), TopologyKind::LineList);
            let targets = [primitives[2].id(), primitives[0].id()];
            let selection = if select_both {
                &targets[..]
            } else {
                &targets[1..]
            };
            let report = prepare_triangles(
                &mut scene,
                selection,
                TrianglePreparationOptions {
                    normals: Some(NormalOptions {
                        mode: NormalMode::Smooth,
                        existing: ExistingNormals::Replace,
                    }),
                    ..TrianglePreparationOptions::default()
                },
                PostProcessControl::default(),
            )
            .unwrap();
            let PostProcessOutcome::Geometry(geometry) = report.outcome() else {
                panic!("expected generated normals");
            };
            let surface = geometry.resolve_primitive(&scene, targets[1]).unwrap();
            let normals = surface.normals(AttributeDomain::Corner).unwrap();
            let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
                panic!("expected F32 Corner normals");
            };
            let (rows, tail) = values.as_chunks::<3>();
            assert!(tail.is_empty());
            assert_eq!(rows.len(), 12);
            let edge_normal = if select_both && last_group == 2 {
                diagonal
            } else {
                z
            };
            assert_eq!(&rows[9..11], &[edge_normal; 2]);
            assert_eq!(
                &rows[..9],
                &[y, z, z, negative_z, y, negative_z, y, y, y],
                "source order {order:?}, select both {select_both}, last group {last_group}",
            );
        }
    }
}
