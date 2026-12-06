#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use baozi::formats::gltf::GltfStrictPreset;
use baozi::model::ModelBudget;
use baozi::model::recipe::TemplateBudget;
use baozi::model::recipe::text::{TextParseBudget, parse_recipe_bzi};
use baozi::scene::{NodeId, TopologyKind};
use baozi::{ImportMode, Importer, Scene};
use serde_json::{Value, json};

#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;
#[path = "support/m6_neural_mesh.rs"]
mod neural_mesh;

const DEFINITIONS: &str = r#"bzi 1
name = "Neural kitbash"
param height: float = 1.3m [0.5m..2m]
param lug_radius: float = 60cm
override height = 1.6m
override lug_radius = 71cm

material slate {base_color: [0.16, 0.21, 0.26, 1], metallic: 0.35, roughness: 0.55}
material trim {base_color: [0.1, 0.24, 0.32, 1], emissive: [0.1, 0.7, 1.0], emissive_strength: 4.0}

cleaned = external_part("neural_statue.glb") | condition_external {steps: [
    remove_degenerates {}, weld_vertices {}, fix_infacing_normals {},
    simplify {target_ratio: 0.5},
    recompute_normals {smooth_angle_deg: 45deg, overwrite_existing: true, recompute_tangents: true}
]}
fitted = fit_bounds {source: cleaned, target_extent_m: $height, center_xz: true, ground_y: true}
pedestal = revolve {points_rz: [[0m, 0m], [74cm, 0m], [77cm, 5cm], [65cm, 22cm], [74cm, 26cm], [0m, 26cm]], segments: 32}
    | paint(all, slate)
    | define_sockets {sockets: [{name: top, origin: [0m, 26cm, 0m], up: [0, 1, 0], forward: [0, 0, 1]}]}
lug = chamfered_box(18cm, 8cm, 11cm, 12mm) | transform {transform: {translate: [$lug_radius, 301mm, 0m]}}
proxy = collision_proxy {source: fitted, kind: box, margin_m: 2cm}
"#;

const BEAUTY: &str = r#"
root {source: pedestal, children: [
    {source: fitted, name: statue, attach: on_top(1mm)},
    for i in 0..4 {
        {source: lug, name: "lug_{i}", material: trim, transform: {rotate_deg: [0deg, $(i * 90deg), 0deg]}}
    }
]}
"#;

const COLLIDER: &str = r#"
root {source: fitted, name: fitted_statue}
root {source: proxy, name: collider}
"#;

const GLB: &str = "output/hero.glb";
const USDZ: &str = "output/hero.usdz";
const WORLD_ERROR: f64 = 2e-5;

struct Kitbash {
    _temp: tempfile::TempDir,
    root: PathBuf,
}

impl Kitbash {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("assets")).unwrap();
        fs::create_dir(root.join("output")).unwrap();
        fs::write(
            root.join("assets/neural_statue.glb"),
            neural_mesh::messy_glb(),
        )
        .unwrap();
        fs::write(root.join("kitbash.bzi"), [DEFINITIONS, BEAUTY].concat()).unwrap();
        Self { _temp: temp, root }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_baozi"))
            .current_dir(&self.root)
            .args(args)
            .output()
            .unwrap()
    }

    #[track_caller]
    fn json(&self, args: &[&str], status: i32) -> Value {
        let output = self.run(args);
        read_report(&output, status)
    }

    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.root.join(path)).unwrap_or_else(|error| panic!("read {path}: {error}"))
    }
}

#[track_caller]
fn read_report(output: &Output, status: i32) -> Value {
    let report = serde_json::from_slice::<Value>(&output.stdout);
    let detail = report.as_ref().ok().and_then(|report| {
        report
            .get("gate_failures")
            .filter(|failures| failures.as_array().is_some_and(|f| !f.is_empty()))
    });
    assert_eq!(
        output.status.code(),
        Some(status),
        "stdout: {}\nstderr: {}",
        detail.map_or_else(
            || String::from_utf8_lossy(&output.stdout).into_owned(),
            Value::to_string
        ),
        String::from_utf8_lossy(&output.stderr),
    );
    report.unwrap()
}

