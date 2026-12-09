#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::OnceLock;

use baozi::eval::{
    EvalError,
    audit::{AuditConfig, AuditReport, audit_scene},
    preview::{
        PreviewBudget, PreviewConfig, PreviewError, PreviewMode, PreviewOutput,
        render_scene_preview,
    },
};
use baozi::import::ImportErrorKind;
use baozi::model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, Recipe, compile_recipe,
    csg::CsgControl, external::NoopAssetResolver, recipe::ParamValue,
};
use baozi::scene::{LogicalMesh, TopologyKind};
use baozi::{ImportError, Importer, Scene};

use super::PARSER_LIMITS;

#[path = "../src/support/model_eval_support.rs"]
mod text;

const RECIPE_BUDGET: ModelBudget = {
    let mut budget = ModelBudget::new();
    budget.max_recipe_bytes = 16 * 1024;
    budget.max_nodes = 64;
    budget.max_depth = 16;
    budget.max_profile_points = 256;
    budget.max_segments = 32;
    budget.max_instances = 128;
    budget.max_vertices = 4_096;
    budget.max_triangles = 8_192;
    budget.max_csg_ops = 6;
    budget.max_memory_bytes = 4 * 1024 * 1024;
    budget.max_procedural_keyframes = 1_024;
    budget.max_textures = 8;
    budget.max_texture_dimension = 64;
    budget.max_total_texture_bytes = 512 * 1024;
    budget
};

const MAX_VERTICES: usize = 4_096;
const MAX_TRIANGLES: usize = 2_048;
const MAX_CORNERS: usize = 3 * MAX_TRIANGLES;
const MAX_INSTANCES: usize = 128;

type Previews = [Result<PreviewOutput, PreviewError>; 2];

pub fn fuzz_model_recipe_compile(data: &[u8]) {
    if let Some(recipe) = text::exercise_bzi(data) {
        let _ = compile_and_audit(&recipe);
    }
    if let Ok(recipe) = Recipe::from_json_bounded(data, &RECIPE_BUDGET) {
        text::exercise_resolved(&recipe);
        let _ = compile_and_audit(&recipe);
    }
    let overrides = BTreeMap::from([("wall".into(), ParamValue::Float(0.125))]);
    if let Ok(resolved) = Recipe::from_json_with_params(data, &overrides, &RECIPE_BUDGET) {
        let _ = compile_and_audit(&resolved.recipe);
    }
}

fn compile_and_audit(recipe: &Recipe) -> Result<CompiledModel, ModelError> {
    let canonical = recipe.to_canonical_json().unwrap();
    let digest = recipe.digest().unwrap();
    // Making defaults explicit can push an otherwise valid input over the byte limit.
    if canonical.len() <= RECIPE_BUDGET.max_recipe_bytes {
        let roundtrip = Recipe::from_json_bounded(canonical.as_bytes(), &RECIPE_BUDGET)
            .expect("canonical recipe within the byte budget must reparse");
        assert_eq!(roundtrip.digest().unwrap(), digest);
    }
    let mut options = CompileOptions::default().with_f32_export_precision_validation(true);
    options.check_coarse_overlap = true;
    let compiled = compile_recipe(
        recipe,
        &RECIPE_BUDGET,
        &options,
        &mut NoopAssetResolver,
        CsgControl::default(),
    )?;
    compiled.scene.validate().unwrap();
    assert_eq!(compiled.recipe_digest, digest);
    if audit_workload(&compiled.scene).is_some() {
        let _ = audit_scene(&compiled.scene, &AuditConfig::default(), None, None);
    }
    Ok(compiled)
}

pub fn fuzz_eval_audit_preview(data: &[u8]) {
    let _ = text::exercise_bzi(data);
    let _ = import_and_preview(data);
}

fn import_and_preview(data: &[u8]) -> Result<Previews, ImportError> {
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
    Ok(audit_and_preview(&report.scene).1)
}

