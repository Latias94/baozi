use baozi_core::*;
use baozi_postprocess::*;

use super::scene_with;

fn scene_with_morph(primitive: Primitive) -> Scene {
    let mut scene = scene_with(primitive);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.);
    scene
}

#[test]
fn sanitize_zeroes_only_non_finite_morph_direction_rows() {
    let mut primitive = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.; 3]; 4]));
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[0., 0., 1.]; 4],
    });
    primitive.tangents = Some(TangentAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[1., 0., 0., 1.]; 4],
        basis: TangentBasis::SignInW,
    });
    primitive.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_normals(Some(MorphDelta::Dense(vec![
                [0.25, 0., 0.],
                [0.25, f32::NAN, 0.],
                [0.; 3],
                [0., 0.5, 0.],
            ])))
            .with_tangents(Some(MorphDelta::Sparse {
                indices: vec![0, 2, 3],
                values: vec![[0., 1., 0.], [0., 1., f32::INFINITY], [-0.5, 0., 0.]],
            })),
    );
    let mut scene = scene_with_morph(primitive);
    scene.meshes[0].primitives[0].bounds = Some(Aabb::new([1.; 3].into(), [0.; 3].into()));

    let mut context = PassContext::new().with_max_diagnostics(1);
    let stats = SanitizeInvalidData
        .run_with_stats(&mut scene, &mut context)
        .unwrap();
    assert_eq!(stats.primitives_sanitized, 1);
    assert_eq!(context.dropped_diagnostics(), 1);

    let target = &scene.meshes[0].primitives[0].morph_deltas[0];
    assert_eq!(
        target.normals,
        Some(MorphDelta::Dense(vec![
            [0.25, 0., 0.],
            [0.; 3],
            [0.; 3],
            [0., 0.5, 0.],
        ]))
    );
    assert_eq!(
        target.tangents,
        Some(MorphDelta::Sparse {
            indices: vec![0, 2, 3],
            values: vec![[0., 1., 0.], [0.; 3], [-0.5, 0., 0.]],
        })
    );
    assert_eq!(scene.meshes[0].primitives[0].bounds, None);
    assert_eq!(context.diagnostics()[0].pass, "sanitize_invalid_data");
    assert_eq!(
        context.diagnostics()[0].subject,
        Some(PostProcessDiagnosticSubject::Primitive {
            mesh: 0,
            primitive: 0,
        })
    );
    assert_eq!(
        SanitizeInvalidData
            .run_with_stats(&mut scene, &mut context)
            .unwrap(),
        SanitizeInvalidDataStats::default()
    );
    scene.validate().unwrap();
}

#[test]
fn sanitize_clears_invalid_bounds_and_preserves_valid_bounds() {
    let valid = Aabb::new(Vec3::new(-1., 0., 0.), Vec3::new(1., 0., 0.));
    let bounds = [
        valid,
        Aabb::new(Vec3::new(f32::NAN, 0., 0.), valid.max),
        Aabb::new(valid.min, Vec3::new(1., f32::INFINITY, 0.)),
        Aabb::new(Vec3::new(2., 0., 0.), valid.max),
        valid,
    ];
    let mut scene = scene_with(Primitive::new(TopologyKind::Points, Positions::default()));
    scene.meshes[0].primitives = bounds
        .into_iter()
        .enumerate()
        .map(|(index, bounds)| {
            let mut primitive = Primitive::new(
                TopologyKind::Points,
                Positions::F32(if index == 4 { vec![] } else { vec![[0.; 3]] }),
            );
            primitive.bounds = Some(bounds);
            primitive
        })
        .collect();

    let warnings = Pipeline::new()
        .with(SanitizeInvalidData)
        .run(&mut scene)
        .unwrap();

    let primitives = &scene.meshes[0].primitives;
    assert_eq!(primitives[0].bounds, Some(valid));
    assert!(primitives[1..].iter().all(|value| value.bounds.is_none()));
    assert_eq!(warnings.len(), 4);
    for (index, warning) in warnings.iter().enumerate() {
        assert_eq!(warning.pass, "sanitize_invalid_data");
        assert_eq!(
            warning.subject,
            Some(PostProcessDiagnosticSubject::Primitive {
                mesh: 0,
                primitive: index + 1,
            })
        );
        assert!(
            warning
                .message
                .contains(&format!("primitive {}", index + 1))
        );
        assert!(warning.message.contains("bounds"));
    }
}

