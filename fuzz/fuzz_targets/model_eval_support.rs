#![forbid(unsafe_code)]

use std::sync::OnceLock;

use baozi::eval::{
    audit::{AuditConfig, audit_scene},
    preview::{
        PreviewBudget, PreviewConfig, PreviewError, PreviewMode, PreviewOutput,
        render_scene_preview,
    },
};
use baozi::import::ImportErrorKind;
use baozi::model::{
    CompileOptions, ModelBudget, ModelError, Recipe, compile_recipe, csg::CsgControl,
    external::NoopAssetResolver,
};
use baozi::{ImportError, Importer};

use super::PARSER_LIMITS;

const RECIPE_BUDGET: ModelBudget = ModelBudget {
    max_recipe_bytes: 16 * 1024,
    max_nodes: 64,
    max_depth: 16,
    max_profile_points: 256,
    max_segments: 32,
    max_instances: 128,
    max_vertices: 4_096,
    max_triangles: 8_192,
    max_csg_ops: 6,
    max_memory_bytes: 4 * 1024 * 1024,
};

pub fn fuzz_model_recipe_compile(data: &[u8]) {
    let _ = compile_and_audit(data);
}

fn compile_and_audit(data: &[u8]) -> Result<(), ModelError> {
    let recipe = Recipe::from_json_bounded(data, &RECIPE_BUDGET)?;
    recipe.to_canonical_json()?;
    recipe.digest()?;
    let compiled = compile_recipe(
        &recipe,
        &RECIPE_BUDGET,
        &CompileOptions {
            validate_f32_export_precision: true,
            check_coarse_overlap: true,
            ..CompileOptions::default()
        },
        &mut NoopAssetResolver,
        CsgControl::default(),
    )?;
    compiled.scene.validate().unwrap();
    let _ = audit_scene(&compiled.scene, &AuditConfig::default(), None, None);
    Ok(())
}

pub fn fuzz_eval_audit_preview(data: &[u8]) {
    let _ = import_and_preview(data);
}

fn import_and_preview(
    data: &[u8],
) -> Result<[Result<PreviewOutput, PreviewError>; 2], ImportError> {
    const NAMES: [&str; 8] = [
        "fuzz.glb",
        "fuzz.obj",
        "fuzz.stl",
        "fuzz.ply",
        "fuzz.3mf",
        "fuzz.fbx",
        "fuzz.dae",
        "fuzz.usda",
    ];
    static IMPORTER: OnceLock<Importer> = OnceLock::new();
    let importer = IMPORTER.get_or_init(|| Importer::default().with_limits(PARSER_LIMITS));
    let report = importer.read_bytes("fuzz.bin", data).or_else(|error| {
        if let Some(&selector) = data.first()
            && matches!(error.kind(), ImportErrorKind::UnknownFormat(_))
        {
            importer.read_bytes(NAMES[usize::from(selector) % NAMES.len()], data)
        } else {
            Err(error)
        }
    })?;
    let scene = &report.scene;
    let _ = audit_scene(scene, &AuditConfig::default(), None, None);

    let budget = PreviewBudget::default()
        .with_max_width(64)
        .with_max_height(64)
        .with_max_memory_bytes(4 * 1024 * 1024)
        .with_max_triangles(2_048)
        .with_max_vertices(4_096)
        .with_max_instances(128);
    let config = PreviewConfig::default()
        .with_width(64)
        .with_height(64)
        .with_budget(budget);
    Ok([PreviewMode::Clay, PreviewMode::Normals]
        .map(|mode| render_scene_preview(scene, &config.with_mode(mode), None)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_seeds_compile() {
        for seed in [
            include_bytes!("../corpus/model_recipe_compile/box.json").as_slice(),
            include_bytes!("../corpus/model_recipe_compile/csg_crate.json").as_slice(),
            include_bytes!("../corpus/model_recipe_compile/extrude_hole.json").as_slice(),
        ] {
            compile_and_audit(seed).unwrap();
        }
    }

    #[test]
    fn eval_seeds_render_in_both_modes() {
        for seed in [
            include_bytes!("../corpus/eval_audit_preview/triangle.obj").as_slice(),
            include_bytes!("../corpus/eval_audit_preview/minimal.stl").as_slice(),
        ] {
            for preview in import_and_preview(seed).unwrap() {
                let preview = preview.unwrap();
                assert!(preview.report.coverage.covered_pixel_count > 0);
            }
        }
    }
}