fn audit_workload(scene: &Scene) -> Option<()> {
    let (mut instances, mut vertices, mut corners) = (0usize, 0usize, 0usize);
    let mut add_mesh = |mesh: &LogicalMesh, placements: usize| {
        if placements == 0 {
            return Some(());
        }
        instances = instances.checked_add(placements)?;
        if instances > MAX_INSTANCES {
            return None;
        }
        for primitive in &mesh.primitives {
            let stored_corners = primitive.corner_count();
            let triangles = match primitive.topology {
                TopologyKind::Triangles
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan => primitive.face_count(),
                TopologyKind::Polygons => {
                    stored_corners.checked_sub(primitive.face_count().checked_mul(2)?)?
                }
                _ => 0,
            };
            let face_corners = stored_corners.max(triangles.checked_mul(3)?);
            vertices = vertices.checked_add(primitive.positions.len().checked_mul(placements)?)?;
            corners = corners.checked_add(face_corners.checked_mul(placements)?)?;
            if vertices > MAX_VERTICES || corners > MAX_CORNERS {
                return None;
            }
        }
        Some(())
    };

    // The audit's quality pass includes hidden placements and unreferenced meshes.
    let mut referenced = vec![false; scene.meshes.len()];
    for instance in &scene.mesh_instances {
        let mesh = scene.mesh(instance.mesh)?;
        referenced[instance.mesh.index()] = true;
        add_mesh(
            mesh,
            instance.instance_transforms.as_ref().map_or(1, Vec::len),
        )?;
    }
    for (mesh, referenced) in scene.meshes.iter().zip(referenced) {
        if !referenced {
            add_mesh(mesh, 1)?;
        }
    }
    Some(())
}

fn audit_and_preview(scene: &Scene) -> (Option<Result<AuditReport, EvalError>>, Previews) {
    let audit =
        audit_workload(scene).map(|()| audit_scene(scene, &AuditConfig::default(), None, None));

    let budget = PreviewBudget::default()
        .with_max_width(64)
        .with_max_height(64)
        .with_max_memory_bytes(4 * 1024 * 1024)
        .with_max_triangles(MAX_TRIANGLES)
        .with_max_vertices(MAX_VERTICES)
        .with_max_instances(MAX_INSTANCES);
    let config = PreviewConfig::default()
        .with_width(64)
        .with_height(64)
        .with_budget(budget);
    let previews = [PreviewMode::Clay, PreviewMode::Normals]
        .map(|mode| render_scene_preview(scene, &config.with_mode(mode), None));
    (audit, previews)
}

#[cfg(test)]
mod tests {
    use super::*;
    use baozi::model::ModelErrorKind;

    #[test]
    fn model_seeds_compile() {
        for seed in [
            include_bytes!("../corpus/model_recipe_compile/box.json").as_slice(),
            include_bytes!("../corpus/model_recipe_compile/csg_crate.json").as_slice(),
            include_bytes!("../corpus/model_recipe_compile/extrude_hole.json").as_slice(),
        ] {
            let recipe = Recipe::from_json_bounded(seed, &RECIPE_BUDGET).unwrap();
            compile_and_audit(&recipe).unwrap();
        }
    }

    #[test]
    fn canonical_recipe_roundtrip_preserves_digest() {
        let seed = include_bytes!("../corpus/model_recipe_compile/box.json");
        let recipe = Recipe::from_json_bounded(seed, &RECIPE_BUDGET).unwrap();
        let canonical = recipe.to_canonical_json().unwrap();
        assert!(canonical.len() <= RECIPE_BUDGET.max_recipe_bytes);
        let roundtrip = Recipe::from_json_bounded(canonical.as_bytes(), &RECIPE_BUDGET).unwrap();
        let digest = recipe.digest().unwrap();
        assert_eq!(roundtrip.digest().unwrap(), digest);
        assert_eq!(compile_and_audit(&recipe).unwrap().recipe_digest, digest);
    }

    #[test]
    fn text_recipe_seed_compiles() {
        let seed = b"bzi 1\nparam width {type: float, default: 1.0}\n\
                     override width = float(1.2)\npart = box($width, 1, 1)\nroot {source: part}";
        let recipe = text::exercise_bzi(seed).expect("BZI seed must parse and roundtrip");
        compile_and_audit(&recipe).unwrap();
    }