#[test]
fn sanitize_rejects_non_finite_morph_positions_and_invalid_sparse_indices() {
    let cases = [
        (
            MorphDelta::Dense(vec![[0.; 3], [0., 0., f32::INFINITY]]),
            "non-finite morph positions",
        ),
        (
            MorphDelta::Sparse {
                indices: vec![1, 0],
                values: vec![[0.; 3]; 2],
            },
            "invalid sparse morph vertex indices",
        ),
    ];
    for (positions, message) in cases {
        let mut primitive = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.; 3]; 2]));
        primitive
            .morph_deltas
            .push(MorphTargetDeltas::default().with_positions(Some(positions)));
        let mut scene = scene_with_morph(primitive);
        let error = Pipeline::new()
            .with(SanitizeInvalidData)
            .run(&mut scene)
            .unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(text) if text == message));
    }
}

#[test]
fn remove_degenerates_keeps_pose_dependent_faces_and_aligned_attributes() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [2., 0., 0.],
            [1., 1., 0.],
        ]),
    );
    primitive.indices = Some(vec![0, 1, 2, 0, 0, 1, 0, 1, 3, 1, 4, 2]);
    primitive.smoothing_groups = Some(vec![3, 5, 7, 9]);
    let texcoords: Vec<_> = (0..12).map(|index| [index as f32, 0.25]).collect();
    primitive.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Corner,
        values: TexcoordValues::Vec2(texcoords.clone()),
    });
    let morph = MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
        indices: vec![3, 4],
        values: vec![[0., 0., 1.], [0., 1., 0.]],
    }));
    primitive.morph_deltas.push(morph.clone());
    let positions = primitive.positions.clone();
    let mut scene = scene_with_morph(primitive);
    let mut quality = scene.clone();

    let warnings = Pipeline::new()
        .with(RemoveDegenerates)
        .run(&mut scene)
        .unwrap();

    let result = &scene.meshes[0].primitives[0];
    assert_eq!(
        result.indices.as_deref().unwrap(),
        &[0, 1, 2, 0, 1, 3, 1, 4, 2]
    );
    assert_eq!(result.smoothing_groups.as_deref().unwrap(), &[3, 7, 9]);
    assert_eq!(result.texcoords[0].domain, AttributeDomain::Corner);
    assert_eq!(
        result.texcoords[0].values,
        TexcoordValues::Vec2([&texcoords[..3], &texcoords[6..]].concat())
    );
    assert_eq!(result.positions, positions);
    assert_eq!(result.morph_deltas, [morph]);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].pass, "remove_degenerates");
    assert_eq!(
        warnings[0].subject,
        Some(PostProcessDiagnosticSubject::Primitive {
            mesh: 0,
            primitive: 0,
        })
    );
    assert!(warnings[0].message.contains("removed 1 degenerate faces"));

    Pipeline::realtime_quality().run(&mut quality).unwrap();
    for primitive in [result, &quality.meshes[0].primitives[0]] {
        assert_eq!(primitive.face_count(), 3);
        let corners = primitive.triangle_corners(1).unwrap();
        let delta = primitive.morph_deltas[0].positions.as_ref().unwrap();
        let twice_area = |weight: f32| {
            let [a, b, c] = corners.map(|corner| {
                let vertex = primitive.vertex_index(corner);
                let offset = match delta {
                    MorphDelta::Dense(values) => values[vertex],
                    MorphDelta::Sparse { indices, values } => indices
                        .binary_search(&(vertex as u32))
                        .map_or([0.0; 3], |index| values[index]),
                    _ => unreachable!("fixture uses known morph rows"),
                };
                Vec3::from(primitive.positions.get_f32(vertex)) + Vec3::from(offset) * weight
            });
            (b - a).cross(c - a).length()
        };
        assert_eq!(twice_area(0.0), 0.0);
        assert_eq!(twice_area(1.0), 1.0);
    }
}

#[test]
fn remove_degenerates_keeps_faces_with_skinning_attributes_or_any_skinned_instance() {
    let mut primitive = Primitive::new(
        TopologyKind::Polygons,
        Positions::F32(vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.], [3., 0., 0.]]),
    );
    primitive.indices = Some(vec![0, 1, 2, 3, 0, 1, 2, 1]);
    primitive.polygon_face_sizes = Some(vec![4, 4]);
    let mut scene = scene_with(primitive.clone());
    let shared = MeshId(0);
    let rigid = scene.add_mesh(LogicalMesh::new(vec![primitive.clone()]));

    let influences = InfluenceRows::new(vec![0, 1, 2, 3, 4], vec![0, 0, 1, 1], vec![1.; 4]);
    primitive.influences = Some(influences.clone());
    let with_influences = scene.add_mesh(LogicalMesh::new(vec![primitive]));

    let unskinned_node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(unskinned_node, shared).unwrap();
    let skinned_node = scene.add_root_node(Node::new());
    let joint = scene.add_child_node(skinned_node, Node::new()).unwrap();
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let skinned = scene.add_mesh_instance(skinned_node, shared).unwrap();
    scene[skinned].skin = Some(skin);
    let instances = scene.mesh_instances.clone();
    scene.validate().unwrap();

    Pipeline::new()
        .with(RemoveDegenerates)
        .run(&mut scene)
        .unwrap();

    for mesh in [shared, with_influences] {
        let output = &scene[mesh].primitives[0];
        assert_eq!(output.indices.as_deref().unwrap(), [0, 1, 2, 3]);
        assert_eq!(output.polygon_face_sizes.as_deref().unwrap(), [4]);
    }
    assert_eq!(
        scene[with_influences].primitives[0].influences,
        Some(influences)
    );
    assert_eq!(scene[rigid].primitives[0].face_count(), 0);
    assert_eq!(scene.mesh_instances, instances);
    scene.validate().unwrap();
}

