#![forbid(unsafe_code)]

use std::{path::PathBuf, process::ExitCode, time::Instant};

use baozi::{AssetPath, FsAssetIo, Importer};
use baozi_asset_consumer::{Result, prepare_for_profile};
use serde_json::json;

fn compare(args: &[std::ffi::OsString]) -> Result<()> {
    use baozi_asset_consumer::comparison::{self, Fields, IoMode, Stage};
    let mut options = comparison::Options::default();
    let result = (|| {
        let root = args.first().map(PathBuf::from).ok_or("missing root")?;
        let source = args
            .get(1)
            .and_then(|arg| arg.to_str())
            .ok_or("missing UTF-8 asset path")?;
        let mut remaining = args[2..].iter();
        while let Some(flag) = remaining.next() {
            let value = remaining
                .next()
                .and_then(|arg| arg.to_str())
                .ok_or("missing comparison option value")?;
            match flag.to_str() {
                Some("--comparison") => options.stage = Stage::parse(value)?,
                Some("--io-mode") => {
                    options.io_mode = match value {
                        "file" => IoMode::File,
                        "memory" => IoMode::Memory,
                        _ => return Err("unknown comparison IO mode".into()),
                    }
                }
                Some("--fields") => {
                    options.fields = match value {
                        "position" => Fields::Position,
                        "position-normal" => Fields::PositionNormal,
                        "position-normal-uv0" => Fields::PositionNormalUv0,
                        _ => return Err("unknown comparison fields".into()),
                    }
                }
                Some("--normals") => {
                    options.generate_missing_normals = match value {
                        "missing" => true,
                        "preserve" => false,
                        _ => return Err("unknown comparison normal policy".into()),
                    }
                }
                Some("--max-work-units") => options.max_work_units = value.parse()?,
                _ => return Err("unknown comparison option".into()),
            }
        }
        comparison::measure_file(&root, source, options)
    })();
    match result {
        Ok(measurement) => {
            println!("{}", measurement.summary);
            std::hint::black_box(&measurement.output);
            Ok(())
        }
        Err(error) => {
            println!("{}", comparison::failure(error.as_ref(), options));
            Err(error)
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|arg| arg == "--comparison") {
        return compare(&args);
    }
    let mut args = args.into_iter();
    let root = args
        .next()
        .map(PathBuf::from)
        .ok_or("usage: baozi-asset-consumer ROOT RELATIVE_ASSET")?;
    let source = args
        .next()
        .ok_or("missing relative asset path")?
        .into_string()
        .map_err(|_| "asset path must be UTF-8")?;
    let mut normal = String::from("preserve");
    let mut assume_standard = false;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--normal-intent") => {
                normal = args
                    .next()
                    .and_then(|arg| arg.into_string().ok())
                    .ok_or("missing normal intent")?
            }
            Some("--assume-standard-space") => assume_standard = true,
            _ => return Err(format!("unknown option: {}", flag.to_string_lossy()).into()),
        }
    }
    let path = AssetPath::new(&source)?;
    let io = FsAssetIo::new(root);
    let load = || -> Result<_> {
        let start = Instant::now();
        let mut report = Importer::default().read_asset(&io, &path)?;
        let import_micros = start.elapsed().as_micros();
        let start = Instant::now();
        prepare_for_profile(&mut report.scene, &normal, assume_standard)?;
        let postprocess_micros = start.elapsed().as_micros();
        Ok((report, import_micros, postprocess_micros))
    };
    #[cfg(feature = "allocation-metrics")]
    let ((report, import_micros, postprocess_micros), allocations) = {
        let mut output = None;
        let measured = allocation_counter::measure(|| {
            output = Some(load());
        });
        (
            output.expect("allocation measurement runs the loader")?,
            json!({
                "requested_peak_bytes":measured.bytes_max, "requested_total_bytes":measured.bytes_total,
                "allocation_requests":measured.count_total, "requested_retained_bytes":measured.bytes_current,
            }),
        )
    };
    #[cfg(not(feature = "allocation-metrics"))]
    let ((report, import_micros, postprocess_micros), allocations) =
        (load()?, serde_json::Value::Null);
    let scene = &report.scene;
    let mut primitives = scene.meshes.iter().flat_map(|mesh| &mesh.primitives);
    let bounds = scene.compute_bounds().map(<[[f32; 3]; 2]>::from);
    println!(
        "{}",
        json!({
            "source":source, "format":report.format.id, "nodes":scene.nodes.len(), "meshes":scene.meshes.len(),
            "primitives":primitives.clone().count(), "draw_vertices":primitives.by_ref().map(|p|p.positions.len()).sum::<usize>(),
            "instances":scene.mesh_instances.len(), "skins":scene.skins.len(), "animations":scene.animations.len(),
            "materials":scene.materials.len(), "images":scene.images.len(), "diagnostics":report.diagnostics.len(),
            "import_micros":import_micros, "postprocess_micros":postprocess_micros, "scene_bounds":bounds, "allocations":allocations,
        })
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
