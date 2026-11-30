use std::{path::Path, time::Instant};

use baozi::export::formats::GltfCompression;
use baozi::{Exporter, Importer, Pipeline, Scene, SceneSpace};
use baozi_core::TopologyKind;

const USAGE: &str =
    "usage: conditioning_scale_probe <triangles> <threads> <input> [output.glb [plain]]";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let positive = |value: std::ffi::OsString| {
        value
            .to_str()?
            .parse::<std::num::NonZeroUsize>()
            .ok()
            .map(std::num::NonZeroUsize::get)
    };
    let triangles = args.next().and_then(positive).ok_or(USAGE)?;
    let threads = args.next().and_then(positive).ok_or(USAGE)?;
    let source = args.next().ok_or(USAGE)?;
    let source = Path::new(&source);
    let destination = args.next();
    let compression = match args.next().as_deref() {
        None => GltfCompression::Meshopt,
        Some(mode) if mode == "plain" => GltfCompression::None,
        _ => return Err(USAGE.into()),
    };
    if args.next().is_some() {
        return Err(USAGE.into());
    }
    #[cfg(not(all(feature = "parallel", not(target_family = "wasm"))))]
    if threads != 1 {
        return Err("this build supports only one conditioning thread".into());
    }

    let input_bytes = source.metadata()?.len();
    let importer = Importer::default();
    let options = importer.options().clone();
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    let pool = if threads > 1 {
        Some(std::sync::Arc::new(
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()?,
        ))
    } else {
        None
    };
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    let options = match &pool {
        Some(pool) => options.with_thread_pool(pool.clone()),
        None => options,
    };
    let start = Instant::now();
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    let mut report = importer.read_file_with(source, &options)?;
    #[cfg(not(all(feature = "fs", not(target_family = "wasm"))))]
    let mut report = importer.read_bytes_with(
        source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(USAGE)?,
        &std::fs::read(source)?,
        &options,
    )?;
    let import = start.elapsed();
    verify_triangles(&report.scene, triangles)?;
    println!("triangles={triangles}\nthreads={threads}\ninput_bytes={input_bytes}");
    println!(
        "import_seconds={:.9}\nimport_meshes={}\nimport_diagnostics={}",
        import.as_secs_f64(),
        report.scene.meshes.len(),
        report.diagnostics.len(),
    );
    for diagnostic in &report.diagnostics {
        eprintln!("import: {}: {}", diagnostic.code, diagnostic.message);
    }
    let Some(destination) = destination else {
        return Ok(());
    };

    let pipeline = Pipeline::max_quality().with_target_space(SceneSpace::GLTF);
    let exporter = Exporter::default().with_option(compression);
    let context = baozi::postprocess::PassContext::default();
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    let context = match pool.as_deref() {
        Some(pool) => context.with_thread_pool(pool),
        None => context,
    };
    let mut context = context;

    let start = Instant::now();
    pipeline.run_with(&mut report.scene, &mut context)?;
    let conditioning = start.elapsed();
    verify_triangles(&report.scene, triangles)?;
    let start = Instant::now();
    let (encoded, export_report) = exporter.export_to_bytes("tiled-grid.glb", &report.scene)?;
    let export = start.elapsed();
    std::fs::write(destination, &encoded)?;
    println!(
        "conditioning_seconds={:.9}\nexport_seconds={:.9}\noutput_bytes={}",
        conditioning.as_secs_f64(),
        export.as_secs_f64(),
        encoded.len(),
    );
    println!(
        "conditioning_diagnostics={}\nexport_diagnostics={}",
        context.diagnostics().len(),
        export_report.diagnostics.len(),
    );
    for diagnostic in context.diagnostics() {
        eprintln!("conditioning: {}: {}", diagnostic.code, diagnostic.message);
    }
    for diagnostic in export_report.diagnostics {
        eprintln!("export: {}: {}", diagnostic.code, diagnostic.message);
    }
    Ok(())
}

fn verify_triangles(scene: &Scene, expected: usize) -> Result<(), Box<dyn std::error::Error>> {
    let mut total = 0;
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        if primitive.topology != TopologyKind::Triangles {
            return Err("expected triangle topology".into());
        }
        total += primitive.face_count();
    }
    if total != expected {
        return Err(format!("expected {expected} triangles, got {total}").into());
    }
    Ok(())
}
