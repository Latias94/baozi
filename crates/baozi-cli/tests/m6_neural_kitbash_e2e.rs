#![forbid(unsafe_code)]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::{Value, json};

#[path = "support/m65_kitbash_assertions.rs"]
mod assertions;
#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;
#[path = "support/m6_neural_mesh.rs"]
mod neural_mesh;
use assertions::{
    assert_geometry_close, bounds, close, glb_document, pngs, statue_triangle_counts, strict_glb,
    verify_cleanup, verify_exports, verify_statue, verify_statue_topology,
};

const DEFINITIONS: &str = r#"bzi 1
option up_axis = +Y
name = "Neural kitbash"
param height: length = 1.3m [0.5m..2m]
param lug_radius: length = 60cm
param lug_count: uint = 6 [3..12]
param with_crown: bool = true
override height = 1.6m
override lug_radius = 71cm

material slate {base_color: [0.16, 0.21, 0.26, 1], metallic: 0.35, roughness: 0.55}
material trim {base_color: [0.1, 0.24, 0.32, 1], emissive: [0.1, 0.7, 1.0], emissive_strength: 4.0}

cleaned = external_part("neural_statue.glb") | condition_external {steps: [
    remove_degenerates {}, weld_vertices {}, fix_infacing_normals {},
    simplify {target_ratio: 0.5},
    recompute_normals {smooth_angle_deg: 45deg, overwrite_existing: true, recompute_tangents: true}
]}
fitted = fit_bounds {source: cleaned, target_extent_m: height, center_xz: true, ground_y: true}
pedestal = revolve {points_rz: [[0m, 0m], [74cm, 0m], [77cm, 5cm], [65cm, 22cm], [74cm, 26cm], [0m, 26cm]], segments: 32}
    | paint(all, slate)
    | define_sockets {sockets: [{name: top, origin: [0m, 26cm, 0m], up: [0, 1, 0], forward: [0, 0, 1]}]}
part trim_lug(radius: length, azimuth: angle) -> shape {
    chamfered_box(18cm, 8cm, 11cm, 12mm) | translate(radius * cos(azimuth), 301mm, radius * sin(azimuth))
}
crown = cylinder(14cm, 4cm, 32) | translate(0, 0, 0)
proxy = collision_proxy {source: fitted, kind: box, margin_m: 2cm}
"#;

const BEAUTY: &str = r#"
for i in 0..lug_count {
    lug_{i} = trim_lug(lug_radius, 360deg * i / lug_count)
}
root {source: pedestal, children: [
    {source: fitted, name: statue, attach: on_top(1mm)},
    for i in 0..lug_count {
        {source: lug_{i}, name: "lug_{i}", material: trim}
    }
]}
if with_crown {
    root {source: crown, name: crown, translate: [0, height + 361mm, 0]}
}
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

#[test]
fn apply_build_checkout_and_collider_roundtrip() {
    let kit = Kitbash::new();
    let apply = [
        "session",
        "apply",
        "kitbash.bzi",
        "--init",
        "--session",
        "work",
        "--asset-root",
        "assets",
        "--param",
        "height=150cm",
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
    // `--target web` batches the 6 identical-material trim lugs onto the pedestal.
    assert_eq!(applied["data"]["lint"]["contacts"]["body_count"], 4);
    assert_eq!(
        applied["data"]["lint"]["contacts"]["status_counts"]["intersecting"],
        0
    );
    verify_cleanup(&applied["data"]["cleanup"]);
    pngs(&kit, "output/quad");
    let applied_scene = verify_exports(&kit, &applied, GLB, USDZ);
    verify_statue(&applied_scene, 6, true);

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
    verify_statue_topology(&source, &applied_scene);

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
            "session",
            "checkout",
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
                "session",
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

    kit.json(
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--set",
            "param.lug_count=8",
            "--set",
            "param.with_crown=false",
            "--json",
        ],
        0,
    );
    kit.json(
        &[
            "session",
            "build",
            "--session",
            "work",
            "--out",
            "output/eight.glb",
            "--json",
        ],
        0,
    );
    verify_statue(&strict_glb(&kit, "output/eight.glb"), 8, false);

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
            "height=150cm",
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
        "height=150cm",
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
        json!({"height": 1.5, "lug_radius": 0.71, "lug_count": 6, "with_crown": true})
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
        let edited = server.call(
            "edit",
            json!({
                "request_id": "kitbash", "expected_head": "force_latest",
                "ops": [{"op": "replace_recipe", "recipe": template, "params": {"height": 1.5}}],
                "asset_ingest": {"asset_root": "assets"},
                "verify": {"strict": false},
            }),
            false,
        );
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
        verify_statue(&scene, 6, true);
        assert!(
            !glb_document(&kit.read("output/reference.glb"))
                .to_string()
                .contains("EXT_meshopt_compression")
        );
        assert_geometry_close(&scene, &strict_glb(&kit, "output/reference.glb"));
        server.finish(0);
    }
}

