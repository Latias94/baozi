mod common;

use baozi_core::{
    AttributeData, AttributeDomain, AttributeSemanticRef, PrimitiveRef, ValidatedScene,
};
use baozi_postprocess::{
    CancellationOrigin, ControlCause, ExistingNormals, GeometryFieldEffects, NormalIssue,
    NormalMode, NormalOptions, PostProcessBudgets, PostProcessCancellationToken, PostProcessCause,
    PostProcessControl, PostProcessOperation, PostProcessRunDisposition, PostProcessRunError,
    TangentIssue, TangentOptions, TangentPolicy, TrianglePreparationOptions, generate_normals,
    generate_tangents, prepare_scene_triangles, prepare_triangles,
};
use common::import_obj;
use std::fmt::Write as _;

const TWO_FACES: &[u8] = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n\
    vt 0 0\nvt 1 0\nvt 0 1\nvt 1 1\ns 1\nf 1/1 2/2 3/3\nf 1/4 4/3 2/2\n";

fn assert_vector(actual: &[f32], expected: [f32; 3]) {
    assert_eq!(actual.len(), 3);
    for (actual, expected) in actual.iter().zip(expected) {
        assert!((actual - expected).abs() < 2.0e-6, "{actual} != {expected}");
    }
}

const TETRAHEDRON_HEADER: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n\
    vt -0 0.25\nvt 0.5 -0\nvt 1 0.75\nvt -0 0.25 -0\nvt 0.5 -0 0\nvt 1 0.75 -0\n\
    o earlier\np 1\no tetrahedron\n";

fn tetrahedron(widths: [u8; 4], groups: [&str; 4]) -> ValidatedScene {
    let mut source = TETRAHEDRON_HEADER.to_string();
    for (([a, b, c], width), group) in [[1, 3, 2], [1, 2, 4], [1, 4, 3], [2, 3, 4]]
        .into_iter()
        .zip(widths)
        .zip(groups)
    {
        let first_uv = if width == 2 { 1 } else { 4 };
        writeln!(
            source,
            "s {group}\nf {a}/{first_uv} {b}/{} {c}/{}",
            first_uv + 1,
            first_uv + 2
        )
        .unwrap();
    }
    import_obj(source.as_bytes()).into_parts().0
}

fn last_mesh_primitives(scene: &ValidatedScene) -> impl Iterator<Item = PrimitiveRef<'_>> + '_ {
    scene.meshes().last().unwrap().primitives()
}

fn uv_bits(scene: &ValidatedScene) -> Vec<(u8, Vec<u32>)> {
    last_mesh_primitives(scene)
        .map(|primitive| {
            let AttributeData::DenseF32 { lanes, values } = primitive
                .texcoords(0, AttributeDomain::Corner)
                .unwrap()
                .data()
            else {
                panic!("authored corner UVs");
            };
            (lanes, values.iter().map(|value| value.to_bits()).collect())
        })
        .collect()
}

fn corner_normals(primitive: PrimitiveRef<'_>) -> Vec<[f32; 3]> {
    let normals = [
        AttributeDomain::Corner,
        AttributeDomain::Vertex,
        AttributeDomain::Face,
    ]
    .into_iter()
    .find_map(|domain| primitive.normals(domain))
    .expect("generated normal field");
    let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
        panic!("generated F32 normals");
    };
    let rows = values.as_chunks::<3>().0;
    (0..primitive.corner_count() as usize)
        .map(|corner| {
            let row = match normals.domain() {
                AttributeDomain::Corner => corner,
                AttributeDomain::Vertex => primitive.indices().unwrap()[corner] as usize,
                AttributeDomain::Face => corner / 3,
            };
            rows[row]
        })
        .collect()
}

fn smooth_options() -> TrianglePreparationOptions {
    TrianglePreparationOptions {
        normals: Some(NormalOptions::default()),
        ..Default::default()
    }
}

#[test]
fn smooth_obj_uv_width_partitions_match_all_twelve_unpartitioned_corners() {
    let mut split = tetrahedron([2, 3, 2, 3], ["1"; 4]);
    let mut unsplit = tetrahedron([2; 4], ["1"; 4]);
    let split_uv = uv_bits(&split);
    let unsplit_uv = uv_bits(&unsplit);
    assert_eq!(
        split_uv.iter().map(|(lanes, _)| *lanes).collect::<Vec<_>>(),
        [2, 3, 2, 3]
    );
    assert_eq!(unsplit_uv.len(), 1);
    assert_eq!(unsplit_uv[0].0, 2);
    for (scene, partitions) in [(&mut split, 4), (&mut unsplit, 1)] {
        let report =
            prepare_scene_triangles(scene, smooth_options(), PostProcessControl::default())
                .unwrap();
        assert_eq!(
            common::geometry(&report).field_effects().normal_writes,
            partitions
        );
    }
    let split_normals: Vec<_> = last_mesh_primitives(&split)
        .flat_map(corner_normals)
        .collect();
    let unsplit_normals: Vec<_> = last_mesh_primitives(&unsplit)
        .flat_map(corner_normals)
        .collect();
    assert_eq!(split_normals.len(), 12);
    assert_eq!(unsplit_normals.len(), 12);
    for (split, unsplit) in split_normals.iter().zip(unsplit_normals) {
        assert_vector(split, unsplit);
    }
    let diagonal = 1.0_f32 / 3.0_f32.sqrt();
    for corner in [0, 3, 6] {
        assert_vector(&split_normals[corner], [-diagonal; 3]);
    }
    assert_eq!(uv_bits(&split), split_uv);
    assert_eq!(uv_bits(&unsplit), unsplit_uv);
}

