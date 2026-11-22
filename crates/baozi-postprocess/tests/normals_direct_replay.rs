mod common;

use std::fmt::Write as _;

use baozi_core::{AttributeData, AttributeDomain};
use baozi_postprocess::{
    NormalOptions, PostProcessBudgets, PostProcessControl, TrianglePreparationOptions,
    prepare_triangles,
};

const SIDE: usize = 32;

fn terrain(height: f32) -> String {
    let mut source = String::from("s 1\n");
    for y in 0..=SIDE {
        for x in 0..=SIDE {
            let z = if (x, y) == (1, 1) { height } else { 0.0 };
            writeln!(source, "v {x}.01 {y}.01 {z}").unwrap();
        }
    }
    for y in 0..SIDE {
        for x in 0..SIDE {
            let a = 1 + y * (SIDE + 1) + x;
            let b = a + 1;
            let d = a + SIDE + 1;
            let c = d + 1;
            writeln!(source, "f {a} {b} {c}\nf {a} {c} {d}").unwrap();
        }
    }
    source
}

fn exact_grid_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    // All coordinates in this fixture are integer multiples of 2^-30.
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

#[test]
fn direct_smooth_grid_keeps_exact_normals_within_the_work_budget() {
    let prepare = |height| {
        let source = terrain(height);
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
                budgets: PostProcessBudgets {
                    max_work_actions: 4_096,
                    ..Default::default()
                },
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        let geometry = common::geometry(&report);
        assert_eq!(geometry.field_effects().normal_writes, 1);
        let primitive = geometry.resolve_primitive(&scene, target).unwrap();
        let indices = primitive.indices().unwrap();
        assert_eq!(indices.len(), 6 * SIDE * SIDE);
        let AttributeData::DenseF32 { lanes: 3, values } = primitive.positions().unwrap().data()
        else {
            panic!("expected F32 terrain coordinates");
        };
        let positions = values.as_chunks::<3>().0;
        assert_eq!(positions.len(), (SIDE + 1).pow(2));
        let raised = positions.iter().position(|row| row[2] == height).unwrap();
        assert_eq!(
            indices
                .iter()
                .filter(|&&vertex| vertex as usize == raised)
                .count(),
            6
        );

        let normals = primitive.normals(AttributeDomain::Vertex).unwrap();
        let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
            panic!("expected F32 vertex normals");
        };
        let normals = values.as_chunks::<3>().0;
        assert_eq!(normals[raised].map(f32::to_bits), [0, 0, 1.0_f32.to_bits()]);
        assert_eq!(normals.len(), positions.len());
        for (vertex, (actual, expected)) in normals
            .iter()
            .zip(exact_grid_normals(positions, indices))
            .enumerate()
        {
            assert_eq!(
                actual.map(f32::to_bits),
                expected.map(f32::to_bits),
                "vertex {vertex}, height {height}"
            );
        }
        report.resources().consumed_work_actions()
    };

    let height = 0.125_f32;
    let certified = prepare(height);
    for height in [height.next_up(), 0.1] {
        let replayed = prepare(height);
        assert!(replayed > certified);
        // Allow the bounded ordering scans and the exact work for six incident faces.
        assert!(
            replayed - certified <= 768,
            "work at height {height}: {replayed}"
        );
    }
}
