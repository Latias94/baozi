use baozi_core::{
    AttributeDomain, LogicalMesh, Material, MaterialId, Positions, Primitive, Scene, SceneSpace,
    TopologyKind, TypedAttribute,
};
use baozi_postprocess::{
    GenerateNormals, NormalMode, PassContext, Pipeline, PostProcessDiagnosticSubject,
    PostProcessErrorKind, PostProcessPass,
};

fn material_split(extent: f64, groups: [Option<u32>; 2]) -> Scene {
    let primitives = [
        [[0., 0., 0.], [extent, 0., 0.], [0., extent, 0.]],
        [[0., 0., 0.], [0., 0., 2. * extent], [extent, 0., 0.]],
    ]
    .into_iter()
    .zip(groups)
    .enumerate()
    .map(|(index, (positions, group))| {
        let mut primitive =
            Primitive::new(TopologyKind::Triangles, Positions::F64(positions.to_vec()));
        primitive.material = Some(MaterialId::new(index as u32));
        primitive.smoothing_groups = group.map(|group| vec![group]);
        primitive
    })
    .collect();
    Scene {
        meshes: vec![LogicalMesh::new(primitives)],
        materials: vec![Material::default(); 2],
        space: SceneSpace::GLTF,
        ..Default::default()
    }
}

fn generate(scene: &mut Scene, angle_degrees: f32, overwrite: bool) {
    Pipeline::new()
        .with(
            GenerateNormals::default()
                .with_mode(NormalMode::Smooth {
                    max_angle_radians: angle_degrees.to_radians(),
                })
                .with_overwrite(overwrite),
        )
        .run(scene)
        .unwrap();
}

fn corner_normals(primitive: &Primitive) -> &[[f32; 3]] {
    let normals = primitive.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Corner);
    &normals.values
}

#[test]
fn smooth_normal_generation_ignores_an_unreferenced_nan_vertex() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F64(vec![
            [0., 0., 0.],
            [f64::NAN, 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
        ]),
    );
    primitive.indices = Some(vec![0, 2, 3, 0, 4, 2]);
    let mut scene = Scene {
        meshes: vec![LogicalMesh::new(vec![primitive])],
        space: SceneSpace::GLTF,
        ..Default::default()
    };

    // Exercise the pass before whole-scene validation checks every position.
    GenerateNormals::new(NormalMode::Smooth {
        max_angle_radians: 95.0_f32.to_radians(),
    })
    .run(&mut scene, &mut PassContext::default())
    .unwrap();

    let primitive = &scene.meshes[0].primitives[0];
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    let shared = [0., diagonal, diagonal];
    assert_eq!(
        corner_normals(primitive),
        &[shared, shared, [0., 0., 1.], shared, [0., 1., 0.], shared]
    );
    assert!(primitive.positions.get_f64(1)[0].is_nan());
}

#[test]
fn explicit_group_smooths_a_material_split_with_native_f64_area_weights() {
    for exponent in [-600, 600] {
        let mut scene = material_split(2.0_f64.powi(exponent), [Some(7), Some(7)]);
        generate(&mut scene, 95., false);

        let primitives = &scene.meshes[0].primitives;
        let left = corner_normals(&primitives[0]);
        let right = corner_normals(&primitives[1]);
        let weight = 5.0_f32.sqrt().recip();
        for normal in [left[0], left[1], right[0], right[2]] {
            for (actual, expected) in normal.into_iter().zip([0., 2. * weight, weight]) {
                assert!((actual - expected).abs() < 1.0e-6, "{normal:?}");
            }
        }
        assert_eq!(left[2], [0., 0., 1.]);
        assert_eq!(right[1], [0., 1., 0.]);
    }
}

#[test]
fn only_matching_explicit_nonzero_groups_within_the_crease_smooth() {
    for (groups, angle) in [
        ([None, None], 95.),
        ([None, Some(1)], 95.),
        ([Some(1), Some(2)], 95.),
        ([Some(0), Some(0)], 95.),
        ([Some(7), Some(7)], 80.),
    ] {
        let mut scene = material_split(1., groups);
        generate(&mut scene, angle, false);

        let primitives = &scene.meshes[0].primitives;
        assert_eq!(corner_normals(&primitives[0]), &[[0., 0., 1.]; 3]);
        assert_eq!(corner_normals(&primitives[1]), &[[0., 1., 0.]; 3]);
    }
}

#[test]
fn authored_normals_do_not_join_the_group_without_overwrite() {
    let mut scene = material_split(1., [Some(7), Some(7)]);
    let authored = TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[1., 0., 0.]; 3],
    };
    scene.meshes[0].primitives[0].normals = Some(authored.clone());
    let mut overwritten = scene.clone();

    generate(&mut scene, 95., false);
    let primitives = &scene.meshes[0].primitives;
    assert_eq!(primitives[0].normals.as_ref(), Some(&authored));
    assert_eq!(corner_normals(&primitives[1]), &[[0., 1., 0.]; 3]);

    generate(&mut overwritten, 95., true);
    let primitives = &overwritten.meshes[0].primitives;
    let normal = corner_normals(&primitives[0])[0];
    assert_eq!(normal, corner_normals(&primitives[1])[0]);
    assert!(normal[1] > 0. && normal[2] > 0.);
}

