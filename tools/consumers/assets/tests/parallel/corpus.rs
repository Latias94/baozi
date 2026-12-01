use std::{
    fs,
    path::{Path, PathBuf},
};

use baozi::export::formats::GltfCompression;
use baozi::postprocess::PassContext;
use baozi::{Exporter, Importer, Pipeline, PostProcessFlags, SceneSpace};
use rayon::ThreadPoolBuilder;

fn collect_assets(directory: &Path, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            collect_assets(&path, paths);
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                [
                    "obj", "stl", "ply", "3mf", "gltf", "glb", "fbx", "dae", "usda", "usdc", "usdz",
                ]
                .iter()
                .any(|value| extension.eq_ignore_ascii_case(value))
            })
        {
            paths.push(path);
        }
    }
}

#[test]
fn conditioning_and_export_are_byte_identical_across_the_reference_corpus() {
    let consumer = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repository = consumer.join("../../..");
    let mut assets = Vec::new();
    for directory in [
        consumer.join("fixtures/upstream/Models"),
        consumer.join("fixtures/references/assimp/test/models"),
        repository.join("crates/baozi-format-fbx/tests/fixtures"),
        repository.join("crates/baozi-format-usd/src/usdc/fixtures"),
        repository.join("crates/baozi-format-usd/tests/fixtures"),
        repository.join("fuzz/corpus/fbx_import"),
        repository.join("fuzz/corpus/collada_import"),
        repository.join("fuzz/corpus/gltf_import"),
        repository.join("fuzz/corpus/usd_import"),
    ] {
        collect_assets(&directory, &mut assets);
    }
    assets.sort_unstable();
    let importer = Importer::default();
    let exporter = Exporter::default().with_option(GltfCompression::Meshopt);
    let parallel = ThreadPoolBuilder::new().num_threads(4).build().unwrap();
    let mut tested = 0;
    for path in assets {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap();
        let loaded = importer.read_file(&path);
        // These checked-in fixtures exercise rejection of invalid or unsupported source structure.
        // The Crate 0.8 generation source needs OpenUSD's test-only custom metadata schema.
        if matches!(
            name,
            "cycle.dae"
                | "cube_tristrips.dae"
                | "node_self_cycle.gltf"
                | "node_shared_child.gltf"
                | "skinned_data_uri.gltf"
                | "crate-08.usda"
        ) {
            assert!(
                loaded.is_err(),
                "expected {} to be rejected",
                path.display()
            );
            continue;
        }
        let source = loaded
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .scene;
        let run = |mut context: PassContext<'_>, simplify: bool| {
            let mut scene = source.clone();
            let mut pipeline = Pipeline::max_quality()
                .with_flags(PostProcessFlags::OPTIMIZE_VERTEX_FETCH)
                .with_target_space(SceneSpace::GLTF);
            if simplify {
                pipeline = pipeline.with_simplify_ratio(0.9);
            }
            pipeline
                .run_with(&mut scene, &mut context)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let (glb, report) = exporter
                .export_to_bytes("output.glb", &scene)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            (
                serde_json::to_vec(&scene).unwrap(),
                context.into_diagnostics(),
                glb,
                report.diagnostics,
            )
        };
        for simplify in [false, true] {
            let expected = run(PassContext::default(), simplify);
            let actual = run(PassContext::default().with_thread_pool(&parallel), simplify);
            assert!(
                actual == expected,
                "serial and parallel output differ for {} (simplify: {simplify})",
                path.display()
            );
        }
        tested += 1;
    }
    assert!(
        tested >= 50,
        "expected the pinned reference corpus, found {tested} assets"
    );
}
