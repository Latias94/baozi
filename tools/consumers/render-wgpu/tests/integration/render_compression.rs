#[allow(dead_code)]
use crate::common;
#[allow(dead_code)]
#[path = "../../../assets/tests/support/gltf_corpus.rs"]
mod gltf_corpus;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use baozi::export::formats::GltfCompression;
use baozi::{ExportMode, Exporter, ImportMode, Importer, Scene};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::{RenderSettings, RenderedFrame};
use serde_json::Value;

const RGB_TOLERANCE: f32 = 0.006;
const MIN_MESHOPT_PAYLOAD_SAVINGS_PERCENT: usize = 25;

#[test]
fn khronos_box_draco_preserves_gpu_readback() {
    let mut original = gltf_corpus::import_khronos("Box");
    let path = gltf_corpus::fixtures().join("upstream/Models/Box/glTF-Draco/Box.gltf");
    let mut draco = gltf_corpus::import(&path, ImportMode::Lenient);
    prepare_for_render(&mut original).unwrap();
    prepare_for_render(&mut draco).unwrap();
    let renderer = common::renderer();
    let settings = RenderSettings {
        width: 128,
        height: 96,
        ..Default::default()
    };
    let reference = renderer.render(&original, None, 0.0, settings).unwrap();
    let compressed = renderer.render(&draco, None, 0.0, settings).unwrap();
    assert!(readback_error("Khronos Box Draco", &reference, &compressed) <= RGB_TOLERANCE);
}

#[test]
fn cesium_man_compresses_and_preserves_gpu_readback() {
    verify_compression("CesiumMan", gltf_corpus::import_khronos("CesiumMan"), 1);
}

#[test]
fn simple_instancing_compresses_and_preserves_gpu_readback() {
    verify_compression(
        "SimpleInstancing",
        gltf_corpus::import_khronos("SimpleInstancing"),
        125,
    );
}

#[test]
#[ignore = "requires DamagedHelmet under BAOZI_KHRONOS_DIR or repo-ref/glTF-Sample-Assets"]
fn damaged_helmet_compresses_and_preserves_gpu_readback() {
    let root = std::env::var_os("BAOZI_KHRONOS_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../repo-ref/glTF-Sample-Assets"),
        PathBuf::from,
    );
    let path = [root.join("Models"), root.clone()]
        .into_iter()
        .flat_map(|models| {
            [
                models.join("DamagedHelmet/glTF-Binary/DamagedHelmet.glb"),
                models.join("DamagedHelmet/glTF/DamagedHelmet.gltf"),
            ]
        })
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("DamagedHelmet asset missing under {}", root.display()));
    verify_compression(
        "DamagedHelmet",
        gltf_corpus::import(&path, ImportMode::Lenient), // Some authored directions are non-unit.
        1,
    );
}

#[derive(Debug)]
struct GlbSize {
    total: usize,
    payload: usize,
}

fn glb_size(bytes: &[u8]) -> GlbSize {
    let json_length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let document: Value = serde_json::from_slice(&bytes[20..20 + json_length]).unwrap();
    let image_views: HashSet<_> = document["images"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|image| image["bufferView"].as_u64())
        .collect();
    let payload = document["bufferViews"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(index, _)| !image_views.contains(&(*index as u64)))
        .map(|(_, view)| {
            let stored = view
                .pointer("/extensions/EXT_meshopt_compression")
                .unwrap_or(view);
            assert_eq!(stored["buffer"], 0);
            stored["byteLength"].as_u64().unwrap() as usize
        })
        .sum();
    GlbSize {
        total: bytes.len(),
        payload,
    }
}