#[test]
fn the_same_explicit_group_does_not_cross_meshes() {
    let mut scene = material_split(1., [Some(7), Some(7)]);
    let right = scene.meshes[0].primitives.pop().unwrap();
    scene.meshes.push(LogicalMesh::new(vec![right]));
    generate(&mut scene, 95., false);

    assert_eq!(
        corner_normals(&scene.meshes[0].primitives[0]),
        &[[0., 0., 1.]; 3]
    );
    assert_eq!(
        corner_normals(&scene.meshes[1].primitives[0]),
        &[[0., 1., 0.]; 3]
    );
}

#[test]
fn opposite_faces_cancel_across_differently_scaled_primitives() {
    let mut scene = material_split(1., [Some(7), Some(7)]);
    let right = &mut scene.meshes[0].primitives[1];
    right.positions = Positions::F64(vec![
        [0., 0., 0.],
        [0., 1., 0.],
        [1., 0., 0.],
        [8., 0., 0.],
        [9., 0., 0.],
        [8., 1., 0.],
    ]);
    right.smoothing_groups = Some(vec![7, 0]);
    let warnings = Pipeline::new()
        .with(GenerateNormals::new(NormalMode::Smooth {
            max_angle_radians: std::f32::consts::PI,
        }))
        .run(&mut scene)
        .unwrap();

    let primitives = &scene.meshes[0].primitives;
    assert_eq!(corner_normals(&primitives[0]), &[[0., 1., 0.]; 3]);
    assert_eq!(&corner_normals(&primitives[1])[..3], &[[0., 1., 0.]; 3]);
    assert_eq!(&corner_normals(&primitives[1])[3..], &[[0., 0., 1.]; 3]);
    assert_eq!(warnings.len(), 2);
    assert!(
        warnings
            .iter()
            .all(|warning| warning.message.contains("3 corners"))
    );
}

#[test]
fn a_primitive_can_have_local_and_shared_groups_at_the_same_position() {
    let mut scene = material_split(1.0, [Some(7), Some(7)]);
    let left = &mut scene.meshes[0].primitives[0];
    let Positions::F64(positions) = &mut left.positions else {
        unreachable!();
    };
    positions.extend([
        [-0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 2.0],
        [1.0, 0.0, 0.0],
    ]);
    left.smoothing_groups = Some(vec![7, 9, 9]);
    let Positions::F64(positions) = &mut scene.meshes[0].primitives[1].positions else {
        unreachable!();
    };
    positions[0][0] = -0.0;

    generate(&mut scene, 95.0, false);

    let primitives = &scene.meshes[0].primitives;
    let left = corner_normals(&primitives[0]);
    let right = corner_normals(&primitives[1]);
    assert_eq!(left[0], right[0]);
    assert_eq!(left[3], left[6]);
    assert!(left[0][1] > left[0][2] && left[0][2] > 0.0 && left[0][0] == 0.0);
    assert!(left[3][1] > left[3][0] && left[3][0] > 0.0 && left[3][2] == 0.0);
}

#[test]
fn cancelling_directions_preserve_the_small_area_contribution() {
    let origin = [0.0; 3];
    let x = [1.0, 0.0, 0.0];
    let y = [0.0, 1.0, 0.0];
    let small = 2.0_f64.powi(-30);
    let positions = [
        [origin, x, y],
        [origin, [small, 0.0, 0.0], [0.0, small, -small]],
        [origin, y, x],
        [origin, x, y],
        [origin, y, x],
    ];
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F64(
            positions
                .into_iter()
                .flatten()
                .chain([[1.0e30; 3]])
                .collect(),
        ),
    );
    primitive.indices = Some((0..15).collect());
    primitive.smoothing_groups = Some(vec![7; 5]);
    let mut scene = Scene {
        meshes: vec![LogicalMesh::new(vec![primitive])],
        space: SceneSpace::GLTF,
        ..Scene::default()
    };

    generate(&mut scene, 180.0, false);

    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    let normals = corner_normals(&scene.meshes[0].primitives[0]);
    for normal in normals.iter().step_by(3) {
        assert_eq!(*normal, [0.0, diagonal, diagonal]);
    }
}

#[test]
fn identical_directions_still_validate_groups_and_report_degenerate_faces() {
    let mut scene = material_split(1., [Some(7), None]);
    scene.meshes[0].primitives.truncate(1);
    let primitive = &mut scene.meshes[0].primitives[0];
    let Positions::F64(positions) = &mut primitive.positions else {
        unreachable!();
    };
    positions.extend([[0., -0., 0.], [1., 0., 0.], [0., 1., -0.]]);
    positions.extend([[0.; 3]; 3]);
    primitive.smoothing_groups = Some(vec![7, 0, 7]);
    let mut malformed = scene.clone();
    malformed.meshes[0].primitives[0]
        .smoothing_groups
        .as_mut()
        .unwrap()
        .pop();
    let pipeline = Pipeline::new().with(GenerateNormals::default());

    let error = pipeline.run(&mut malformed).unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::Invalid(message) if message == "invalid triangle smoothing group count"
    ));
    assert!(malformed.meshes[0].primitives[0].normals.is_none());

    let warnings = pipeline.run(&mut scene).unwrap();
    let normals = corner_normals(&scene.meshes[0].primitives[0]);
    assert_eq!(&normals[..6], &[[0., 0., 1.]; 6]);
    assert_eq!(&normals[6..], &[[0., 1., 0.]; 3]);
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0].subject,
        Some(PostProcessDiagnosticSubject::Primitive {
            mesh: 0,
            primitive: 0
        })
    );
    assert_eq!(
        warnings[0].message,
        "used fallback normals for 1 degenerate faces and 0 corners with cancelling contributions"
    );
}
