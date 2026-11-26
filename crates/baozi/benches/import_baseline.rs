#[path = "support/scale_fixture.rs"]
mod scale_fixture;

use std::hint::black_box;

use baozi::Importer;
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use scale_fixture::{BASE_FACES, SCALES, repeated_triangles};

fn obj_import(c: &mut Criterion) {
    let importer = Importer::default();
    let triangle = repeated_triangles(1).unwrap();
    c.bench_function("obj_triangle_import", |bench| {
        bench.iter(|| {
            importer
                .read_bytes("triangle.obj", black_box(&triangle))
                .unwrap()
        })
    });
    let mut group = c.benchmark_group("obj_face_import_scale");
    for multiplier in SCALES {
        let bytes = repeated_triangles(BASE_FACES * multiplier).unwrap();
        group.throughput(Throughput::Bytes(bytes.len() as u64));
        group.bench_with_input(
            BenchmarkId::from_parameter(format!("{multiplier}x")),
            &bytes,
            |bench, bytes| {
                bench.iter(|| importer.read_bytes("scale.obj", black_box(bytes)).unwrap())
            },
        );
    }
    group.finish();
}

criterion_group!(benches, obj_import);
criterion_main!(benches);