fn verify_compression(asset: &str, mut source: Scene, expected_draws: usize) {
    let name = "roundtrip.glb";
    let export = |compression| {
        Exporter::default()
            .with_mode(ExportMode::Lenient)
            .with_option(compression)
            .export_to_bytes(name, &source)
            .unwrap_or_else(|error| panic!("{asset}: {compression:?} export: {error}"))
            .0
    };
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let variants = [
        GltfCompression::None,
        GltfCompression::Quantized,
        GltfCompression::Meshopt,
    ]
    .map(|compression| {
        let bytes = export(compression);
        let report = importer
            .read_bytes(name, &bytes)
            .unwrap_or_else(|error| panic!("{asset}: {compression:?} strict readback: {error}"));
        assert!(
            report.diagnostics.is_empty(),
            "{asset}: {compression:?}: {:?}",
            report.diagnostics
        );
        let mut scene = report.scene;
        prepare_for_render(&mut scene).unwrap();
        (compression, glb_size(&bytes), scene)
    });
    let [
        (_, plain_size, _),
        (_, quantized_size, _),
        (_, meshopt_size, _),
    ] = &variants;
    eprintln!(
        "{asset} GLB bytes: None {plain_size:?}, Quantized {quantized_size:?}, Meshopt {meshopt_size:?}"
    );
    assert!(
        meshopt_size.total < plain_size.total,
        "{asset}: Meshopt did not shrink the complete GLB"
    );
    assert!(
        meshopt_size.payload * 100
            <= plain_size.payload * (100 - MIN_MESHOPT_PAYLOAD_SAVINGS_PERCENT),
        "{asset}: Meshopt saved less than {MIN_MESHOPT_PAYLOAD_SAVINGS_PERCENT}% of the non-image payload"
    );

    prepare_for_render(&mut source).unwrap();
    let animated = source
        .animations
        .first()
        .map(|clip| (Some(0), clip.duration * 0.63));
    let renderer = common::renderer();
    let settings = RenderSettings {
        width: 128,
        height: 96,
        ..Default::default()
    };
    let mut color_failures = Vec::new();
    for (clip, time) in [(None, 0.0)].into_iter().chain(animated) {
        let reference = renderer.render(&source, clip, time, settings).unwrap();
        assert_eq!(reference.draws.len(), expected_draws, "{asset}: {clip:?}");
        for (compression, _, scene) in &variants {
            let label = format!("{asset}, {compression:?}, clip {clip:?} at {time:.3}s");
            let frame = renderer.render(scene, clip, time, settings).unwrap();
            let error = readback_error(&label, &reference, &frame);
            if error > RGB_TOLERANCE {
                color_failures.push(format!("{label}: {error}"));
            }
        }
    }
    assert!(
        color_failures.is_empty(),
        "max RGB error exceeds {RGB_TOLERANCE}\n{}",
        color_failures.join("\n")
    );
}

fn readback_error(label: &str, reference: &RenderedFrame, compressed: &RenderedFrame) -> f32 {
    let draws = |frame: &RenderedFrame| {
        frame
            .draws
            .iter()
            .map(|draw| (draw.instance, draw.primitive, draw.index_count))
            .collect::<Vec<_>>()
    };
    assert_eq!(draws(reference), draws(compressed), "{label}");
    assert_eq!(
        reference.draw_ids.len(),
        compressed.draw_ids.len(),
        "{label}"
    );
    assert_eq!(
        reference.linear_rgba.len(),
        compressed.linear_rgba.len(),
        "{label}"
    );
    let mut covered = 0;
    let mut changed = 0;
    let mut max_error = 0.0_f32;
    for ((&reference_id, &compressed_id), (reference, compressed)) in reference
        .draw_ids
        .iter()
        .zip(&compressed.draw_ids)
        .zip(reference.linear_rgba.iter().zip(&compressed.linear_rgba))
    {
        if reference_id != compressed_id {
            changed += 1;
        } else if reference_id != 0 {
            covered += 1;
            for (&reference, &compressed) in reference[..3].iter().zip(&compressed[..3]) {
                let error = (reference - compressed).abs();
                assert!(error.is_finite(), "{label}: non-finite RGB error");
                max_error = max_error.max(error);
            }
        }
    }
    eprintln!(
        "{label}: {covered} common pixels, {changed} changed draw IDs, max RGB error {max_error}"
    );
    assert!(covered > 32, "{label}: only {covered} common pixels");
    assert!(
        changed <= covered / 500,
        "{label}: {changed} draw IDs changed"
    );
    max_error
}