#[track_caller]
fn verify_cleanup(reports: &Value) {
    let reports = reports.as_array().expect("cleanup reports");
    assert_eq!(reports.len(), 1, "{reports:?}");
    let report = &reports[0];
    assert_eq!(report["logical_ref"], "neural_statue.glb");
    assert_eq!(report["def_name"], "cleaned");
    assert_eq!(
        report["adapter_tag"],
        baozi::model_cleanup::CLEANUP_ADAPTER_TAG
    );
    let steps = report["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 5);
    let [remove, weld, repair, simplify, normals] = steps.as_slice() else {
        unreachable!()
    };
    assert_eq!(remove["step_name"], "remove_degenerates");
    assert_eq!(remove["status"], "applied");
    let total = neural_mesh::SHELL_TRIANGLES + neural_mesh::PATCH_TRIANGLES;
    assert_eq!(remove["triangles_before"], total + 1);
    assert_eq!(remove["triangles_after"], total);
    assert_eq!(weld["step_name"], "weld_vertices");
    assert_eq!(repair["step_name"], "fix_infacing_normals");
    assert_eq!(repair["status"], "partial");
    for code in [
        "fix_normals.skipped_non_manifold",
        "fix_normals.skipped_open_shell",
    ] {
        assert!(
            repair["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| {
                    diagnostic["code"] == code
                        && diagnostic["severity"] == "warning"
                        && diagnostic["source_mesh"] == 0
                }),
            "{repair}"
        );
    }
    assert_eq!(simplify["step_name"], "simplify");
    assert_eq!(simplify["status"], "partial");
    assert_eq!(simplify["triangles_before"], total);
    let after = simplify["triangles_after"].as_u64().unwrap() as usize;
    assert!(after > neural_mesh::PATCH_TRIANGLES);
    assert!(
        after - neural_mesh::PATCH_TRIANGLES <= neural_mesh::SHELL_TRIANGLES * 3 / 4,
        "closed shells should materially shrink while primitive 1 is skipped: {simplify}"
    );
    assert!(
        simplify["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| {
                diagnostic["code"] == "simplify_mesh.non_manifold"
                    && diagnostic["severity"] == "warning"
                    && diagnostic["source_mesh"] == 0
                    && diagnostic["source_primitive"] == 1
            }),
        "{simplify}"
    );
    assert_eq!(normals["step_name"], "recompute_normals");
}

#[track_caller]
fn pngs(kit: &Kitbash, directory: &str) {
    let entries = fs::read_dir(kit.root.join(directory))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".png"))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(entries, ["normals.png".into(), "shaded.png".into()].into());
    let normals = kit.read(&format!("{directory}/normals.png"));
    let shaded = kit.read(&format!("{directory}/shaded.png"));
    for data in [&normals, &shaded] {
        assert!(data.starts_with(b"\x89PNG\r\n\x1a\n") && data.len() > 1024);
    }
    assert_ne!(normals, shaded);
}

#[track_caller]
fn strict_glb(kit: &Kitbash, filename: &str) -> Scene {
    let path = kit.root.join(filename);
    Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(GltfStrictPreset::KhronosValidator)
        .read_file(&path)
        .unwrap_or_else(|error| panic!("strict readback of {filename}: {error}"))
        .scene
}

fn glb_document(bytes: &[u8]) -> Value {
    assert_eq!(&bytes[..4], b"glTF");
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    serde_json::from_slice(&bytes[20..20 + size]).unwrap()
}

