#![forbid(unsafe_code)]
//! Build-time converter and verifier for curated real-world GitHub Pages showcase assets.
//!
//! Converts distinct CC0/CC-BY showcase models using Baozi's own exporters into OpenUSD (`.usdz`)
//! and multi-file `OBJ + MTL + textures` (`.zip`) bundles, then verifies every showcase asset
//! round-trips cleanly through `WorkbenchSession`.

use std::env;
use std::fs;
use std::path::PathBuf;

use baozi::export::formats::{UsdEncoding, UsdExportOptions};
use baozi::export::{ExportMode, ExportOptions, Exporter};
use baozi::{ImportMode, Importer};
use baozi_web_demo::engine::zip_writer::write_deflated_zip;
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

    let usd_opts = ExportOptions::default()
        .with_mode(ExportMode::Lenient)
        .with_option(UsdExportOptions::new(UsdEncoding::Usdz));

    // 1. Convert CesiumMan.glb -> astronaut-walk.usdz (animated UsdSkel OpenUSD package).
    let man_bytes = fs::read(cache_dir.join("cesium-man.glb"))?;
    let man_report = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("cesium-man.glb", &man_bytes)?;
    let (man_usdz, _) = Exporter::default().export_to_bytes_with(
        "astronaut-walk.usdz",
        &man_report.scene,
        &usd_opts,
    )?;
    fs::write(out_dir.join("astronaut-walk.usdz"), &man_usdz)?;
    println!(
        "Generated astronaut-walk.usdz ({:.1} KiB)",
        man_usdz.len() as f64 / 1024.0
    );

    // 2. Convert GlassHurricaneCandleHolder.glb -> candle-holder.usdz (brass & glass PBR OpenUSD).
    let candle_bytes = fs::read(cache_dir.join("candle-holder.glb"))?;
    let candle_report = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("candle-holder.glb", &candle_bytes)?;
    let (candle_usdz, _) = Exporter::default().export_to_bytes_with(
        "candle-holder.usdz",
        &candle_report.scene,
        &usd_opts,
    )?;
    fs::write(out_dir.join("candle-holder.usdz"), &candle_usdz)?;
    println!(
        "Generated candle-holder.usdz ({:.1} KiB)",
        candle_usdz.len() as f64 / 1024.0
    );

    // 3. Convert SheenChair.glb -> velvet-chair-obj.zip (OBJ + MTL + textures via ObjExporter).
    let chair_bytes = fs::read(cache_dir.join("sheen-chair.glb"))?;
    let chair_report = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("sheen-chair.glb", &chair_bytes)?;
    let obj_opts = ExportOptions::default().with_mode(ExportMode::Lenient);
    let (obj_assets, _) = Exporter::default().export_to_memory_with(
        "velvet_chair.obj",
        &chair_report.scene,
        &obj_opts,
    )?;
    let mut entries: Vec<(&str, &[u8])> = Vec::with_capacity(1 + obj_assets.sidecars.len());
    entries.push((&obj_assets.primary_name, &obj_assets.primary));
    for (name, data) in &obj_assets.sidecars {
        entries.push((name, data));
    }
    let obj_zip = write_deflated_zip(&entries);
    fs::write(out_dir.join("velvet-chair-obj.zip"), &obj_zip)?;
    println!(
        "Generated velvet-chair-obj.zip ({:.1} KiB, {} files)",
        obj_zip.len() as f64 / 1024.0,
        entries.len()
    );

    // 4. Verify every showcase asset in out_dir loads cleanly and produces a valid preview GLB.
    let verify_files = [
        ("damaged-helmet.glb", "gltf"),
        ("dragon-attenuation.glb", "gltf"),
        ("toy-car.glb", "gltf"),
        ("fox-animated.glb", "gltf"),
        ("milk-truck-draco.zip", "gltf"),
        ("astronaut-walk.usdz", "usd"),
        ("candle-holder.usdz", "usd"),
        ("velvet-chair-obj.zip", "obj"),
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
            "Verified {file}: {} ({} tris, {} images, {} anims, preview {:.1} KiB)",
            outcome.summary.inspection.format_name,
            outcome.summary.inspection.counts.triangles,
            outcome.summary.inspection.counts.images,
            outcome.summary.inspection.animations.len(),
            outcome.preview_glb.len() as f64 / 1024.0
        );
    }

    Ok(())
}