    #[test]
    fn explicit_defaults_can_exceed_canonical_byte_budget() {
        let prefix = r#"{"schema_version":1,"name":""#;
        let suffix = r#"","defs":{"box":{"op":"box","size":[1,1,1]}},"roots":[{"source":"box"}]}"#;
        let name = "x".repeat(RECIPE_BUDGET.max_recipe_bytes - prefix.len() - suffix.len());
        let input = format!("{prefix}{name}{suffix}");
        let recipe = Recipe::from_json_bounded(input.as_bytes(), &RECIPE_BUDGET).unwrap();
        let canonical = recipe.to_canonical_json().unwrap();
        assert!(canonical.len() > RECIPE_BUDGET.max_recipe_bytes);
        for error in [
            Recipe::from_json_bounded(canonical.as_bytes(), &RECIPE_BUDGET).unwrap_err(),
            compile_and_audit(&recipe).expect_err("canonical compile byte limit"),
        ] {
            assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
            assert!(error.message.contains("recipe") && error.message.contains("byte"));
        }
    }

    #[test]
    fn m2_seeds_roundtrip_through_glb() {
        let parameterized =
            include_bytes!("../corpus/model_recipe_compile/m2_param_shell_bevel.json");
        let sections = include_bytes!("../corpus/model_recipe_compile/m2_sweep_loft_deform.json");
        let overrides = BTreeMap::from([("wall".into(), ParamValue::Float(0.125))]);
        for recipe in [
            Recipe::from_json_bounded(parameterized, &RECIPE_BUDGET).unwrap(),
            Recipe::from_json_with_params(parameterized, &overrides, &RECIPE_BUDGET)
                .unwrap()
                .recipe,
            Recipe::from_json_bounded(sections, &RECIPE_BUDGET).unwrap(),
        ] {
            let scene = compile_and_audit(&recipe).unwrap().scene;
            let (bytes, _) = baozi::Exporter::default()
                .export_to_bytes("model.glb", &scene)
                .unwrap();
            let imported = Importer::default()
                .read_bytes("model.glb", &bytes)
                .unwrap()
                .scene;
            imported.validate().unwrap();
            assert_eq!(imported.mesh_instances.len(), recipe.roots.len());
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

    #[test]
    fn expanded_placements_skip_audit_and_reach_preview_budget_checks() {
        use baozi::scene::{AuthoredTransform, Node, Primitive};

        let mut scene = Scene::new();
        let node = scene.add_root_node(Node::new());
        let primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[0_f32, 0., 0.], [1., 0., 0.], [0., 1., 0.]].into(),
        );
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        let instance = scene.add_mesh_instance(node, mesh).unwrap();
        assert!(audit_and_preview(&scene).0.unwrap().is_ok());

        for (resource, placements, expected_limit) in [
            ("instances", MAX_INSTANCES + 1, MAX_INSTANCES),
            ("vertices", 2, MAX_VERTICES),
            ("triangles", 2, MAX_TRIANGLES),
        ] {
            let primitive = &mut scene[mesh].primitives[0];
            if resource == "vertices" {
                primitive.indices = Some(vec![0, 1, 2]);
                primitive.positions = vec![[0_f32; 3]; MAX_VERTICES / 2 + 1].into();
            } else if resource == "triangles" {
                primitive.topology = TopologyKind::TriangleStrip;
                primitive.indices = None;
                primitive.positions = vec![[0_f32; 3]; MAX_TRIANGLES / 2 + 3].into();
            }
            scene[instance].instance_transforms =
                Some(vec![AuthoredTransform::default(); placements]);
            scene.validate().unwrap();
            let (audit, previews) = audit_and_preview(&scene);
            assert!(audit.is_none(), "{resource}");
            for preview in previews {
                assert!(
                    matches!(
                        preview.unwrap_err(),
                        PreviewError::BudgetExceeded { resource: actual, limit, requested }
                            if actual == resource && limit == expected_limit && requested > limit
                    ),
                    "{resource}"
                );
            }
        }
    }
}