#[test]
fn triangulation_and_cleanup_keep_deformable_collinear_triangle_faces() {
    let mut primitive = Primitive::new(
        TopologyKind::Polygons,
        vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]].into(),
    );
    primitive.indices = Some(vec![2, 0, 1]);
    primitive.polygon_face_sizes = Some(vec![3]);
    primitive.smoothing_groups = Some(vec![7]);

    let mut morph = primitive.clone();
    morph.morph_deltas.push(
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![
            [0.; 3],
            [0., 1., 0.],
            [0.; 3],
        ]))),
    );
    let mut influenced = primitive.clone();
    influenced.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0, 0, 1],
        vec![1.; 3],
    ));
    let mut instanced = scene_with(primitive);
    let node = instanced.add_root_node(Node::new());
    let joint = instanced.add_child_node(node, Node::new()).unwrap();
    let skin = instanced.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let instance = instanced.add_mesh_instance(node, MeshId(0)).unwrap();
    instanced[instance].skin = Some(skin);

    for mut scene in [scene_with_morph(morph), scene_with(influenced), instanced] {
        let mut context = PassContext::new();
        Triangulate.run(&mut scene, &mut context).unwrap();
        let removed = RemoveDegenerates
            .run_and_drop_empty_primitives(&mut scene, &mut context)
            .unwrap();
        assert_eq!(removed, RemoveDegeneratesStats::default());
        let result = &scene.meshes[0].primitives[0];
        assert_eq!(result.topology, TopologyKind::Triangles);
        assert_eq!(result.indices.as_deref(), Some(&[2, 0, 1][..]));
        assert_eq!(result.smoothing_groups.as_deref(), Some(&[7][..]));
        assert!(context.diagnostics().is_empty());
        scene.validate().unwrap();
    }
}

#[test]
fn triangulation_preserves_a_deformable_polygon_when_any_face_cannot_be_lowered() {
    let mut primitive = Primitive::new(
        TopologyKind::Polygons,
        vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [2., 0., 0.],
            [3., 0., 0.],
            [4., 0., 0.],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2, 3, 0, 1, 4, 5, 6]);
    primitive.polygon_face_sizes = Some(vec![4, 5]);
    primitive.morph_deltas.push(
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![[0., 1., 0.]; 7]))),
    );
    let mut scene = scene_with_morph(primitive.clone());
    let mut context = PassContext::new();
    Triangulate.run(&mut scene, &mut context).unwrap();
    assert_eq!(scene.meshes[0].primitives[0], primitive);
    let [warning] = context.diagnostics() else {
        panic!("expected one triangulation warning");
    };
    assert_eq!(warning.severity, Severity::Warning);
    assert_eq!(
        warning.subject,
        Some(PostProcessDiagnosticSubject::Primitive {
            mesh: 0,
            primitive: 0,
        })
    );
    let removed = RemoveDegenerates
        .run_and_drop_empty_primitives(&mut scene, &mut context)
        .unwrap();
    assert_eq!(removed, RemoveDegeneratesStats::default());
    assert_eq!(scene.meshes[0].primitives[0], primitive);
    scene.validate().unwrap();
}

#[test]
fn expanding_existing_triangles_only_requires_memory_headroom() {
    for topology in [TopologyKind::TriangleStrip, TopologyKind::TriangleFan] {
        let source = scene_with(Primitive::new(
            topology,
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]].into(),
        ));
        let no_geometry_growth = PostProcessBudget {
            max_vertices: 0,
            max_indices: 0,
            ..PostProcessBudget::default()
        };
        let mut scene = source.clone();
        let mut context = PassContext::new().with_budget(PostProcessBudget {
            max_memory_bytes: 1,
            ..no_geometry_growth
        });
        let error = Triangulate.run(&mut scene, &mut context).unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::LimitExceeded(message)
            if message.contains("memory budget")),
            "{error}"
        );
        assert_eq!(scene, source);

        let mut context = PassContext::new().with_budget(no_geometry_growth);
        Triangulate.run(&mut scene, &mut context).unwrap();
        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        assert_eq!(primitive.face_count(), 2);
        assert_eq!(
            primitive.positions,
            source.meshes[0].primitives[0].positions
        );
    }
}

