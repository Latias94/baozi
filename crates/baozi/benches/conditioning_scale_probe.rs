use std::{fmt::Write, time::Instant};

use baozi::export::formats::GltfCompression;
use baozi::{Exporter, Importer, Pipeline, SceneSpace};

const SIDE: usize = 50;
const TRIANGLES_PER_TILE: usize = 2 * SIDE * SIDE;
const USAGE: &str = "usage: conditioning_scale_probe <100000|1000000> <threads> <output.glb>";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let triangles = args
        .next()
        .and_then(|argument| argument.to_str()?.parse::<usize>().ok())
        .filter(|count| matches!(count, 100_000 | 1_000_000))
        .ok_or(USAGE)?;
    let threads = args
        .next()
        .and_then(|argument| argument.to_str()?.parse::<std::num::NonZeroUsize>().ok())
        .ok_or(USAGE)?
        .get();
    let destination = args.next().ok_or(USAGE)?;
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let tiles = triangles / TRIANGLES_PER_TILE;
    let source = tiled_grid(tiles)?;
    let importer = Importer::default();
    let pipeline = Pipeline::max_quality().with_target_space(SceneSpace::GLTF);
    let exporter = Exporter::default().with_option(GltfCompression::Meshopt);
    let context = baozi::postprocess::PassContext::default();
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()?;
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    let context = context.with_thread_pool(&pool);
    #[cfg(not(all(feature = "parallel", not(target_family = "wasm"))))]
    if threads != 1 {
        return Err("this build supports only one conditioning thread".into());
    }
    let mut context = context;

    let start = Instant::now();
    let mut report = importer.read_bytes("tiled-grid.obj", source.as_bytes())?;
    let import = start.elapsed();
    let start = Instant::now();
    pipeline.run_with(&mut report.scene, &mut context)?;
    let conditioning = start.elapsed();
    let faces: usize = report
        .scene
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.primitives)
        .map(|primitive| primitive.face_count())
        .sum();
    if faces != triangles {
        return Err(format!("expected {triangles} triangles, got {faces}").into());
    }
    let start = Instant::now();
    let (encoded, _) = exporter.export_to_bytes("tiled-grid.glb", &report.scene)?;
    let export = start.elapsed();
    std::fs::write(destination, &encoded)?;
    println!(
        "triangles={triangles}\ntiles={tiles}\nthreads={threads}\ninput_bytes={}\noutput_bytes={}",
        source.len(),
        encoded.len()
    );
    println!(
        "import_seconds={:.6}\nconditioning_seconds={:.6}\nexport_seconds={:.6}",
        import.as_secs_f64(),
        conditioning.as_secs_f64(),
        export.as_secs_f64()
    );
    Ok(())
}

fn tiled_grid(tiles: usize) -> Result<String, std::fmt::Error> {
    let mut obj = String::new();
    let side = SIDE + 1;
    for tile in 0..tiles {
        writeln!(obj, "o tile_{tile}\ns 1")?;
        let base_x = (tile % 20) * (SIDE + 1);
        let base_y = (tile / 20) * (SIDE + 1);
        for y in 0..side {
            for x in 0..side {
                let height = if (x + y).is_multiple_of(2) {
                    "0"
                } else {
                    "0.01"
                };
                writeln!(obj, "v {} {} {height}", base_x + x, base_y + y)?;
                writeln!(
                    obj,
                    "vt {:.4} {:.4}",
                    x as f64 / SIDE as f64,
                    y as f64 / SIDE as f64
                )?;
            }
        }
        let first = tile * side * side + 1;
        for y in 0..SIDE {
            for x in 0..SIDE {
                let a = first + y * side + x;
                let b = a + 1;
                let c = a + side;
                let d = c + 1;
                writeln!(obj, "f {a}/{a} {b}/{b} {d}/{d}\nf {a}/{a} {d}/{d} {c}/{c}")?;
            }
        }
    }
    Ok(obj)
}