#[test]
fn obj_replacement_smooths_across_an_authored_normal_boundary() {
    let header = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n\
        vt 0 0\nvt 1 0\nvt 0 1\nvt 0 0 0\nvt 1 0 0\nvt 0 1 0\n\
        vn 0 0 1\ns 1\n";
    let both = format!("{header}f 1/1/1 2/2/1 3/3/1\nf 1/4/1 4/5/1 2/6/1\n");
    let one = format!("{header}f 1/1 2/2 3/3\nf 1/4/1 4/5/1 2/6/1\n");
    let replace = TrianglePreparationOptions {
        normals: Some(NormalOptions {
            mode: NormalMode::Smooth,
            existing: ExistingNormals::Replace,
        }),
        ..Default::default()
    };
    let [mut both, mut one, mut preserve] = [both.as_bytes(), one.as_bytes(), one.as_bytes()]
        .map(|bytes| import_obj(bytes).into_parts().0);
    for scene in [&mut both, &mut one] {
        prepare_scene_triangles(scene, replace, Default::default()).unwrap();
    }
    let expected: Vec<_> = last_mesh_primitives(&both)
        .flat_map(corner_normals)
        .collect();
    let actual: Vec<_> = last_mesh_primitives(&one)
        .flat_map(corner_normals)
        .collect();
    assert_eq!(actual, expected);
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    assert_eq!(actual[0], [0.0, diagonal, diagonal]);
    assert_eq!(actual[0], actual[3]);

    let report =
        prepare_scene_triangles(&mut preserve, smooth_options(), Default::default()).unwrap();
    assert_eq!(common::geometry(&report).field_effects().normal_writes, 1);
    let normals: Vec<_> = last_mesh_primitives(&preserve)
        .flat_map(corner_normals)
        .collect();
    assert_eq!(normals, [[0.0, 0.0, 1.0]; 6]);
}