#[test]
fn triangulation_checks_quad_output_and_working_memory_before_reading_positions() {
    let mut quad = Primitive::new(
        TopologyKind::Polygons,
        vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]].into(),
    );
    quad.polygon_face_sizes = Some(vec![4]);
    let limits = PostProcessBudget {
        max_vertices: 0,
        max_indices: 6,
        ..PostProcessBudget::default()
    };
    let run = |scene: &mut Scene, budget| {
        Triangulate.run(scene, &mut PassContext::new().with_budget(budget))
    };
    let mut scene = scene_with(quad.clone());
    run(&mut scene, limits).unwrap();
    assert_eq!(scene.meshes[0].primitives[0].positions, quad.positions);
    assert_eq!(scene.meshes[0].primitives[0].face_count(), 2);

    let mut two_quads = scene_with(quad.clone());
    two_quads.meshes[0].primitives.push(quad.clone());
    let error = run(&mut two_quads, limits).unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::LimitExceeded(_)
    ));
    assert_eq!(
        two_quads.meshes[0].primitives[0],
        scene.meshes[0].primitives[0]
    );
    assert_eq!(two_quads.meshes[0].primitives[1], quad);

    let source = scene_with(quad.clone());
    let mut scene = source.clone();
    let no_triangles = PostProcessBudget {
        max_indices: 0,
        ..limits
    };
    let error = run(&mut scene, no_triangles).unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::LimitExceeded(_)
    ));
    assert_eq!(scene, source);

    // If budgeting runs after reading the polygon, this index produces Invalid instead.
    quad.indices = Some(vec![0, 1, 2, 4]);
    let source = scene_with(quad);
    for budget in [
        no_triangles,
        PostProcessBudget {
            max_memory_bytes: 1,
            ..limits
        },
    ] {
        let mut scene = source.clone();
        let error = run(&mut scene, budget).unwrap_err();
        assert!(matches!(
            error.kind(),
            PostProcessErrorKind::LimitExceeded(_)
        ));
        assert_eq!(scene, source);
    }
}

#[test]
fn referenced_bounds_exclude_removed_faces_and_empty_primitives() {
    let near = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
    let distant = [[100., 0., 0.], [101., 0., 0.], [102., 0., 0.]];
    let triangles = |points| Primitive::new(TopologyKind::Triangles, Positions::F32(points));
    let mut source = scene_with(triangles([near, distant].concat()));
    source.meshes[0]
        .primitives
        .push(triangles(distant.to_vec()));
    let mut context = PassContext::new();
    let mut scene = source.clone();

    let stats = RemoveDegenerates
        .run_with_stats(&mut scene, &mut context)
        .unwrap();
    assert_eq!(stats.faces_removed, 2);
    assert_eq!(stats.triangles_removed, 2);
    assert_eq!(stats.primitives_emptied, 1);
    assert_eq!(stats.empty_primitives_removed, 0);
    assert_eq!(scene.meshes[0].primitives[0].positions.len(), 6);
    assert_eq!(scene.meshes[0].primitives[1].corner_count(), 0);
    let stats = GenerateBounds
        .run_with_stats(&mut scene, &mut context)
        .unwrap();
    assert_eq!(stats.primitives_updated, 2);
    assert_eq!(stats.primitives_unchanged, 0);
    assert_eq!(scene.meshes[0].primitives[0].bounds.unwrap().max.x, 102.);
    assert!(scene.meshes[0].primitives[1].bounds.is_some());
    let stats = GenerateBounds
        .run_with_stats(&mut scene, &mut context)
        .unwrap();
    assert_eq!(stats.primitives_updated, 0);
    assert_eq!(stats.primitives_unchanged, 2);

    let bounds = GenerateBounds::referenced_only();
    let stats = bounds.run_with_stats(&mut scene, &mut context).unwrap();
    assert_eq!(stats.primitives_updated, 2);
    assert_eq!(stats.primitives_unchanged, 0);
    let near_bounds = Some(Aabb::new([0.; 3].into(), [1., 1., 0.].into()));
    assert_eq!(scene.meshes[0].primitives[0].bounds, near_bounds);
    assert_eq!(scene.meshes[0].primitives[1].bounds, None);
    let stats = bounds.run_with_stats(&mut scene, &mut context).unwrap();
    assert_eq!(stats.primitives_updated, 0);
    assert_eq!(stats.primitives_unchanged, 2);

    let mut context = PassContext::new();
    let stats = RemoveDegenerates
        .run_and_drop_empty_primitives(&mut source, &mut context)
        .unwrap();
    assert_eq!(stats.triangles_removed, 2);
    assert_eq!(stats.primitives_emptied, 1);
    assert_eq!(stats.empty_primitives_removed, 1);
    assert!(context.diagnostics().iter().any(|d| {
        d.code == "remove_degenerates.empty_primitive"
            && d.subject
                == Some(PostProcessDiagnosticSubject::Primitive {
                    mesh: 0,
                    primitive: 1,
                })
    }));
    Pipeline::new().with(bounds).run(&mut source).unwrap();
    assert_eq!(source.meshes[0].primitives.len(), 1);
    assert_eq!(source.meshes[0].primitives[0].bounds, near_bounds);
}