#[track_caller]
fn verify_exports(kit: &Kitbash, receipt: &Value, glb: &str, usdz: &str) -> Scene {
    let exports = receipt["data"]["exports"].as_array().unwrap();
    let export = |path| {
        let name = Path::new(path).file_name().unwrap().to_str().unwrap();
        exports
            .iter()
            .find(|export| export["filename"] == name)
            .unwrap()
    };
    assert!(export(glb)["loss_occurred"].is_boolean());
    assert_eq!(export(usdz)["loss_occurred"], true);
    assert!(
        !receipt["new_findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| { finding["code"] == "gltf.emissive_range" })
    );

    let doc = glb_document(&kit.read(glb));
    assert!(
        doc["bufferViews"]
            .as_array()
            .unwrap()
            .iter()
            .any(|view| { view["extensions"]["EXT_meshopt_compression"].is_object() })
    );
    let materials = doc["materials"].as_array().unwrap();
    let material = materials
        .iter()
        .find(|material| material["name"] == "trim")
        .unwrap_or_else(|| panic!("missing trim material: {materials:?}"));
    assert_eq!(material["emissiveFactor"][2], 1.0);
    assert_eq!(
        material["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"],
        4.0
    );
    let package = kit.read(usdz);
    assert_eq!(&package[..4], b"PK\x03\x04");
    assert_eq!(
        &package[8..10],
        &[0, 0],
        "the USD stage is stored without ZIP compression"
    );
    let usd = Importer::default()
        .read_file(kit.root.join(usdz))
        .unwrap()
        .scene;
    let gltf = strict_glb(kit, glb);
    assert_geometry_close(&gltf, &usd);
    gltf
}

fn is_within(scene: &Scene, mut current: Option<NodeId>, name: &str) -> bool {
    while let Some(id) = current {
        let node = &scene[id];
        if node.name.as_deref() == Some(name) {
            return true;
        }
        current = node.parent;
    }
    false
}

fn statue_triangle_counts(scene: &Scene) -> [usize; 2] {
    let counts: Vec<_> = scene
        .mesh_instances_iter()
        .filter(|(_, instance)| is_within(scene, Some(instance.node), "Neural scan"))
        .flat_map(|(_, instance)| &scene[instance.mesh].primitives)
        .map(|primitive| {
            assert_eq!(primitive.topology, TopologyKind::Triangles);
            primitive.face_count()
        })
        .collect();
    counts
        .try_into()
        .expect("expected two Neural scan primitives")
}

fn world_vertices(scene: &Scene, within: Option<&str>) -> Vec<[f64; 3]> {
    scene
        .placements(&scene.compute_world_transforms())
        .filter(|placement| within.is_none_or(|name| is_within(scene, placement.node, name)))
        .flat_map(|placement| {
            scene[placement.mesh]
                .primitives
                .iter()
                .flat_map(move |primitive| {
                    (0..primitive.positions.len()).map(move |i| {
                        placement
                            .transform
                            .transform_point3_f64(primitive.positions.get_f64(i))
                    })
                })
        })
        .collect()
}

#[track_caller]
fn assert_geometry_close(first: &Scene, second: &Scene) {
    let first = world_vertices(first, None);
    let second = world_vertices(second, None);
    assert!(!first.is_empty() && !second.is_empty());
    for (source, destination) in [(&first, &second), (&second, &first)] {
        for point in source {
            assert!(
                destination
                    .iter()
                    .any(|other| (0..3)
                        .all(|axis| { (point[axis] - other[axis]).abs() <= WORLD_ERROR })),
                "No readback point within {WORLD_ERROR} m of {point:?}"
            );
        }
    }
}

fn bounds(scene: &Scene, within: &str) -> ([f64; 3], [f64; 3]) {
    let points = world_vertices(scene, Some(within));
    assert!(!points.is_empty(), "no geometry under {within}");
    points.into_iter().fold(
        ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]),
        |(min, max), point| {
            (
                std::array::from_fn(|axis| min[axis].min(point[axis])),
                std::array::from_fn(|axis| max[axis].max(point[axis])),
            )
        },
    )
}

#[track_caller]
fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= WORLD_ERROR,
        "{actual} differs from {expected}"
    );
}

fn verify_statue(scene: &Scene) {
    let (min, max) = bounds(scene, "Neural scan");
    close(min[1], 0.26 + 0.001);
    close(max[1] - min[1], 1.5);
    assert!(
        max[0] - min[0] < 1.0,
        "outside expected scan bounds: {min:?} to {max:?}"
    );
    assert!(world_vertices(scene, Some("collider")).is_empty());
    let mut centers: Vec<(f64, f64)> = Vec::new();
    for i in 0..4 {
        let (min, max) = bounds(scene, &format!("lug_{i}"));
        let center = ((min[0] + max[0]) / 2.0, (min[2] + max[2]) / 2.0);
        close(center.0.hypot(center.1), 0.71);
        assert!(
            centers
                .iter()
                .all(|other| (center.0 - other.0).hypot(center.1 - other.1) > 0.9)
        );
        centers.push(center);
    }
}