#[test]
fn obj_zero_groups_stay_hard_with_or_without_shared_participants() {
    let mut hard = tetrahedron([2, 3, 2, 3], ["off"; 4]);
    prepare_scene_triangles(&mut hard, smooth_options(), PostProcessControl::default()).unwrap();
    let diagonal = 1.0_f32 / 3.0_f32.sqrt();
    let expected = [
        [0.0, 0.0, -1.0],
        [0.0, -1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [diagonal; 3],
    ];
    for (primitive, face_normal) in last_mesh_primitives(&hard).zip(expected) {
        for normal in corner_normals(primitive) {
            assert_vector(&normal, face_normal);
        }
    }

    let mut mixed = tetrahedron([2, 2, 3, 3], ["1", "off", "1", "2"]);
    prepare_scene_triangles(&mut mixed, smooth_options(), PostProcessControl::default()).unwrap();
    let normals: Vec<_> = last_mesh_primitives(&mixed)
        .flat_map(corner_normals)
        .collect();
    let shared = -std::f32::consts::FRAC_1_SQRT_2;
    assert_vector(&normals[0], [shared, 0.0, shared]);
    assert_vector(&normals[6], [shared, 0.0, shared]);
    for &corner in &[3, 4, 5, 9, 10, 11] {
        assert_vector(&normals[corner], expected[corner / 3]);
    }
}

// For this mixed-group input, the production path supplies vertex cursors on 64-bit targets.
#[cfg(target_pointer_width = "64")]
#[test]
fn obj_cone_with_one_hard_face_fits_the_work_budget_in_both_orders() {
    const FACES: usize = 512;
    let mut positions = String::from("v 0 0 1024\n");
    // Integer rim coordinates keep the cone's area sums exact.
    for face in 0..FACES {
        let angle = std::f64::consts::TAU * face as f64 / FACES as f64;
        let (sin, cos) = angle.sin_cos();
        let x = (cos * 1_024.0).round();
        let y = (sin * 1_024.0).round();
        writeln!(positions, "v {x} {y} 0").unwrap();
    }
    let options = TrianglePreparationOptions {
        budgets: PostProcessBudgets {
            max_work_actions: 4_096,
            ..Default::default()
        },
        ..smooth_options()
    };
    let prepare = |first_face: usize| {
        let mut source = positions.clone();
        for offset in 0..FACES {
            let face = (first_face + offset) % FACES;
            match face {
                0 => source.push_str("s off\n"),
                1 => source.push_str("s 1\n"),
                _ => {}
            }
            writeln!(source, "f 1 {} {}", face + 2, (face + 1) % FACES + 2).unwrap();
        }
        let mut scene = import_obj(source.as_bytes()).into_parts().0;
        let report =
            prepare_scene_triangles(&mut scene, options, PostProcessControl::default()).unwrap();
        let mut primitives = last_mesh_primitives(&scene);
        let primitive = primitives.next().unwrap();
        assert!(primitives.next().is_none());
        assert!(primitive.normals(AttributeDomain::Corner).is_some());
        let mut bits: Vec<_> = corner_normals(primitive)
            .into_iter()
            .map(|normal| normal.map(f32::to_bits))
            .collect();
        assert_eq!(bits.len(), 3 * FACES);
        bits.rotate_right(3 * first_face);
        (bits, report.resources().consumed_work_actions())
    };
    let (hard_first, first_work) = prepare(0);
    let (hard_last, last_work) = prepare(1);
    assert_ne!(hard_first[0], hard_first[3]);
    assert_eq!(hard_first, hard_last);
    // Allow the extra group scans and ordering work at the apex and rim.
    assert!(last_work <= first_work + 96, "{first_work} vs {last_work}");
}

fn mixed_group_error_obj(group_three_faces: &str) -> String {
    let mut source = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\nv 2 0 0\ns 1\n");
    for _ in 0..16 {
        source.push_str("f 1 2 3\n");
    }
    source.push_str("s 2\nf 1 2 3\nf 1 3 2\ns 3\n");
    source.push_str(group_three_faces);
    source.push_str("s off\nf 1 2 3\n");
    source
}

#[test]
fn obj_mixed_groups_keep_the_first_failing_smoothing_corner() {
    let source = mixed_group_error_obj("f 1 2 3\nf 1 3 2\n");
    let mut scene = import_obj(source.as_bytes()).into_parts().0;
    let error =
        prepare_scene_triangles(&mut scene, smooth_options(), PostProcessControl::default())
            .unwrap_err();
    assert!(matches!(
        error,
        PostProcessRunError::Rejected {
            cause: PostProcessCause::Normal(NormalIssue::InvalidSmoothSum {
                vertex: 0,
                group: Some(2),
                corner: 48,
            }),
            ..
        }
    ));
}

#[test]
fn obj_mixed_groups_keep_the_first_degenerate_face() {
    let source = mixed_group_error_obj("f 1 2 4\nf 1 4 2\n");
    let mut scene = import_obj(source.as_bytes()).into_parts().0;
    let error =
        prepare_scene_triangles(&mut scene, smooth_options(), PostProcessControl::default())
            .unwrap_err();
    assert!(matches!(
        error,
        PostProcessRunError::Rejected {
            cause: PostProcessCause::Normal(NormalIssue::DegenerateFace { face: 18 }),
            ..
        }
    ));
}

#[test]
fn obj_shared_normal_lookahead_keeps_the_first_degenerate_face_in_selection_order() {
    let source = format!(
        "{TETRAHEDRON_HEADER}v 2 0 0\n\
         s 1\nf 1/1 3/2 2/3\n\
         s off\nf 1/4 2/5 5/6\n\
         s 1\nf 1/1 4/2 3/3\nf 1/1 5/2 2/3\n"
    );
    let mut scene = import_obj(source.as_bytes()).into_parts().0;
    let generation = scene.generation();
    let ids: Vec<_> = last_mesh_primitives(&scene).map(|p| p.id()).collect();
    assert_eq!(ids.len(), 3);
    let options = smooth_options();
    let error =
        prepare_scene_triangles(&mut scene, options, PostProcessControl::default()).unwrap_err();
    assert!(matches!(
        error,
        PostProcessRunError::Rejected {
            cause: PostProcessCause::Normal(NormalIssue::DegenerateFace { face: 0 }),
            ..
        }
    ));
    let error = prepare_triangles(
        &mut scene,
        &[ids[2], ids[0]],
        options,
        PostProcessControl::default(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        PostProcessRunError::Rejected {
            cause: PostProcessCause::Normal(NormalIssue::DegenerateFace { face: 1 }),
            ..
        }
    ));
    assert_eq!(scene.generation(), generation);
}

#[test]
fn obj_disjoint_smoothing_groups_keep_face_normals_for_explicit_tangents() {
    let source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n\
        vt 0 0\nvt 1 0\nvt 0 1\nvt 0 0 0\nvt 1 0 0\nvt 0 1 0\n\
        s 1\nf 1/1 2/2 3/3\ns 2\nf 1/4 4/5 2/6\n";
    let mut scene = import_obj(source).into_parts().0;
    prepare_scene_triangles(&mut scene, smooth_options(), PostProcessControl::default()).unwrap();
    let target = {
        let mut primitives = last_mesh_primitives(&scene);
        let first = primitives.next().unwrap();
        let second = primitives.next().unwrap();
        for primitive in [first, second] {
            assert!(primitive.normals(AttributeDomain::Face).is_some());
            assert!(primitive.normals(AttributeDomain::Corner).is_none());
        }
        first.id()
    };
    let report = generate_tangents(
        &mut scene,
        target,
        TangentOptions::new(AttributeDomain::Face, 0, AttributeDomain::Corner),
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(common::geometry(&report).field_effects().tangent_writes, 1);
}

#[test]
fn selected_obj_partitions_with_disjoint_source_vertices_fit_the_local_normal_budget() {
    assert_disjoint_obj_strips_fit_the_local_normal_budget(32, false);
}

#[test]
fn selected_obj_partitions_with_overlapping_source_ranges_fit_the_local_normal_budget() {
    assert_disjoint_obj_strips_fit_the_local_normal_budget(16, true);
}

fn assert_disjoint_obj_strips_fit_the_local_normal_budget(side: usize, interleaved: bool) {
    let width = 3 * side + 1;
    let height = side + 1;
    let mut source = String::new();
    // Row-major declarations interleave the source ordinals of the outer strips.
    for index in 0..width * height {
        let (x, y) = if interleaved {
            (index % width, index / width)
        } else {
            (index / height, index % height)
        };
        writeln!(source, "v {x} {y} 0").unwrap();
    }
    source.push_str("vt 0 0\nvt 0 0 0\ns 1\n");
    let vertex = |x, y| {
        if interleaved {
            1 + y * width + x
        } else {
            1 + x * height + y
        }
    };
    // The middle strip shares an edge with each outer strip, retaining their source IDs.
    for part in 0..3 {
        let uv = if part == 1 { 2 } else { 1 };
        for x in part * side..(part + 1) * side {
            for y in 0..side {
                let [a, b, c, d] = [
                    vertex(x, y),
                    vertex(x + 1, y),
                    vertex(x + 1, y + 1),
                    vertex(x, y + 1),
                ];
                writeln!(
                    source,
                    "f {a}/{uv} {b}/{uv} {c}/{uv}\nf {a}/{uv} {c}/{uv} {d}/{uv}"
                )
                .unwrap();
            }
        }
    }
    let mut scene = import_obj(source.as_bytes()).into_parts().0;
    let primitives: Vec<_> = last_mesh_primitives(&scene).collect();
    assert_eq!(primitives.len(), 3);
    for primitive in &primitives {
        assert!(
            primitive
                .attribute(
                    AttributeSemanticRef::SmoothingVertex,
                    AttributeDomain::Vertex
                )
                .is_some()
        );
    }
    let selected = [primitives[0].id(), primitives[2].id()];
    let report = prepare_triangles(
        &mut scene,
        &selected,
        TrianglePreparationOptions {
            budgets: PostProcessBudgets {
                max_work_actions: 4_096,
                storage_bytes: 192 * 1024,
            },
            ..smooth_options()
        },
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(common::geometry(&report).field_effects().normal_writes, 2);
    for (index, primitive) in last_mesh_primitives(&scene).enumerate() {
        let normals = primitive.normals(AttributeDomain::Vertex);
        if index == 1 {
            assert!(
                primitive
                    .spatial_attributes()
                    .all(|attribute| { attribute.semantic() != AttributeSemanticRef::Normal })
            );
        } else {
            let AttributeData::DenseF32 { lanes: 3, values } = normals.unwrap().data() else {
                panic!("local vertex normals");
            };
            assert_eq!(values.len(), 3 * height.pow(2));
            assert!(values.chunks_exact(3).all(|n| n == [0.0, 0.0, 1.0]));
        }
    }
}

#[test]
fn compact_overlap_handles_a_small_sparse_source_vertex_range() {
    const SIDE: usize = 32;
    const WIDTH: usize = SIDE + 1;
    let small = ["v 0 0 0", "v 1 0 0", "v 1 1 0", "v 0 1 0"];
    let prepare = |small_before_grid: usize| {
        let mut source = small[..small_before_grid].join("\n");
        source.push('\n');
        for row in 0..WIDTH {
            for column in 0..WIDTH {
                writeln!(source, "v {} {row} 0", column + 4).unwrap();
            }
        }
        for vertex in &small[small_before_grid..] {
            writeln!(source, "{vertex}").unwrap();
        }
        let small_vertex =
            |ordinal| 1 + ordinal + usize::from(ordinal >= small_before_grid) * WIDTH * WIDTH;
        let [lower_left, lower_right, upper_right, upper_left] =
            std::array::from_fn::<_, 4, _>(small_vertex);
        let first_grid_vertex = 1 + small_before_grid;
        write!(
            source,
            "vt 0 0\nvt 0 0 0\ns 1\n\
             f {lower_left}/1 {lower_right}/1 {upper_right}/1\n\
             f {lower_left}/1 {upper_right}/1 {upper_left}/1\n\
             f {lower_right}/2 {first_grid_vertex}/2 {upper_right}/2\n\
             f {first_grid_vertex}/2 {}/2 {upper_right}/2\n",
            first_grid_vertex + WIDTH
        )
        .unwrap();
        for row in 0..SIDE {
            for column in 0..SIDE {
                let lower_left = first_grid_vertex + row * WIDTH + column;
                let lower_right = lower_left + 1;
                let upper_right = lower_right + WIDTH;
                let upper_left = lower_left + WIDTH;
                write!(
                    source,
                    "f {lower_left}/1 {lower_right}/1 {upper_right}/1\n\
                     f {lower_left}/1 {upper_right}/1 {upper_left}/1\n",
                )
                .unwrap();
            }
        }
        let mut scene = import_obj(source.as_bytes()).into_parts().0;
        let [small, bridge, grid] = last_mesh_primitives(&scene)
            .map(|primitive| primitive.id())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let report = prepare_triangles(
            &mut scene,
            &[small, grid],
            TrianglePreparationOptions {
                budgets: PostProcessBudgets {
                    max_work_actions: 4_096,
                    storage_bytes: 128 * 1024,
                },
                ..smooth_options()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        let geometry = common::geometry(&report);
        assert_eq!(geometry.field_effects().normal_writes, 2);
        for (target, count) in [(small, 4), (grid, WIDTH * WIDTH)] {
            let primitive = geometry.resolve_primitive(&scene, target).unwrap();
            let values = primitive.normals(AttributeDomain::Vertex).unwrap().data();
            let AttributeData::DenseF32 { lanes: 3, values } = values else {
                panic!("expected Vertex normals");
            };
            assert_eq!(values.len(), 3 * count);
            assert!(
                values
                    .chunks_exact(3)
                    .all(|normal| normal == [0.0, 0.0, 1.0])
            );
        }
        assert!(
            geometry
                .resolve_primitive(&scene, bridge)
                .unwrap()
                .normals(AttributeDomain::Vertex)
                .is_none()
        );
        report.resources().consumed_work_actions()
    };
    let disjoint_ranges = prepare(4);
    let disjoint_vertices = prepare(3);
    assert!(disjoint_vertices <= disjoint_ranges + 128);
}

#[test]
fn disjoint_selected_smoothing_is_independent_of_source_vertex_order() {
    const SIDE: usize = 32;
    const VERTICES: usize = (SIDE + 1) * (SIDE + 1);

    for order in [[0, 1, 2], [0, 2, 1]] {
        let mut source = String::from("o panels\ns 1\nvt 0 0\nvt 1 0\nvt 0 1\n");
        let mut first = [0; 3];
        for (block, panel) in order.into_iter().enumerate() {
            first[panel] = 1 + block * VERTICES;
            for y in 0..=SIDE {
                for x in 0..=SIDE {
                    let x = panel * (SIDE + 4) + x;
                    writeln!(source, "v {x} {y} 0").unwrap();
                }
            }
        }
        for panel in 0..3 {
            writeln!(source, "v {} -1 0", panel * (SIDE + 4)).unwrap();
        }
        for (panel, &start) in first.iter().enumerate() {
            for y in 0..SIDE {
                for x in 0..SIDE {
                    let a = start + y * (SIDE + 1) + x;
                    let b = a + 1;
                    let c = b + SIDE + 1;
                    let d = c - 1;
                    if panel == 1 {
                        writeln!(source, "f {a}/1 {b}/2 {c}/3\nf {a}/1 {c}/2 {d}/3").unwrap();
                    } else {
                        writeln!(source, "f {a} {b} {c}\nf {a} {c} {d}").unwrap();
                    }
                }
            }
        }
        for (panel, &start) in first.iter().enumerate() {
            // One unselected primitive shares an edge with each selected panel.
            writeln!(
                source,
                "f {}/1 {start}/2 {}/3",
                start + 1,
                3 * VERTICES + 1 + panel
            )
            .unwrap();
        }
        let mut scene = import_obj(source.as_bytes()).into_parts().0;
        let selected = {
            let mut primitives = scene.meshes().last().unwrap().primitives();
            assert_eq!(primitives.len(), 4);
            std::array::from_fn::<_, 3, _>(|_| primitives.next().unwrap().id())
        };
        let report = prepare_triangles(
            &mut scene,
            &selected,
            TrianglePreparationOptions {
                budgets: PostProcessBudgets {
                    max_work_actions: 4_096,
                    storage_bytes: 256 * 1024,
                },
                ..smooth_options()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        let geometry = common::geometry(&report);
        assert_eq!(geometry.field_effects().normal_writes, 3);
        for target in selected {
            let primitive = geometry.resolve_primitive(&scene, target).unwrap();
            let values = primitive.normals(AttributeDomain::Vertex).unwrap().data();
            let AttributeData::DenseF32 { lanes: 3, values } = values else {
                panic!("expected Vertex normals");
            };
            assert_eq!(values.len(), 3 * VERTICES);
            assert!(values.chunks_exact(3).all(|row| row == [0.0, 0.0, 1.0]));
        }
        assert!(
            last_mesh_primitives(&scene)
                .last()
                .unwrap()
                .spatial_attributes()
                .all(|field| field.semantic() != AttributeSemanticRef::Normal)
        );
    }
}

#[test]
fn obj_opposing_shared_contributions_reject_even_when_local_normals_exist() {
    let source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 0 0 0\n\
        s 1\nf 1/1 2/1 3/1\nf 1/2 3/2 2/2\n";
    let mut scene = import_obj(source).into_parts().0;
    assert_eq!(last_mesh_primitives(&scene).count(), 2);
    let generation = scene.generation();
    let error =
        prepare_scene_triangles(&mut scene, smooth_options(), PostProcessControl::default())
            .unwrap_err();
    assert!(matches!(
        error,
        PostProcessRunError::Rejected {
            cause: PostProcessCause::Normal(NormalIssue::InvalidSmoothSum { group: Some(1), .. }),
            ..
        }
    ));
    assert_eq!(scene.generation(), generation);
    for index in 0..2 {
        let mut local = import_obj(source).into_parts().0;
        let target = last_mesh_primitives(&local).nth(index).unwrap().id();
        generate_normals(
            &mut local,
            target,
            NormalOptions::default(),
            TangentPolicy::Preserve,
            PostProcessControl::default(),
        )
        .unwrap();
    }
}

#[test]
fn obj_shared_normal_rejection_preserves_the_prepared_prefix() {
    let header = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 3 0 0\nv 4 0 0\nv 3 1 0\nv 5 0 0\n\
        vt 0 0\nvt 0 0 0\ns 1\nf 1/1 2/1 3/1\nf 1/1 3/1 2/1\n";
    let middle = "f 1/2 2/2 3/2\ns 2\nf 4/2 5/2 6/2\n";
    for (middle, last, expected) in [
        (
            middle,
            "f 4/1 6/1 5/1\n",
            NormalIssue::InvalidSmoothSum {
                vertex: 3,
                group: Some(2),
                corner: 3,
            },
        ),
        (
            middle,
            "f 4/1 5/1 7/1\n",
            NormalIssue::DegenerateFace { face: 0 },
        ),
        (
            "s 2\nf 4/2 5/2 7/2\ns 1\nf 1/2 2/2 3/2\nf 1/2 2/2 7/2\ns 2\n",
            "f 4/1 6/1 5/1\n",
            NormalIssue::DegenerateFace { face: 0 },
        ),
    ] {
        let source = format!("{header}{middle}{last}");
        let mut scene = import_obj(source.as_bytes()).into_parts().0;
        let generation = scene.generation();
        let targets: Vec<_> = last_mesh_primitives(&scene).map(|p| p.id()).collect();
        assert_eq!(targets.len(), 3);
        let options = smooth_options();
        let error = prepare_triangles(
            &mut scene,
            &[targets[2], targets[1], targets[0]],
            options,
            PostProcessControl::default(),
        )
        .unwrap_err();
        assert!(
            matches!(
                &error,
                PostProcessRunError::Rejected { cause: PostProcessCause::Normal(issue), .. }
                    if issue == &expected
            ),
            "{error:?}"
        );

        let options = TrianglePreparationOptions {
            tangents: TangentPolicy::Generate(TangentOptions::new(
                AttributeDomain::Corner,
                0,
                AttributeDomain::Corner,
            )),
            ..options
        };
        let error = prepare_scene_triangles(&mut scene, options, PostProcessControl::default())
            .unwrap_err();
        assert!(matches!(
            error,
            PostProcessRunError::Rejected {
                cause: PostProcessCause::Tangent(TangentIssue::DegenerateUv { face: 0 }),
                ..
            }
        ));
        assert_eq!(scene.generation(), generation);
    }
}

#[test]
fn obj_shared_normal_projection_reports_the_incomplete_polygon_input() {
    let source = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
        v 3 0 0\nv 4 0 0\nv 4 1 0\nv 3 1 0\nv 5 0 0\nv 6 0 0\n\
        vt 0 0\nvt 0 0 0\ns 1\nf 1/1 2/1 3/1 4/1\nf 1/1 4/1 3/1 2/1\n\
        f 1/2 2/2 3/2 4/2\ns 2\nf 5/2 6/2 7/2 8/2\nf 5/1 6/1 9/1 10/1\n";
    let mut scene = import_obj(source).into_parts().0;
    let generation = scene.generation();
    let error =
        prepare_scene_triangles(&mut scene, smooth_options(), PostProcessControl::default())
            .unwrap_err();
    assert!(matches!(
        error,
        PostProcessRunError::Rejected {
            cause: PostProcessCause::Polygon {
                face: 0,
                issue: baozi_postprocess::TriangulationIssue::Degenerate,
            },
            ..
        }
    ));
    assert_eq!(scene.generation(), generation);
}

#[test]
fn obj_shared_projection_stops_at_an_unsupported_selected_topology() {
    use baozi_core::TopologyKind;

    let header = "v 0 0 0\nv 2 0 0\nv 0 1 0\nv 1 1 0\ns 1\nf 1 2 3\n";
    for (intervening, topology) in [
        ("l 1 2\n", TopologyKind::LineList),
        ("p 1\n", TopologyKind::Points),
    ] {
        let source = format!("{header}{intervening}f 1 4 3 2\n");
        let mut scene = import_obj(source.as_bytes()).into_parts().0;
        let generation = scene.generation();
        let targets: Vec<_> = last_mesh_primitives(&scene)
            .map(|primitive| primitive.id())
            .collect();
        assert_eq!(targets.len(), 3);
        for targets in [
            &targets[..2],
            &targets[..],
            &[targets[2], targets[1], targets[0]],
        ] {
            let error =
                prepare_triangles(&mut scene, targets, smooth_options(), Default::default())
                    .unwrap_err();
            assert!(
                matches!(error, PostProcessRunError::Rejected {
                cause: PostProcessCause::UnsupportedTopology(actual), ..
            } if actual == topology),
                "{error:?}"
            );
            assert_eq!(scene.generation(), generation);
        }
        let error = prepare_triangles(
            &mut scene,
            &[targets[2], targets[0]],
            smooth_options(),
            Default::default(),
        )
        .unwrap_err();
        assert!(
            matches!(
                error,
                PostProcessRunError::Rejected {
                    cause: PostProcessCause::Polygon {
                        face: 0,
                        issue: baozi_postprocess::TriangulationIssue::NonSimple { .. },
                    },
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(scene.generation(), generation);
        assert!(last_mesh_primitives(&scene).all(|primitive| {
            primitive
                .attributes()
                .all(|attribute| attribute.semantic() != AttributeSemanticRef::Normal)
        }));
    }
}

#[test]
fn obj_single_selection_and_preserve_exclude_other_normal_contributions() {
    let mut scene = tetrahedron([2, 3, 2, 3], ["1"; 4]);
    let target = last_mesh_primitives(&scene).next().unwrap().id();
    generate_normals(
        &mut scene,
        target,
        NormalOptions::default(),
        TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .unwrap();
    {
        let mut primitives = last_mesh_primitives(&scene);
        let selected = primitives.next().unwrap();
        assert!(selected.normals(AttributeDomain::Face).is_some());
        assert_eq!(corner_normals(selected), [[0.0, 0.0, -1.0]; 3]);
        assert!(primitives.all(|primitive| {
            !primitive
                .attributes()
                .any(|a| a.semantic() == AttributeSemanticRef::Normal)
        }));
    }

    let report =
        prepare_scene_triangles(&mut scene, smooth_options(), PostProcessControl::default())
            .unwrap();
    assert_eq!(common::geometry(&report).field_effects().normal_writes, 3);
    let normals: Vec<_> = last_mesh_primitives(&scene)
        .flat_map(corner_normals)
        .collect();
    assert_eq!(&normals[..3], &[[0.0, 0.0, -1.0]; 3]);
    let shared = -std::f32::consts::FRAC_1_SQRT_2;
    assert_vector(&normals[3], [shared, shared, 0.0]);
    assert_vector(&normals[6], [shared, shared, 0.0]);
}

#[test]
fn obj_explicit_subset_accumulates_in_canonical_order() {
    let mut scene = tetrahedron([2, 3, 2, 3], ["1"; 4]);
    let targets: Vec<_> = last_mesh_primitives(&scene).map(|p| p.id()).collect();
    let report = prepare_triangles(
        &mut scene,
        &[targets[2], targets[0]],
        smooth_options(),
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(common::geometry(&report).field_effects().normal_writes, 2);
    let shared = -std::f32::consts::FRAC_1_SQRT_2;
    for (index, primitive) in last_mesh_primitives(&scene).enumerate() {
        if index % 2 == 0 {
            assert_vector(&corner_normals(primitive)[0], [shared, 0.0, shared]);
        } else {
            assert!(primitive.normals(AttributeDomain::Face).is_none());
            assert!(primitive.normals(AttributeDomain::Corner).is_none());
        }
    }
}

#[test]
fn obj_smoothing_crosses_an_unrelated_draw_with_uvs() {
    let header = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n\
        v 10 0 0\nv 11 0 0\nv 10 1 0\n\
        vt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\ns 1\n";
    let faces = ["f 1//1 2//1 3//1\n", "f 1 4 2\n", "f 5/1 6/2 7/3\n"];
    let options = TrianglePreparationOptions {
        normals: Some(NormalOptions {
            existing: ExistingNormals::Replace,
            ..NormalOptions::default()
        }),
        ..TrianglePreparationOptions::default()
    };
    for order in [[0, 1, 2], [2, 0, 1], [0, 2, 1]] {
        let mut source = header.to_owned();
        for face in order {
            source.push_str(faces[face]);
        }
        let imported = import_obj(source.as_bytes());
        assert!(imported.diagnostics().is_empty());
        assert!(imported.loss_evidence().is_empty());
        let (mut scene, _) = imported.into_parts();
        let report =
            prepare_scene_triangles(&mut scene, options, PostProcessControl::default()).unwrap();
        assert_eq!(common::geometry(&report).field_effects().normal_writes, 3);
        let mesh = scene.meshes().next().unwrap();
        assert_eq!(mesh.primitive_count(), 3);
        let diagonal = std::f32::consts::FRAC_1_SQRT_2;
        for (primitive, face) in mesh.primitives().zip(order) {
            let uvs = primitive.texcoords(0, AttributeDomain::Corner);
            assert_eq!(uvs.is_some(), face == 2);
            let expected = match face {
                0 => [
                    [0.0, diagonal, diagonal],
                    [0.0, diagonal, diagonal],
                    [0.0, 0.0, 1.0],
                ],
                1 => [
                    [0.0, diagonal, diagonal],
                    [0.0, 1.0, 0.0],
                    [0.0, diagonal, diagonal],
                ],
                _ => [[0.0, 0.0, 1.0]; 3],
            };
            for (normal, expected) in corner_normals(primitive).iter().zip(expected) {
                assert_vector(normal, expected);
            }
        }
    }
}

#[test]
fn obj_uv_width_smoothing_uses_source_indices_for_coincident_positions() {
    let source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nv 0 0 0\n\
        vt 0 0\nvt 0 0 0\ns 1\nf 1/1 2/1 3/1\nf 5/2 4/2 2/2\n";
    let mut scene = import_obj(source).into_parts().0;
    prepare_scene_triangles(&mut scene, smooth_options(), PostProcessControl::default()).unwrap();
    let normals: Vec<_> = last_mesh_primitives(&scene)
        .flat_map(corner_normals)
        .collect();
    assert_vector(&normals[0], [0.0, 0.0, 1.0]);
    assert_vector(&normals[3], [0.0, 1.0, 0.0]);
    let shared = std::f32::consts::FRAC_1_SQRT_2;
    assert_vector(&normals[1], [0.0, shared, shared]);
    assert_vector(&normals[5], [0.0, shared, shared]);
}

#[test]
fn obj_uv_width_smoothing_reuses_polygon_lowering() {
    let header = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 0 1\nv 1 0 1\n\
        vt -0 0.25\nvt -0 0.25 -0\ns 1\nf 1/1 2/1 3/1 4/1\n";
    let mut results = Vec::new();
    for uv in [1, 2] {
        let source = format!("{header}f 1/{uv} 5/{uv} 6/{uv} 2/{uv}\n");
        let mut scene = import_obj(source.as_bytes()).into_parts().0;
        let before = uv_bits(&scene);
        let report =
            prepare_scene_triangles(&mut scene, smooth_options(), PostProcessControl::default())
                .unwrap();
        assert_eq!(common::geometry(&report).remaps().len(), uv);
        for ((lanes, values), (source_lanes, source)) in uv_bits(&scene).into_iter().zip(before) {
            assert_eq!(lanes, source_lanes);
            assert!(
                values
                    .chunks_exact(lanes as usize)
                    .all(|value| value == &source[..lanes as usize])
            );
        }
        let normals: Vec<_> = last_mesh_primitives(&scene)
            .flat_map(corner_normals)
            .collect();
        assert_eq!(normals.len(), 12);
        results.push(normals);
    }
    for (unsplit, split) in results[0].iter().zip(&results[1]) {
        assert_vector(split, *unsplit);
    }
}

#[test]
fn obj_uv_width_smoothing_is_atomic_at_the_observed_work_and_storage_limits() {
    let mut scene = tetrahedron([2, 3, 2, 3], ["1"; 4]);
    let options = smooth_options();
    let report =
        prepare_scene_triangles(&mut scene, options, PostProcessControl::default()).unwrap();
    for budgets in [
        baozi_postprocess::PostProcessBudgets {
            max_work_actions: report.resources().attempted_work_actions() - 1,
            ..options.budgets
        },
        baozi_postprocess::PostProcessBudgets {
            storage_bytes: report.resources().peak_live_bytes() - 1,
            ..options.budgets
        },
    ] {
        let mut scene = tetrahedron([2, 3, 2, 3], ["1"; 4]);
        let generation = scene.generation();
        let original_uv = uv_bits(&scene);
        let error = prepare_scene_triangles(
            &mut scene,
            TrianglePreparationOptions { budgets, ..options },
            PostProcessControl::default(),
        )
        .unwrap_err();
        assert!(matches!(error, PostProcessRunError::Rejected { .. }));
        assert_eq!(scene.generation(), generation);
        assert_eq!(uv_bits(&scene), original_uv);
        assert!(last_mesh_primitives(&scene).all(|primitive| {
            !primitive
                .attributes()
                .any(|a| a.semantic() == AttributeSemanticRef::Normal)
        }));
    }
}

#[test]
fn smooth_normals_cross_uv_seams_and_keep_authored_data() {
    let (mut scene, import_evidence) = import_obj(TWO_FACES).into_parts();
    let source = scene.meshes().next().unwrap().primitives().next().unwrap();
    let target = source.id();
    let indices = source.indices().unwrap().to_vec();
    let AttributeData::DenseF32 {
        values: texcoords, ..
    } = source.texcoords(0, AttributeDomain::Corner).unwrap().data()
    else {
        panic!("UV fixture");
    };
    let texcoords = texcoords.to_vec();
    let result = generate_normals(
        &mut scene,
        target,
        NormalOptions::default(),
        baozi_postprocess::TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .expect("smooth normals should publish");
    let report = result;
    assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
    assert_eq!(
        report.operation(),
        PostProcessOperation::GenerateNormals { target }
    );
    assert!(!import_evidence.matches_scene(&scene));
    let geometry = common::geometry(&report);
    let output = geometry.resolve_primitive(&scene, target).unwrap();
    assert_eq!(output.indices().unwrap(), indices);
    assert_eq!(
        output.normals(AttributeDomain::Vertex).unwrap().domain(),
        AttributeDomain::Vertex
    );
    assert!(output.normals(AttributeDomain::Corner).is_none());
    let AttributeData::DenseF32 { values, lanes: 3 } =
        output.normals(AttributeDomain::Vertex).unwrap().data()
    else {
        panic!("normal values");
    };
    let shared = [
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let normals = values.as_chunks::<3>().0;
    assert_eq!(normals.len(), 4);
    for (corner, &vertex) in indices.iter().enumerate() {
        assert_vector(
            &normals[vertex as usize],
            if matches!(corner, 0 | 1 | 3 | 5) {
                shared
            } else if corner == 2 {
                [0.0, 0.0, 1.0]
            } else {
                [0.0, 1.0, 0.0]
            },
        );
    }
    let AttributeData::DenseF32 { values, .. } =
        output.texcoords(0, AttributeDomain::Corner).unwrap().data()
    else {
        panic!("UV values");
    };
    assert_eq!(values, texcoords);
    assert!(
        output
            .attributes()
            .map(|attribute| attribute.semantic())
            .eq([
                AttributeSemanticRef::Position,
                AttributeSemanticRef::Normal,
                AttributeSemanticRef::Texcoord(0),
                AttributeSemanticRef::SmoothingGroup,
            ])
    );
    drop(scene);
    drop(import_evidence);
    assert_eq!(geometry.selected_target_count(), 1);
    assert_eq!(geometry.remaps().len(), 0);
    assert_eq!(
        geometry.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            ..Default::default()
        }
    );
}

#[test]
fn flat_normals_and_zero_smoothing_groups_keep_hard_edges() {
    for (source, mode) in [
        (TWO_FACES.to_vec(), NormalMode::Flat),
        (
            String::from_utf8(TWO_FACES.to_vec())
                .unwrap()
                .replace("s 1", "s off")
                .into_bytes(),
            NormalMode::Smooth,
        ),
    ] {
        let mut scene = import_obj(&source).into_parts().0;
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let options = NormalOptions {
            mode,
            ..NormalOptions::default()
        };
        let report = generate_normals(
            &mut scene,
            target,
            options,
            baozi_postprocess::TangentPolicy::Preserve,
            PostProcessControl::default(),
        )
        .unwrap();
        let primitive = common::geometry(&report)
            .resolve_primitive(&scene, target)
            .unwrap();
        let (domain, expected_rows) = if mode == NormalMode::Flat {
            (AttributeDomain::Face, 2)
        } else {
            (AttributeDomain::Corner, 6)
        };
        let normal = primitive.normals(domain).unwrap();
        assert_eq!(normal.len(), expected_rows);
        assert!(primitive.normals(AttributeDomain::Vertex).is_none());
        assert!(
            primitive
                .normals(if domain == AttributeDomain::Face {
                    AttributeDomain::Corner
                } else {
                    AttributeDomain::Face
                })
                .is_none()
        );
        let AttributeData::DenseF32 { values, .. } = normal.data() else {
            panic!("flat normal values");
        };
        for (row, normal) in values.as_chunks::<3>().0.iter().enumerate() {
            assert_vector(
                normal,
                if row < expected_rows / 2 {
                    [0.0, 0.0, 1.0]
                } else {
                    [0.0, 1.0, 0.0]
                },
            );
        }
    }
}

#[test]
fn authored_normals_require_explicit_replacement() {
    let fixture = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 1 0 0\nf 1//1 2//1 3//1\n";
    let mut scene = import_obj(fixture).into_parts().0;
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let generation = scene.generation();
    let report = generate_normals(
        &mut scene,
        target,
        NormalOptions::default(),
        baozi_postprocess::TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(scene.generation(), generation);
    assert_eq!(report.disposition(), PostProcessRunDisposition::Unchanged);
    assert!(matches!(
        report.outcome(),
        baozi_postprocess::PostProcessOutcome::Unchanged
    ));
    let options = NormalOptions {
        existing: ExistingNormals::Replace,
        ..NormalOptions::default()
    };
    let report = generate_normals(
        &mut scene,
        target,
        options,
        baozi_postprocess::TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .unwrap();
    let geometry = common::geometry(&report);
    assert_eq!(
        geometry.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            normal_replacements: 1,
            ..Default::default()
        }
    );
    let primitive = geometry.resolve_primitive(&scene, target).unwrap();
    let AttributeData::DenseF32 { values, .. } =
        primitive.normals(AttributeDomain::Face).unwrap().data()
    else {
        panic!("replacement normals");
    };
    assert_eq!(values.len(), 3);
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    for normal in values.as_chunks::<3>().0 {
        assert_vector(normal, [0.0, 0.0, 1.0]);
    }
}

#[test]
fn normal_generation_and_detached_evidence_cross_threads_on_a_one_mib_stack() {
    let mut scene = import_obj(TWO_FACES).into_parts().0;
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let success = std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || {
            let report = generate_normals(
                &mut scene,
                target,
                NormalOptions::default(),
                baozi_postprocess::TangentPolicy::Preserve,
                PostProcessControl::default(),
            )
            .expect("normal generation must fit an ordinary caller stack");
            (scene, report)
        })
        .unwrap()
        .join()
        .expect("normal generation thread");
    let (scene, report) = success;
    let output_generation = scene.generation();
    drop(scene);
    std::thread::spawn(move || {
        assert_eq!(
            report.operation(),
            PostProcessOperation::GenerateNormals { target }
        );
        assert_eq!(report.input_generation(), target.generation());
        assert_eq!(report.output_generation(), output_generation);
        assert_eq!(
            common::geometry(&report).field_effects(),
            GeometryFieldEffects {
                normal_writes: 1,
                ..Default::default()
            }
        );
    })
    .join()
    .expect("detached normal evidence thread");
}

#[test]
fn degenerate_and_cancelled_generation_return_the_original_scene() {
    for cancelled in [false, true] {
        let (mut scene, evidence) =
            import_obj(b"v 0 0 0\nv 1 0 0\nv 2 0 0\nf 1 2 3\n").into_parts();
        let generation = scene.generation();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let cancellation = PostProcessCancellationToken::new();
        if cancelled {
            cancellation.cancel();
        }
        let options = NormalOptions::default();
        let failure = generate_normals(
            &mut scene,
            target,
            options,
            baozi_postprocess::TangentPolicy::Preserve,
            PostProcessControl::default().with_cancellation(cancellation),
        )
        .unwrap_err();
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        assert!(
            scene
                .primitive(target)
                .unwrap()
                .normals(AttributeDomain::Face)
                .is_none()
        );
        assert!(
            scene
                .primitive(target)
                .unwrap()
                .normals(AttributeDomain::Corner)
                .is_none()
        );
        let PostProcessRunError::Rejected {
            operation, cause, ..
        } = &failure
        else {
            panic!("expected a normal rejection: {failure:?}");
        };
        assert_eq!(*operation, PostProcessOperation::GenerateNormals { target });
        assert!(matches!(
            (cancelled, cause),
            (
                false,
                PostProcessCause::Normal(NormalIssue::DegenerateFace { face: 0 })
            ) | (
                true,
                PostProcessCause::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal
                })
            )
        ));
    }
}