const OUTWARD_TETRAHEDRON: [[u32; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
const INWARD_TETRAHEDRON: [[u32; 3]; 4] = [[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]];
const TETRAHEDRON_NORMALS: [[f32; 3]; 4] =
    [[0., 0., -1.], [0., -1., 0.], [-1., 0., 0.], [1., 1., 1.]];

fn tetrahedron_positions(offset: f32) -> [[f32; 3]; 4] {
    [
        [offset, 0., 0.],
        [offset + 1., 0., 0.],
        [offset, 1., 0.],
        [offset, 0., 1.],
    ]
}

#[test]
fn infacing_repair_flips_a_sparsely_indexed_inward_shell() {
    const FIRST_VERTEX: u32 = 16;
    let mut positions = vec![[2.; 3]; FIRST_VERTEX as usize];
    positions.extend(tetrahedron_positions(0.));
    let positions = Positions::F32(positions);
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.clone());
    let shifted = |face: [u32; 3]| face.map(|index| index + FIRST_VERTEX);
    primitive.indices = Some(
        INWARD_TETRAHEDRON
            .map(shifted)
            .into_iter()
            .flatten()
            .collect(),
    );
    let mut scene = scene_with(primitive);

    let stats = FixInfacingNormals
        .run_with_stats(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(stats.shells_fixed, 1);
    assert_eq!(stats.nesting_work_used, 0);

    let repaired = &scene.meshes[0].primitives[0];
    assert_eq!(repaired.positions, positions);
    assert_eq!(
        repaired.indices.as_deref().unwrap(),
        OUTWARD_TETRAHEDRON.map(shifted).as_flattened()
    );
}

#[test]
fn infacing_repair_leaves_an_all_collinear_primitive_unchanged() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [-2., 0., 0.],
            [-1., 0., 0.],
            [1., 0., 0.],
            [2., 0., 0.],
        ]),
    );
    primitive.indices = Some(vec![0, 1, 2, 1, 2, 3]);
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Face,
        values: vec![[0., 0., -1.], [0., 1., 0.]],
    });
    let mut scene = scene_with(primitive.clone());

    Pipeline::new()
        .with(FixInfacingNormals)
        .run(&mut scene)
        .unwrap();

    assert_eq!(scene.meshes[0].primitives[0], primitive);
}

#[test]
fn infacing_repair_matches_signed_zero_across_a_seam_edge() {
    let mut positions = tetrahedron_positions(0.).to_vec();
    positions.extend([[-0., 0., 0.], [1., -0., 0.]]);
    let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F32(positions));
    let mut inward = INWARD_TETRAHEDRON;
    inward[0] = [4, 5, 2];
    primitive.indices = Some(inward.into_iter().flatten().collect());
    let mut scene = scene_with(primitive);

    Pipeline::new()
        .with(FixInfacingNormals)
        .run(&mut scene)
        .unwrap();

    let repaired = &scene.meshes[0].primitives[0];
    let mut outward = OUTWARD_TETRAHEDRON;
    outward[0] = [4, 2, 5];
    assert_eq!(repaired.indices.as_deref().unwrap(), outward.as_flattened());
    assert_eq!(
        repaired.positions.get_f32(4)[0].to_bits(),
        (-0.0_f32).to_bits()
    );
    assert_eq!(
        repaired.positions.get_f32(5)[1].to_bits(),
        (-0.0_f32).to_bits()
    );
}

