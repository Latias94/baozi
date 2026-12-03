//! Import, condition, measure, and round-trip an asset as a meshopt-compressed GLB.

use std::error::Error;

use baozi::eval::quality::analyze_scene_quality_with_cancellation;
use baozi::export::GltfCompression;
use baozi::image_codec::TextureTranscoder;
use baozi::postprocess::canonical_geometry_hash;
use baozi::{
    AssetPath, CancellationToken, DiagnosticView, Exporter, FormatProbe, ImportLimits,
    ImportReport, Importer, MemoryAssetIo, PassContext, Pipeline,
};

const OBJ: &[u8] = b"mtllib tile.mtl
o Tile
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
vt 0 0
vt 1 0
vt 1 1
vt 0 1
usemtl Painted
f 1/1 2/2 3/3 4/4
";
const MTL: &[u8] = b"newmtl Painted\nKd 1 1 1\nmap_Kd tile.png\n";
const GRID_METERS: f64 = 1e-5;

fn main() -> Result<(), Box<dyn Error>> {
    let cancellation = CancellationToken::new();
    let importer = Importer::default()
        .with_limits(ImportLimits::for_desktop())
        .with_cancellation(cancellation.clone())
        .with_progress(|event| show_progress(event.path.as_str(), event.stage, event.fraction));
    let mut imported = load(&importer)?;
    show_diagnostics("import", &imported.diagnostics);

    let pipeline = Pipeline::realtime_quality()
        .for_gltf()
        .with(TextureTranscoder::webp().into_pass());
    let progress = |event: baozi::postprocess::PostProcessProgress<'_>| {
        show_progress("prepare", event.pass, Some(event.fraction));
    };
    let mut context = PassContext::new()
        .with_cancellation(cancellation.clone())
        .with_progress(&progress);
    pipeline.run_with(&mut imported.scene, &mut context)?;
    show_diagnostics("prepare", context.diagnostics());

    let scene = &imported.scene;
    let quality = analyze_scene_quality_with_cancellation(scene, Some(&cancellation))?;
    println!(
        "{} triangles, {:.3} m², {} boundary edges",
        quality.triangle_count, quality.surface_area, quality.boundary_edges
    );
    for (feature, entities) in scene.inspect_features().iter() {
        println!("{feature:?} in {} entities", entities.len());
    }

    let before = canonical_geometry_hash(scene, GRID_METERS)?;
    let exporter = Exporter::default()
        .with_option(GltfCompression::Meshopt)
        .with_cancellation(cancellation)
        .with_progress(|event| show_progress(event.name, event.stage, event.fraction));
    let name = "prepared.glb";
    let mut bytes = Vec::new();
    let exported = exporter.export_to_writer(name, scene, &mut bytes)?;
    show_diagnostics("export", &exported.diagnostics);
    println!(
        "{} bytes as GLB (loss occurred: {}, lossless: {})",
        bytes.len(),
        exported.loss_occurred(),
        exported.is_lossless()
    );
    let round_trip = importer.read_shared_bytes(name, bytes.into())?;
    show_diagnostics("round-trip", &round_trip.diagnostics);
    let after = canonical_geometry_hash(&round_trip.scene, GRID_METERS)?;
    let fingerprint: String = before.iter().map(|byte| format!("{byte:02x}")).collect();
    println!("Geometry SHA-256 at {GRID_METERS} m: {fingerprint}");
    println!("Round-trip geometry matches: {}", before == after);
    Ok(())
}

fn load(importer: &Importer) -> Result<ImportReport, Box<dyn Error>> {
    #[cfg(not(target_family = "wasm"))]
    if let Some(path) = std::env::args_os().nth(1).map(std::path::PathBuf::from) {
        let filename = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .ok_or("expected a UTF-8 asset filename")?;
        let asset = AssetPath::new(filename)?;
        let io = baozi::FsAssetIo::new(path.parent().unwrap_or(std::path::Path::new(".")));
        show_probe(&importer.probe_asset(&io, &asset)?);
        return Ok(importer.read_asset(&io, &asset)?);
    }

    let asset = AssetPath::new("tile.obj")?;
    show_probe(&importer.probe_bytes(asset.as_str(), OBJ)?);
    let mut io = MemoryAssetIo::new();
    io.insert(asset.clone(), OBJ);
    io.insert(AssetPath::new("tile.mtl")?, MTL);
    io.insert(AssetPath::new("tile.png")?, checkerboard_png()?);
    Ok(importer.read_asset(&io, &asset)?)
}

fn checkerboard_png() -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let light = [248, 229, 169, 255];
    let dark = [17, 86, 98, 255];
    let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()?
        .write_image_data(&[light, dark, dark, light].concat())?;
    Ok(bytes)
}

fn show_probe(probe: &FormatProbe) {
    println!("Detected {} ({:?})", probe.format.name, probe.confidence);
    for (format, confidence) in &probe.candidates {
        println!("  {} ({confidence:?})", format.id);
    }
}

fn show_progress(asset: &str, stage: &str, fraction: Option<f32>) {
    if let Some(fraction) = fraction {
        eprintln!("{asset} {stage} {:.0}%", 100.0 * fraction);
    } else {
        eprintln!("{asset} {stage}");
    }
}

fn show_diagnostics(stage: &str, diagnostics: &[impl DiagnosticView]) {
    for diagnostic in diagnostics {
        let code = diagnostic.code();
        let message = diagnostic.message();
        let severity = diagnostic.severity();
        eprintln!("{stage} {severity:?} [{code}] {message}");
    }
}