#[test]
fn apply_build_checkout_and_collider_roundtrip() {
    let kit = Kitbash::new();
    let apply = [
        "apply",
        "kitbash.bzi",
        "--init",
        "--session",
        "work",
        "--asset-root",
        "assets",
        "--param",
        "height=1.5",
        "--target",
        "web",
        "--no-strict",
        "--check-contacts",
        "--render",
        "output/quad/",
        "--mode",
        "shaded",
        "--mode",
        "normals",
        "--size",
        "384",
        "--out",
        GLB,
        "--out",
        USDZ,
        "--json",
    ];
    let dry = kit.json(&[&apply[..], &["--dry-run"]].concat(), 0);
    assert_eq!(dry["committed"], false);
    assert!(!kit.root.join("work").exists());
    assert!(!kit.root.join("output/quad").exists());
    let planned = dry["data"]["planned_artifacts"].as_array().unwrap();
    for name in [
        "quad/shaded.png",
        "quad/normals.png",
        "hero.glb",
        "hero.usdz",
    ] {
        assert!(
            planned.iter().any(|artifact| artifact["filename"] == name),
            "{dry}"
        );
    }

    let applied = kit.json(&apply, 0);
    assert_eq!(applied["committed"], true);
    assert_eq!(applied["data"]["lint"]["contacts"]["body_count"], 6);
    assert_eq!(
        applied["data"]["lint"]["contacts"]["status_counts"]["intersecting"],
        0
    );
    verify_cleanup(&applied["data"]["cleanup"]);
    pngs(&kit, "output/quad");
    let applied_scene = verify_exports(&kit, &applied, GLB, USDZ);
    verify_statue(&applied_scene);

    let source = strict_glb(&kit, "assets/neural_statue.glb");
    let [source_shell, source_patch] = statue_triangle_counts(&source);
    assert_eq!(source_shell, neural_mesh::SHELL_TRIANGLES + 1);
    assert_eq!(source_patch, neural_mesh::PATCH_TRIANGLES);
    let [shell, patch] = statue_triangle_counts(&applied_scene);
    assert!(
        (1..=source_shell * 3 / 4).contains(&shell),
        "closed-shell primitive should materially shrink, from {source_shell} to {shell} triangles"
    );
    assert_eq!(patch, source_patch, "non-manifold primitive triangle count");

    let rebuilt = kit.json(
        &[
            "session",
            "build",
            "--session",
            "work",
            "--target",
            "web",
            "--no-strict",
            "--out",
            "output/rebuild.glb",
            "--out",
            "output/rebuild.usdz",
            "--render",
            "output/quad",
            "--mode",
            "shaded,normals",
            "--size",
            "384",
            "--json",
        ],
        0,
    );
    verify_cleanup(&rebuilt["data"]["cleanup"]);
    let scene = verify_exports(&kit, &rebuilt, "output/rebuild.glb", "output/rebuild.usdz");
    assert_geometry_close(&applied_scene, &scene);
    pngs(&kit, "output/quad");

    let digest = kit.json(&["session", "inspect", "--session", "work", "--json"], 0)
        ["data"]["revision"]["recipe_digest"].clone();
    assert_eq!(digest.as_str().unwrap().len(), 64);
    for (name, template) in [("expanded", false), ("template", true)] {
        let path = format!("output/{name}.bzi");
        let mut checkout = vec![
            "checkout-recipe",
            "--session",
            "work",
            "--out",
            &path,
            "--format",
            "bzi",
            "--json",
        ];
        if template {
            checkout.push("--template");
        }
        kit.json(&checkout, 0);
        let text = String::from_utf8(kit.read(&path)).unwrap();
        assert!(text.starts_with("bzi 1\n"));
        kit.json(
            &[
                "apply",
                &path,
                "--init",
                "--session",
                name,
                "--asset-root",
                "assets",
                "--json",
            ],
            0,
        );
        let roundtrip = kit.json(&["session", "inspect", "--session", name, "--json"], 0);
        assert_eq!(roundtrip["data"]["revision"]["recipe_digest"], digest);
    }
    kit.json(
        &[
            "session",
            "edit",
            "--session",
            "template",
            "--set",
            "param.height=1.7",
            "--json",
        ],
        0,
    );
    let edited = kit.json(
        &["session", "inspect", "--session", "template", "--json"],
        0,
    );
    assert_ne!(edited["data"]["revision"]["recipe_digest"], digest);
    assert_eq!(
        edited["data"]["revision"]["param_overrides"],
        json!({
            "height": {"kind": "float", "value": 1.7},
            "lug_radius": {"kind": "float", "value": 0.71},
        })
    );

    // Check the explicitly placed proxy in its own build, outside the visual and contact scene.
    fs::write(
        kit.root.join("collider.bzi"),
        [DEFINITIONS, COLLIDER].concat(),
    )
    .unwrap();
    kit.json(
        &[
            "build",
            "collider.bzi",
            "--asset-root",
            "assets",
            "--param",
            "height=1.5",
            "--out",
            "output/collider.glb",
            "--json",
        ],
        0,
    );
    let collider = strict_glb(&kit, "output/collider.glb");
    let (statue_min, statue_max) = bounds(&collider, "Neural scan");
    close(statue_min[1], 0.0);
    close(statue_max[1], 1.5);
    let (proxy_min, proxy_max) = bounds(&collider, "collider");
    for axis in 0..3 {
        close(statue_min[axis] - proxy_min[axis], 0.02);
        close(proxy_max[axis] - statue_max[axis], 0.02);
    }
}