#[test]
fn infacing_repair_flips_only_the_inward_closed_shell() {
    let [base, side_y, side_x, diagonal] = OUTWARD_TETRAHEDRON;
    let non_manifold = [base, side_y, side_x, diagonal, base];
    let shells: [&[[u32; 3]]; 4] = [
        &INWARD_TETRAHEDRON,
        &OUTWARD_TETRAHEDRON,
        &INWARD_TETRAHEDRON[..3],
        &non_manifold,
    ];
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(
            [0., 3., 6., 9.]
                .into_iter()
                .flat_map(tetrahedron_positions)
                .collect(),
        ),
    );
    let indices: Vec<_> = (0..)
        .zip(shells)
        .flat_map(|(shell, faces)| faces.iter().flatten().map(move |index| index + shell * 4))
        .collect();
    let groups: Vec<_> = (1..).take(indices.len() / 3).collect();
    let texcoords: Vec<_> = (0..indices.len())
        .map(|index| [index as f32, 0.25])
        .collect();
    let normals: Vec<_> = TETRAHEDRON_NORMALS
        .map(|normal| normal.map(|value| -value))
        .into_iter()
        .chain(TETRAHEDRON_NORMALS.into_iter().cycle())
        .take(groups.len())
        .collect();
    primitive.indices = Some(indices.clone());
    primitive.smoothing_groups = Some(groups.clone());
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Face,
        values: normals.clone(),
    });
    primitive.tangents = Some(TangentAttribute {
        domain: AttributeDomain::Corner,
        values: vec![[1., 0., 0., 1.]; indices.len()],
        basis: TangentBasis::MikkTSpace(0),
    });
    primitive.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Corner,
        values: TexcoordValues::Vec2(texcoords.clone()),
    });
    let mut scene = scene_with(primitive);

    let original = scene.clone();
    let mut context = PassContext::new();
    let stats = FixInfacingNormals
        .run_with_stats(&mut scene, &mut context)
        .unwrap();
    assert_eq!(stats.shells_fixed, 1);
    assert_eq!(stats.shells_unchanged, 1);
    assert_eq!(stats.shells_skipped_geometry, 2);
    assert_eq!(stats.shells_skipped_budget, 0);
    assert_eq!(stats.faces_flipped, 4);
    let diagnostics = context.diagnostics();
    assert_eq!(
        diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(),
        [
            "fix_normals.skipped_open_shell",
            "fix_normals.skipped_non_manifold",
        ]
    );
    assert!(diagnostics.iter().all(|d| {
        d.subject == Some(PostProcessDiagnosticSubject::Mesh(MeshId(0)))
            && d.severity == Severity::Warning
    }));

    let repaired = &scene.meshes[0].primitives[0];
    let repaired_indices = repaired.indices.as_deref().unwrap();
    assert_eq!(&repaired_indices[..12], OUTWARD_TETRAHEDRON.as_flattened());
    assert_eq!(&repaired_indices[12..], &indices[12..]);
    assert_eq!(repaired.smoothing_groups, Some(groups));
    let repaired_normals = repaired.normals.as_ref().unwrap();
    assert_eq!(repaired_normals.domain, AttributeDomain::Face);
    assert_eq!(&repaired_normals.values[..4], &TETRAHEDRON_NORMALS);
    assert_eq!(&repaired_normals.values[4..], &normals[4..]);
    let repaired_tangents = repaired.tangents.as_ref().unwrap();
    assert_eq!(repaired_tangents.domain, AttributeDomain::Corner);
    assert_eq!(repaired_tangents.values[..12], [[1., 0., 0., -1.]; 12]);
    assert!(
        repaired_tangents.values[12..]
            .iter()
            .all(|&value| value == [1., 0., 0., 1.])
    );
    let TexcoordValues::Vec2(repaired_uvs) = &repaired.texcoords[0].values else {
        panic!("expected two-component texture coordinates");
    };
    assert_eq!(
        &repaired_uvs[..12],
        &[
            texcoords[0],
            texcoords[2],
            texcoords[1],
            texcoords[3],
            texcoords[5],
            texcoords[4],
            texcoords[6],
            texcoords[8],
            texcoords[7],
            texcoords[9],
            texcoords[11],
            texcoords[10],
        ]
    );
    assert_eq!(&repaired_uvs[12..], &texcoords[12..]);

    let mut limited = original.clone();
    let mut context = PassContext::new().with_budget(PostProcessBudget {
        max_nesting_work: 0,
        ..PostProcessBudget::default()
    });
    let stats = FixInfacingNormals
        .run_with_stats(&mut limited, &mut context)
        .unwrap();
    assert_eq!(stats.shells_fixed, 0);
    assert_eq!(stats.shells_unchanged, 0);
    assert_eq!(stats.shells_skipped_geometry, 2);
    assert_eq!(stats.shells_skipped_budget, 2);
    assert_eq!(stats.nesting_work_used, 0);
    assert_eq!(stats.faces_flipped, 0);
    assert_eq!(limited, original);
    assert_eq!(
        context
            .diagnostics()
            .iter()
            .map(|d| d.code)
            .collect::<Vec<_>>(),
        [
            "fix_normals.skipped_open_shell",
            "fix_normals.skipped_non_manifold",
            "fix_normals.budget_exhausted",
            "fix_normals.budget_exhausted",
        ]
    );
    scene.validate().unwrap();
}