#[test]
fn dynamic_kitbash_locks_unplaced_references_only_while_enabled() {
    let kit = Kitbash::new();
    let optional = r#"
param with_spare: bool = false
if with_spare {
    spare = external_part("spare.glb")
}
"#;
    let spare_path = kit.root.join("assets/spare.glb");
    let spares = [neural_mesh::spare_glb(0.25), neural_mesh::spare_glb(0.75)];
    let expected_digests = spares.each_ref().map(|bytes| mcp_stdio::sha256_hex(bytes));
    assert_ne!(expected_digests[0], expected_digests[1]);
    fs::write(
        kit.root.join("dynamic.bzi"),
        [DEFINITIONS, BEAUTY, optional].concat(),
    )
    .unwrap();
    kit.json(
        &[
            "session",
            "apply",
            "dynamic.bzi",
            "--init",
            "--session",
            "work",
            "--asset-root",
            "assets",
            "--json",
        ],
        0,
    );
    let inspect = || kit.json(&["session", "inspect", "--session", "work", "--json"], 0);
    let before = inspect();
    let lock = &before["data"]["revision"]["asset_lock"];
    let primary = &lock["assets"]["neural_statue.glb"];
    assert!(primary.is_object());
    let primary_digest = &primary["files"]["neural_statue.glb"]["sha256"];
    assert_eq!(
        primary_digest,
        &mcp_stdio::sha256_hex(&kit.read("assets/neural_statue.glb"))
    );
    assert!(lock["assets"]["spare.glb"].is_null());
    let set = [
        "session",
        "edit",
        "--session",
        "work",
        "--json",
        "--set",
        "param.with_spare=true",
    ];
    for (bytes, expected_digest) in spares.iter().zip(&expected_digests) {
        fs::write(&spare_path, bytes).unwrap();
        let disabled = inspect();
        let failed = kit.json(&set, 1);
        assert_eq!(failed["error_kind"], "unpinned_asset_access");
        assert_eq!(
            inspect(),
            disabled,
            "a failed activation must leave HEAD and the asset lock intact"
        );
        kit.json(&[&set[..], &["--asset-root", "assets"]].concat(), 0);
        let active = inspect();
        assert!(active["data"]["recipe"]["defs"]["spare"].is_object());
        assert_eq!(
            active["data"]["recipe"]["roots"],
            before["data"]["recipe"]["roots"]
        );
        let active_assets = &active["data"]["revision"]["asset_lock"]["assets"];
        let spare = &active_assets["spare.glb"];
        assert_eq!(active_assets["neural_statue.glb"], *primary);
        assert_eq!(spare["files"]["spare.glb"]["sha256"], *expected_digest);
        assert_ne!(&spare["files"]["spare.glb"]["sha256"], primary_digest);
        assert_ne!(spare["content_digest"], primary["content_digest"]);
        kit.json(
            &[
                "session",
                "edit",
                "--session",
                "work",
                "--set",
                "param.with_spare=false",
                "--json",
            ],
            0,
        );
        assert_eq!(&inspect()["data"]["revision"]["asset_lock"], lock);
    }
}