#[test]
fn standalone_lint_gates_on_cleanup_and_plans_directory_previews() {
    let kit = Kitbash::new();
    let build = [
        "build",
        "kitbash.bzi",
        "--asset-root",
        "assets",
        "--param",
        "height=1.5",
        "--out",
        GLB,
        "--render",
        "output/build-quad/",
        "--mode",
        "shaded,normals",
        "--size",
        "384",
        "--lint",
        "--json",
    ];
    let blocked = kit.run(&[&build[..], &["--fail-on", "warning"]].concat());
    let report = read_report(&blocked, 1);
    assert_eq!(report["lint"]["passed"], false);
    verify_cleanup(&report["cleanup"]);
    for key in ["diagnostics", "lint"] {
        let diagnostics = if key == "lint" {
            &report[key]["findings"]
        } else {
            &report[key]
        };
        assert!(
            diagnostics
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| diagnostic["code"] == "simplify_mesh.non_manifold")
        );
    }
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("warning[simplify_mesh.non_manifold]")
    );
    assert!(!kit.root.join(GLB).exists());
    let dry = kit.json(
        &[&build[..], &["--fail-on", "error", "--dry-run"]].concat(),
        0,
    );
    assert_eq!(dry["lint"]["passed"], true);
    assert!(!kit.root.join("output/build-quad").exists());
    let report = kit.json(&[&build[..], &["--fail-on", "error"]].concat(), 0);
    verify_cleanup(&report["cleanup"]);
    assert_eq!(
        report["resolved_params"],
        json!({"height": 1.5, "lug_radius": 0.71})
    );
    assert_eq!(report["recipe_digest"], dry["recipe_digest"]);
    pngs(&kit, "output/build-quad");
    kit.json(
        &[
            "render",
            GLB,
            "output/render-quad/",
            "--mode",
            "shaded,normals",
            "--size",
            "384",
            "--json",
        ],
        0,
    );
    pngs(&kit, "output/render-quad");
}

#[test]
fn mcp_kitbash_edit_and_build_with_a_compact_tool_list() {
    for version in ["2024-11-05", "2025-03-26"] {
        let kit = Kitbash::new();
        let mut server = mcp_stdio::Server::start(
            &kit.root,
            &[
                "--init",
                "--asset-root",
                "assets",
                "--export-root",
                "output",
            ],
        );
        assert_eq!(server.init(version)["protocolVersion"], version);
        let tools = server.list_tools(json!("tools"), version);
        let tools = tools["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 4);

        let template = fs::read_to_string(kit.root.join("kitbash.bzi")).unwrap();
        let parsed = parse_recipe_bzi(
            &template,
            &ModelBudget::default(),
            &TextParseBudget::default(),
            &TemplateBudget::default(),
        )
        .unwrap();
        let recipe: Value = serde_json::from_str(&parsed.template_json).unwrap();
        let edited = server.call("edit", json!({
            "request_id": "kitbash", "expected_head": "force_latest",
            "ops": [{"op": "replace_recipe", "recipe": recipe, "params": {"height": 1.5, "lug_radius": 0.71}}],
            "asset_ingest": {"asset_root": "assets"},
            "verify": {"strict": false},
        }), false);
        assert_eq!(edited["committed"], true);
        verify_cleanup(&edited["data"]["cleanup"]);
        let built = server.call(
            "build",
            json!({
                "delivery": {"target": "web"}, "lint": {"strict": false},
                "exports": [
                    {"filename": "hero.glb"}, {"filename": "hero.usdz"},
                    {"filename": "reference.glb", "compress": "none"},
                ],
                "renders": [
                    {"filename": "quad/shaded.png", "mode": "shaded", "size": 384},
                    {"filename": "quad/normals.png", "mode": "normals", "size": 384},
                ],
                "materialize": {"output_dir": "output"},
            }),
            false,
        );
        verify_cleanup(&built["data"]["cleanup"]);
        pngs(&kit, "output/quad");
        let scene = verify_exports(&kit, &built, GLB, USDZ);
        verify_statue(&scene);
        assert!(
            !glb_document(&kit.read("output/reference.glb"))
                .to_string()
                .contains("EXT_meshopt_compression")
        );
        assert_geometry_close(&scene, &strict_glb(&kit, "output/reference.glb"));
        server.finish(0);
    }
}
