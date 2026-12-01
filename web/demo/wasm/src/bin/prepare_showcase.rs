#![forbid(unsafe_code)]
//! Build-time converter and verifier for curated real-world GitHub Pages showcase assets.
//!
//! Converts real CC0/CC-BY showcase models using Baozi's own exporters into OpenUSD (`.usdz`)
//! and multi-file `OBJ + MTL + textures` (`.zip`) bundles, then verifies every showcase asset
//! round-trips cleanly through `WorkbenchSession`.

use std::env;
use std::fs;
use std::path::PathBuf;

use baozi::export::formats::{UsdEncoding, UsdOptions};
use baozi::export::{ExportMode, ExportOptions, Exporter};
use baozi::{ImportMode, Importer};
use baozi_web_demo::engine::zip_writer::write_stored_zip;
use baozi_web_demo::engine::{LoadConfig, WorkbenchSession};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    if args.len() != 3 {
        eprintln!("Usage: prepare_showcase <cache_dir> <out_samples_dir>");
        std::process::exit(2);
    }
    let cache_dir = PathBuf::from(&args[1]);
    let out_dir = PathBuf::from(&args[2]);
    fs::create_dir_all(&out_dir)?;

    // 1. Convert DamagedHelmet.glb -> damaged-helmet.usdz (full 5-texture PBR OpenUSD package).
    let helmet_bytes = fs::read(cache_dir.join("damaged-helmet.glb"))?;
    let helmet_report = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("damaged-helmet.glb", &helmet_bytes)?;
    let usd_opts = ExportOptions::default()
        .with_mode(ExportMode::Lenient)
        .with_option(UsdOptions::new(UsdEncoding::Usdz));
    let (helmet_usdz, _) = Exporter::default().export_to_bytes_with(
        "damaged-helmet.usdz",
        &helmet_report.scene,
        &usd_opts,
    )?;
    fs::write(out_dir.join("damaged-helmet.usdz"), &helmet_usdz)?;
    println!(
        "Generated damaged-helmet.usdz ({:.1} KiB)",
        helmet_usdz.len() as f64 / 1024.0
    );

    // 2. Convert CC0 Fox.glb -> fox-obj-bundle.zip (OBJ + MTL + PNG texture via ObjExporter).
    let fox_bytes = fs::read(cache_dir.join("fox-animated.glb"))?;
    let fox_report = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("fox-animated.glb", &fox_bytes)?;
    let obj_opts = ExportOptions::default().with_mode(ExportMode::Lenient);
    let (obj_assets, _) =
        Exporter::default().export_to_memory_with("fox.obj", &fox_report.scene, &obj_opts)?;
    let mut entries: Vec<(&str, &[u8])> = Vec::with_capacity(1 + obj_assets.sidecars.len());
    entries.push((&obj_assets.primary_name, &obj_assets.primary));
    for (name, data) in &obj_assets.sidecars {
        entries.push((name, data));
    }
    let obj_zip = write_stored_zip(&entries);
    fs::write(out_dir.join("fox-obj-bundle.zip"), &obj_zip)?;
    println!(
        "Generated fox-obj-bundle.zip ({:.1} KiB, {} files)",
        obj_zip.len() as f64 / 1024.0,
        entries.len()
    );

    // 3. Verify every showcase asset in out_dir loads and generates a valid preview GLB.
    let verify_files = [
        ("damaged-helmet.glb", "gltf"),
        ("dragon-attenuation.glb", "gltf"),
        ("toy-car.glb", "gltf"),
        ("fox-animated.glb", "gltf"),
        ("milk-truck-draco.zip", "gltf"),
        ("damaged-helmet.usdz", "usd"),
        ("fox-obj-bundle.zip", "obj"),
    ];
    for (file, expected_format) in verify_files {
        let data = fs::read(out_dir.join(file))?;
        let mut session = WorkbenchSession::new();
        let outcome = session
            .load_files(
                vec![(file.to_owned(), data)],
                None,
                &LoadConfig::default(),
                |_, _| {},
            )
            .map_err(|e| format!("failed to verify showcase {file}: {e}"))?;
        assert_eq!(
            outcome.summary.inspection.format_id, expected_format,
            "unexpected format for {file}"
        );
        assert!(
            outcome.preview_glb.len() > 256,
            "empty preview GLB for {file}"
        );
        println!(
            "Verified {file}: {} ({} tris, {} images, preview {:.1} KiB)",
            outcome.summary.inspection.format_name,
            outcome.summary.inspection.counts.triangles,
            outcome.summary.inspection.counts.images,
            outcome.preview_glb.len() as f64 / 1024.0
        );
    }

    Ok(())
}
