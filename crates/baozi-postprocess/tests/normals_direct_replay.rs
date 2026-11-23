mod common;

use std::fmt::Write as _;

use baozi_core::{AttributeData, AttributeDomain};
use baozi_postprocess::{
    NormalOptions, PostProcessBudgets, PostProcessControl, TrianglePreparationOptions,
    prepare_triangles,
};

const CARD_COUNT: usize = 252;

fn terrain(side: usize, raised: &[(usize, usize)], height: f32) -> String {
    let mut source = String::from("s 1\n");
    for y in 0..=side {
        for x in 0..=side {
            let z = if raised.contains(&(x, y)) {
                height
            } else {
                0.0
            };
            writeln!(source, "v {x}.01 {y}.01 {z}").unwrap();
        }
    }
    for y in 0..side {
        for x in 0..side {
            let a = 1 + y * (side + 1) + x;
            let b = a + 1;
            let d = a + side + 1;
            let c = d + 1;
            writeln!(source, "f {a} {b} {c}\nf {a} {c} {d}").unwrap();
        }
    }
    source
}

fn terrain_with_cards() -> String {
    let mut source = terrain(3, &[(1, 1)], 0.125_f32.next_up());
    for card in 0..CARD_COUNT {
        let left = 8 + 2 * (card % 64);
        let right = left + 1;
        let bottom = 2 * (card / 64);
        let top = bottom + 1;
        let z = (card % 8) as f32;
        let tilted_z = z + ((card % 7) as f32 - 3.0) / 8.0;
        let a = 17 + 4 * card;
        let [b, c, d] = [a + 1, a + 2, a + 3];
        writeln!(
            source,
            "v {left} {bottom} {z}\nv {right} {bottom} {tilted_z}\n\
             v {right} {top} {tilted_z}\nv {left} {top} {z}\n\
             f {a} {b} {c}\nf {a} {c} {d}"
        )
        .unwrap();
    }
    source
}

fn exact_vertex_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    // All coordinates in these fixtures are integer multiples of 2^-30.
    let position = |vertex: usize| {
        positions[vertex].map(|value| (f64::from(value) * f64::from(1_u32 << 30)) as i128)
    };
    let mut areas = vec![[0_i128; 3]; positions.len()];
    for &vertices in indices.as_chunks::<3>().0 {
        let vertices = vertices.map(|vertex| vertex as usize);
        let [a, b, c] = vertices.map(position);
        for (axis, (i, j)) in [(1, 2), (2, 0), (0, 1)].into_iter().enumerate() {
            let cross = (b[i] - a[i]) * (c[j] - a[j]) - (b[j] - a[j]) * (c[i] - a[i]);
            for vertex in vertices {
                areas[vertex][axis] += cross;
            }
        }
    }
    areas
        .into_iter()
        .map(|area| {
            let [x, y, z] = area.map(|value| value as f64);
            let length = (x * x + y * y + z * z).sqrt();
            [
                (x / length) as f32,
                (y / length) as f32,
                (z / length) as f32,
            ]
        })
        .collect()
}

