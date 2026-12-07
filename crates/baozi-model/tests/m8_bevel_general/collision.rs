use baozi_model::ModelErrorKind;
use baozi_model::mesh::PolyMesh;
use baozi_model::ops::{ShellDirection, make_shell};
use baozi_model::primitives::{extrude_profile, make_box};
use baozi_model::profile::Profile2D;
use baozi_model::selector::{EdgeSelector, SelectorAssertion};

use super::support::{
    append_faces, bevel, face, ledger, polygon_mesh, select_edges, tag, tagged_faces, validate,
};

fn cut_box(lo: f64, hi: f64, z: [f64; 2], width: f64) -> PolyMesh {
    let mut ring = vec![[lo + width, lo], [hi, lo], [hi, hi], [lo, hi]];
    if width > 0.0 {
        ring.push([lo, lo + width]);
    }
    prism_xy(&ring, z)
}

fn prism_xy(ring: &[[f64; 2]], z: [f64; 2]) -> PolyMesh {
    let n = ring.len();
    let positions = z
        .into_iter()
        .flat_map(|z| ring.iter().map(move |&[x, y]| [x, y, z]))
        .collect();
    let mut faces = vec![face((0..n).rev()), face(n..2 * n)];
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push(face([i, j, j + n, i + n]));
    }
    polygon_mesh(positions, faces)
}

fn triple_shell(width: f64) -> PolyMesh {
    let mut outer = cut_box(0.0, 10.0, [0.0, 10.0], width);
    let inner = cut_box(0.25, 9.75, [0.25, 9.75], width);
    let island = cut_box(0.59375, 0.65625, [4.96875, 5.03125], 0.0);
    for (component, reversed) in [(inner, true), (island, false)] {
        let offset = outer.positions.len() as u32;
        outer.positions.extend(component.positions);
        append_faces(&mut outer.faces, component.faces, offset, reversed);
    }
    outer.rebuild_adjacency().unwrap();
    outer
}

#[test]
fn reflex_v_notch_intermediate_rails_cannot_cross() {
    // At the tip the two top edges enclose a 331.93° material angle.
    let mut mesh = prism_xy(
        &[
            [-10.0, -8.0],
            [12.0, -8.0],
            [12.0, -1.0],
            [4.0, -1.0],
            [0.0; 2],
            [4.0, 1.0],
            [12.0, 1.0],
            [12.0, 8.0],
            [-10.0, 8.0],
        ],
        [-8.0, 0.0],
    );
    validate(&mesh);
    let selection = select_edges(&mut mesh, |ends| ends.contains(&[0.0; 3]));
    assert_eq!(selection.select(&mesh).unwrap().len(), 3);
    // Linear endpoints would start the mid rails at -1.5 although they meet at
    // -4*(1 - 1/√2). A corrected miter must validate as a whole surface.
    match bevel(&mesh, &selection, 1.0, 2, 3) {
        Ok(out) => {
            validate(&out);
            assert!(tagged_faces(&out, "bevel").count() >= 6);
        }
        Err(err) => assert_eq!(err.kind, ModelErrorKind::InvalidRecipe, "{err}"),
    }
}

#[test]
fn opposing_concave_fillets_in_a_u_channel_cannot_pass_through_each_other() {
    let profile = Profile2D::from_loops(
        vec![
            [0., 0.],
            [5., 0.],
            [5., 4.],
            [3., 4.],
            [3., 1.],
            [2., 1.],
            [2., 4.],
            [0., 4.],
        ],
        vec![],
    )
    .unwrap();
    let mesh = extrude_profile(&profile, 5.0, None, None).unwrap();
    validate(&mesh);
    for segments in [2, 4] {
        let smaller = bevel(&mesh, &EdgeSelector::Concave, 0.2, segments, 2).unwrap();
        assert!(validate(&smaller).signed_volume > mesh.signed_volume());
        let err = bevel(&mesh, &EdgeSelector::Concave, 0.6, segments, 2).unwrap_err();
        assert_eq!(
            err.kind,
            ModelErrorKind::InvalidRecipe,
            "k={segments}: {err}"
        );
    }
}

#[test]
fn a_thin_shell_rejects_an_outer_bevel_that_pierces_the_inner_cavity() {
    let source = make_box([6.0; 3]).unwrap();
    let shell = make_shell(
        &source,
        0.2,
        ShellDirection::Inward,
        None,
        &SelectorAssertion::ExactCount(0),
        &mut ledger(),
        None,
    )
    .unwrap();
    validate(&shell);
    let outer = EdgeSelector::Not(Box::new(tag("shell_inner")));
    for segments in [1, 3] {
        validate(&bevel(&shell, &outer, 0.1, segments, 12).unwrap());
        let err = bevel(&shell, &outer, 0.9, segments, 12).unwrap_err();
        assert_eq!(
            err.kind,
            ModelErrorKind::InvalidRecipe,
            "k={segments}: {err}"
        );
    }
}

#[test]
fn matching_chamfers_stay_apart_throughout_the_sweep() {
    let mut shell = make_shell(
        &make_box([10.0; 3]).unwrap(),
        0.25,
        ShellDirection::Inward,
        None,
        &SelectorAssertion::ExactCount(0),
        &mut ledger(),
        None,
    )
    .unwrap();
    shell.positions.iter_mut().for_each(|point| {
        point.iter_mut().for_each(|coordinate| *coordinate += 5.0);
    });
    validate(&shell);
    let selector = matching_edges(&mut shell);
    for width in [0.125, 0.75, 1.0, 1.25, 2.0] {
        let out =
            bevel(&shell, &selector, width, 1, 2).unwrap_or_else(|err| panic!("w={width}: {err}"));
        validate(&out);
    }
}

fn matching_edges(source: &mut PolyMesh) -> EdgeSelector {
    select_edges(source, |ends| {
        [0.0, 0.25]
            .into_iter()
            .any(|p| ends.iter().all(|&[x, y, _]| [x, y] == [p, p]))
    })
}

#[test]
fn triple_shell_rejects_tunneling_even_when_both_endpoints_are_valid() {
    let mut source = triple_shell(0.0);
    validate(&source);
    validate(&triple_shell(2.0));
    for width in [0.75, 1.0, 1.25] {
        let err = triple_shell(width)
            .validate_surface_mesh(&mut ledger(), None)
            .unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::NonManifoldInput, "w={width}");
    }

    // Both cut planes move past the island at x + y = 1.25.
    let selector = matching_edges(&mut source);
    validate(&bevel(&source, &selector, 0.125, 1, 2).unwrap());
    for width in [0.75, 1.0, 1.25, 2.0] {
        let err = bevel(&source, &selector, width, 1, 2).unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::InvalidRecipe, "w={width}: {err}");
        assert!(err.message.contains("swept collision"), "w={width}: {err}");
    }
}