#[test]
fn infacing_repair_distinguishes_non_orientable_and_zero_volume_shells() {
    // Three triangulated quads with the last one joined back to the first in reverse.
    let mut mobius = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(
            (0..6)
                .map(|i| {
                    let t = i as f32;
                    [t, t * t, t * t * t]
                })
                .collect(),
        ),
    );
    mobius.indices = Some(vec![0, 1, 3, 0, 3, 2, 2, 3, 5, 2, 5, 4, 4, 5, 0, 4, 0, 1]);
    let mut flat_tetrahedron = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0., 0., 1.], [1., 0., 1.], [0., 1., 1.], [1., 1., 1.]]),
    );
    flat_tetrahedron.indices = Some(OUTWARD_TETRAHEDRON.as_flattened().to_vec());
    let mut scene = scene_with(mobius);
    scene.meshes[0].primitives.push(flat_tetrahedron);
    let original = scene.clone();
    let mut context = PassContext::new();

    let stats = FixInfacingNormals
        .run_with_stats(&mut scene, &mut context)
        .unwrap();

    assert_eq!(scene, original);
    assert_eq!(stats.shells_skipped_geometry, 2);
    assert_eq!(stats.shells_skipped_budget, 0);
    assert_eq!(stats.faces_flipped, 0);
    assert_eq!(
        context
            .diagnostics()
            .iter()
            .map(|d| d.code)
            .collect::<Vec<_>>(),
        [
            "fix_normals.skipped_non_orientable",
            "fix_normals.skipped_zero_volume"
        ]
    );
}

#[test]
fn infacing_repair_makes_mixed_winding_consistent_and_keeps_outward_faces() {
    let repair = Pipeline::new().with(FixInfacingNormals);
    let inward_normals = TETRAHEDRON_NORMALS.map(|normal| normal.map(|value| -value));
    for reversed in [
        [true, false, false, false],
        [false, true, true, true],
        [false; 4],
    ] {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(tetrahedron_positions(0.).to_vec()),
        );
        primitive.indices = Some(
            reversed
                .into_iter()
                .enumerate()
                .flat_map(|(face, reverse)| {
                    if reverse {
                        INWARD_TETRAHEDRON[face]
                    } else {
                        OUTWARD_TETRAHEDRON[face]
                    }
                })
                .collect(),
        );
        primitive.normals = Some(TypedAttribute::new(
            AttributeDomain::Face,
            vec![
                TETRAHEDRON_NORMALS[0],
                inward_normals[1],
                TETRAHEDRON_NORMALS[2],
                inward_normals[3],
            ],
        ));
        let mut scene = scene_with(primitive);

        repair.run(&mut scene).unwrap();
        let draw = &scene.meshes[0].primitives[0];
        assert_eq!(
            draw.indices.as_deref().unwrap(),
            OUTWARD_TETRAHEDRON.as_flattened()
        );
        assert_eq!(draw.normals.as_ref().unwrap().values, TETRAHEDRON_NORMALS);
        let repaired = scene.clone();
        repair.run(&mut scene).unwrap();
        assert_eq!(scene, repaired);
    }
}

#[test]
fn infacing_repair_preserves_attributes_at_a_vertex_shared_with_an_open_shell() {
    let mut positions = tetrahedron_positions(0.).to_vec();
    positions.extend([[-1., 0., 0.], [0., -1., 0.]]);
    let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F32(positions));
    let mut indices = INWARD_TETRAHEDRON.as_flattened().to_vec();
    indices.extend([0, 4, 5]);
    primitive.indices = Some(indices);
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![
            [1., 1., 1.],
            [-1., 0., 0.],
            [0., -1., 0.],
            [0., 0., -1.],
            [0., 0., 1.],
            [0., 0., 1.],
        ],
    });
    primitive.tangents = Some(TangentAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[1., -1., 0., -1.]; 6],
        basis: TangentBasis::SignInW,
    });
    primitive.custom_attributes.push(CustomAttribute {
        name: "vertex_data".into(),
        domain: AttributeDomain::Vertex,
        lanes: 2,
        data: CustomAttributeData::U32(vec![11, 22, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
    });
    primitive.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Sparse {
                indices: vec![0],
                values: vec![[0., 0.5, 0.]],
            }))
            .with_normals(Some(MorphDelta::Sparse {
                indices: vec![0, 2, 4],
                values: vec![[0.25, 0., 0.], [0., 0.5, 0.], [0., 0., 0.75]],
            }))
            .with_tangents(Some(MorphDelta::Dense(vec![[0., 0., 0.25]; 6]))),
    );
    let mut scene = scene_with_morph(primitive);
    let repair = Pipeline::new().with(FixInfacingNormals);

    repair.run(&mut scene).unwrap();

    let primitive = &scene.meshes[0].primitives[0];
    let indices = primitive.indices.as_deref().unwrap();
    let split = indices[0];
    let split_vertex = split as usize;
    assert_ne!(split, 0);
    let closed: Vec<_> = OUTWARD_TETRAHEDRON
        .as_flattened()
        .iter()
        .map(|&index| if index == 0 { split } else { index })
        .collect();
    assert_eq!(&indices[..12], closed);
    assert_eq!(&indices[12..], &[0, 4, 5]);
    assert_eq!(primitive.positions.len(), 7);
    assert_eq!(primitive.positions.get_f32(split_vertex), [0.; 3]);
    let normals = primitive.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Vertex);
    assert_eq!(normals.values[0], [1., 1., 1.]);
    assert_eq!(normals.values[split_vertex], [-1., -1., -1.]);
    let tangents = primitive.tangents.as_ref().unwrap();
    assert_eq!(tangents.domain, AttributeDomain::Vertex);
    assert_eq!(tangents.values[0], [1., -1., 0., -1.]);
    assert_eq!(tangents.values[split_vertex], [1., -1., 0., 1.]);
    assert_eq!(
        primitive.custom_attributes[0].data,
        CustomAttributeData::U32(vec![11, 22, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 22])
    );
    let target = &primitive.morph_deltas[0];
    assert_eq!(
        target.positions,
        Some(MorphDelta::Sparse {
            indices: vec![0, split],
            values: vec![[0., 0.5, 0.]; 2],
        })
    );
    assert_eq!(
        target.normals,
        Some(MorphDelta::Sparse {
            indices: vec![0, 2, 4, split],
            values: vec![
                [0.25, 0., 0.],
                [0., -0.5, 0.],
                [0., 0., 0.75],
                [-0.25, 0., 0.],
            ],
        })
    );
    assert_eq!(
        target.tangents,
        Some(MorphDelta::Dense(vec![[0., 0., 0.25]; 7]))
    );
    let repaired = primitive.clone();
    repair.run(&mut scene).unwrap();
    assert_eq!(scene.meshes[0].primitives[0], repaired);
}