fn prepare_terrain(
    side: usize,
    raised: &[(usize, usize)],
    height: f32,
    budgets: PostProcessBudgets,
) -> u64 {
    let source = terrain(side, raised, height);
    let mut scene = common::import_obj(source.as_bytes()).into_parts().0;
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let report = prepare_triangles(
        &mut scene,
        &[target],
        TrianglePreparationOptions {
            normals: Some(NormalOptions::default()),
            budgets,
            ..Default::default()
        },
        PostProcessControl::default(),
    )
    .unwrap_or_else(|error| panic!("terrain with raised vertices {raised:?}: {error:?}"));
    let geometry = common::geometry(&report);
    assert_eq!(geometry.field_effects().normal_writes, 1);
    let primitive = geometry.resolve_primitive(&scene, target).unwrap();
    let indices = primitive.indices().unwrap();
    assert_eq!(indices.len(), 6 * side * side);
    let AttributeData::DenseF32 { lanes: 3, values } = primitive.positions().unwrap().data() else {
        panic!("expected F32 terrain coordinates");
    };
    let positions = values.as_chunks::<3>().0;
    assert_eq!(positions.len(), (side + 1).pow(2));

    let normals = primitive.normals(AttributeDomain::Vertex).unwrap();
    let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
        panic!("expected F32 vertex normals");
    };
    let normals = values.as_chunks::<3>().0;
    assert_eq!(normals.len(), positions.len());
    let mut raised_count = 0;
    for (vertex, position) in positions.iter().enumerate() {
        if position[2] == height {
            raised_count += 1;
            assert_eq!(
                indices.iter().filter(|&&id| id as usize == vertex).count(),
                6
            );
            assert_eq!(normals[vertex].map(f32::to_bits), [0, 0, 1.0_f32.to_bits()]);
        }
    }
    assert_eq!(raised_count, raised.len());
    for (vertex, (actual, expected)) in normals
        .iter()
        .zip(exact_vertex_normals(positions, indices))
        .enumerate()
    {
        assert_eq!(
            actual.map(f32::to_bits),
            expected.map(f32::to_bits),
            "vertex {vertex}, height {height}"
        );
    }
    report.resources().consumed_work_actions()
}

#[test]
fn direct_smooth_grid_keeps_exact_normals_within_the_work_budget() {
    let budgets = PostProcessBudgets {
        max_work_actions: 4_096,
        ..Default::default()
    };
    let prepare = |height| prepare_terrain(32, &[(1, 1)], height, budgets);
    let height = 0.125_f32;
    let certified = prepare(height);
    for height in [height.next_up(), 0.1] {
        let replayed = prepare(height);
        assert!(replayed > certified);
        // Allow one source corner scan and the exact work for six incident faces.
        assert!(
            replayed - certified <= 768,
            "work at height {height}: {replayed}"
        );
    }
}

#[test]
fn direct_replay_fits_single_and_paired_grid_budgets() {
    let height = 0.125_f32.next_up();
    prepare_terrain(
        57,
        &[(1, 1)],
        height,
        PostProcessBudgets {
            max_work_actions: 2_400,
            storage_bytes: 320 * 1024,
        },
    );
    prepare_terrain(
        57,
        &[(1, 1), (1, 14)],
        height,
        PostProcessBudgets {
            max_work_actions: 4_096,
            storage_bytes: 512 * 1024,
        },
    );
}

#[test]
fn direct_first_uncertain_replay_fits_100_kib_and_preserves_bits() {
    let storage_bytes = 100 * 1024;
    let mut scene = common::import_obj(terrain_with_cards().as_bytes())
        .into_parts()
        .0;
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let report = prepare_triangles(
        &mut scene,
        &[target],
        TrianglePreparationOptions {
            normals: Some(NormalOptions::default()),
            budgets: PostProcessBudgets {
                max_work_actions: 4_096,
                storage_bytes,
            },
            ..Default::default()
        },
        PostProcessControl::default(),
    )
    .unwrap();

    let geometry = common::geometry(&report);
    assert_eq!(geometry.field_effects().normal_writes, 1);
    assert!(report.resources().peak_staging_bytes() <= storage_bytes);

    let primitive = geometry.resolve_primitive(&scene, target).unwrap();
    let indices = primitive.indices().unwrap();
    assert_eq!(indices.len(), 3 * (18 + 2 * CARD_COUNT));
    let AttributeData::DenseF32 { lanes: 3, values } = primitive.positions().unwrap().data() else {
        panic!("expected F32 card positions");
    };
    let positions = values.as_chunks::<3>().0;
    assert_eq!(positions.len(), 16 + 4 * CARD_COUNT);

    let normals = primitive.normals(AttributeDomain::Vertex).unwrap();
    let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
        panic!("expected F32 vertex normals");
    };
    let normals = values.as_chunks::<3>().0;
    assert_eq!(normals.len(), positions.len());
    let expected = exact_vertex_normals(positions, indices);
    for (corner, &vertex) in indices.iter().enumerate() {
        let vertex = vertex as usize;
        assert_eq!(
            normals[vertex].map(f32::to_bits),
            expected[vertex].map(f32::to_bits),
            "corner {corner}, vertex {vertex}"
        );
    }
}
