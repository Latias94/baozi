use super::*;

#[test]
fn catmull_clark_reaches_csg_with_the_delivered_geometry() {
    use baozi_model::csg::ManifoldSolid;
    use baozi_model::math::{IDENTITY, cross};

    let mesh = refine(&make_box([2.0; 3]).unwrap(), CatmullClark, &[]);
    let solid =
        ManifoldSolid::from_mesh(&mesh, &IDENTITY, None, &mut ledger(), CsgControl::default())
            .unwrap();
    let surface = solid.reconstruct_surface(180.0).unwrap();
    assert_eq!((surface.positions.len(), surface.triangles.len()), (26, 48));
    let volume = surface
        .triangles
        .iter()
        .map(|tri| {
            let [a, b, c] = tri.vertices.map(|v| surface.positions[v as usize]);
            dot(a, cross(b, c)) / 6.0
        })
        .sum::<f64>();
    near(volume, 10.0 / 3.0, 1e-12);
    let diagonal = [[5.0 / 9.0; 3], [0.0, 0.0, 1.0]];
    let sides = edge_normals(
        surface.triangles.iter().map(|tri| {
            (
                tri.vertices.map(|v| surface.positions[v as usize]),
                tri.normals,
            )
        }),
        diagonal,
    );
    assert_eq!(sides.len(), 2, "CSG changed the selected quad diagonal");
}

#[cfg(feature = "csg")]
#[test]
fn csg_preserves_both_sides_of_the_crease_after_a_large_translation() {
    use baozi_model::csg::ManifoldSolid;
    use baozi_model::math::{IDENTITY, translate};

    let (mesh, rule) = sharp_box(1.0);
    let mesh = refine(&mesh, CatmullClark, &[rule]);
    let solid =
        ManifoldSolid::from_mesh(&mesh, &IDENTITY, None, &mut ledger(), CsgControl::default())
            .unwrap();
    let offset = f64::from(1_u32 << 28);
    let normals = |solid: &ManifoldSolid, x| {
        let surface = solid.reconstruct_surface(180.0).unwrap();
        let sides = edge_normals(
            surface.triangles.iter().map(|tri| {
                (
                    tri.vertices.map(|id| surface.positions[id as usize]),
                    tri.normals,
                )
            }),
            [[1., 0., 1.], [5.0 / 9.0; 3]].map(|[a, b, c]| [a + x, b, c]),
        );
        let [left, right] = sides[..] else {
            panic!("expected two sides of the hard edge")
        };
        for (a, b) in left.into_iter().zip(right) {
            assert!(dot(a, b) < 0.99, "CSG smoothed the crease at X offset {x}");
        }
        sides
    };
    let expected = normals(&solid, 0.0);
    let shifted = solid.transform(&translate([offset, 0.0, 0.0])).unwrap();
    let actual = normals(&shifted, offset);
    for side in expected {
        assert!(actual.iter().any(|other| {
            side.into_iter()
                .zip(other)
                .all(|(a, &b)| length(sub(a, b)) < 1e-6)
        }));
    }
}

#[cfg(feature = "csg")]
#[test]
fn boolean_retains_the_cut_child_of_a_crease_and_its_seam() {
    use baozi_model::csg::{BooleanOp, CsgEngineKind, ManifoldSolid};
    use baozi_model::math::{IDENTITY, translate};

    let (source, rule) = sharp_box(1.0);
    let source = refine(&source, CatmullClark, &[rule]);
    let mut ledger = ledger();
    let control = CsgControl::default();
    let stock = ManifoldSolid::from_mesh(&source, &IDENTITY, None, &mut ledger, control).unwrap();
    let cutter = ManifoldSolid::from_mesh(
        &make_box([4.0; 3]).unwrap(),
        &translate([0.0, -1.75, 0.0]),
        None,
        &mut ledger,
        control,
    )
    .unwrap();
    let surface = stock
        .boolean(
            &cutter,
            BooleanOp::Intersection,
            CsgEngineKind::Exact,
            &mut ledger,
            control,
        )
        .unwrap()
        .reconstruct_surface(180.0)
        .unwrap();
    assert!(surface.boolean_seam_edge_count > 0);
    let stock_id = *stock.provenance().runs.keys().next().unwrap();
    let sides = edge_normals(
        surface
            .triangles
            .iter()
            .filter(|tri| tri.run_original_id == stock_id)
            .map(|tri| {
                (
                    tri.vertices.map(|v| surface.positions[v as usize]),
                    tri.normals,
                )
            }),
        [[1.0, 0.0, 1.0], [0.8, 0.25, 0.8]],
    );
    assert_eq!(
        sides.len(),
        2,
        "expected two retained stock faces at the cut crease"
    );
    assert!(dot(sides[0][0], sides[1][0]) < 0.99);
}