#[test]
fn infacing_repair_uses_local_volume_for_distant_closed_shells() {
    let positions = [-1.0e15, 1.0e15]
        .into_iter()
        .flat_map(|offset| {
            tetrahedron_positions(0.).map(|point| {
                let [x, y, z] = point.map(f64::from);
                [x + offset, y, z]
            })
        })
        .collect();
    let outward_at_positive_x = OUTWARD_TETRAHEDRON.map(|face| face.map(|index| index + 4));
    let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F64(positions));
    primitive.indices = Some(
        INWARD_TETRAHEDRON
            .into_iter()
            .chain(outward_at_positive_x)
            .flatten()
            .collect(),
    );
    let mut scene = scene_with(primitive);

    Pipeline::new()
        .with(FixInfacingNormals)
        .run(&mut scene)
        .unwrap();

    let indices = scene.meshes[0].primitives[0].indices.as_deref().unwrap();
    assert_eq!(&indices[..12], OUTWARD_TETRAHEDRON.as_flattened());
    assert_eq!(&indices[12..], outward_at_positive_x.as_flattened());
}

#[test]
fn infacing_repair_orients_an_unindexed_inverted_cube_in_gltf_and_directx_space() {
    let vertices = [
        [-1., -1., -1.],
        [1., -1., -1.],
        [1., 1., -1.],
        [-1., 1., -1.],
        [-1., -1., 1.],
        [1., -1., 1.],
        [1., 1., 1.],
        [-1., 1., 1.],
    ];
    let inward = [
        [0, 1, 2],
        [0, 2, 3],
        [4, 6, 5],
        [4, 7, 6],
        [0, 5, 1],
        [0, 4, 5],
        [1, 6, 2],
        [1, 5, 6],
        [2, 7, 3],
        [2, 6, 7],
        [3, 4, 0],
        [3, 7, 4],
    ];
    let positions: Vec<_> = inward
        .into_iter()
        .flatten()
        .map(|index| vertices[index])
        .collect();
    for (space, normal_sign) in [(SceneSpace::GLTF, -1.), (SceneSpace::DIRECTX, 1.)] {
        let mut primitive =
            Primitive::new(TopologyKind::Triangles, Positions::F32(positions.clone()));
        primitive.normals = Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: positions
                .iter()
                .map(|point| point.map(|value| value * normal_sign))
                .collect(),
        });
        primitive.tangents = Some(TangentAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[1., 0., 0., 0.25]; positions.len()],
            basis: TangentBasis::Unknown,
        });
        let mut scene = scene_with(primitive);
        scene.space = space;

        Pipeline::new()
            .with(FixInfacingNormals)
            .run(&mut scene)
            .unwrap();

        let repaired = &scene.meshes[0].primitives[0];
        for start in (0..repaired.corner_count()).step_by(3) {
            let point =
                |corner| Vec3::from(repaired.positions.get_f32(repaired.vertex_index(corner)));
            let [first, second, third] = [point(start), point(start + 1), point(start + 2)];
            let area = (second - first).cross(third - first);
            assert!(area.dot(first) > 0., "{space:?}, face {}", start / 3);
        }
        assert_eq!(repaired.normals.as_ref().unwrap().values, positions);
        assert_eq!(
            repaired.tangents.as_ref().unwrap().values,
            vec![[1., 0., 0., 0.25]; positions.len()]
        );
    }
}
