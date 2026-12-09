//! End-to-end checks for the primer, disk recovery, and CLI delivery flags.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use baozi::scene::{Image, ImageData};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;

const MAIN: &str =
    "bzi 1\nuse \"./rotor.bzi\" as rotor\nbody = rotor.make()\nnode { source: body }\n";

fn rotor(height: u32) -> String {
    format!("bzi 1\npart make() -> shape {{ box(15mm, 20mm, {height}mm) }}\n")
}

fn cli(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_baozi"));
    command.current_dir(dir);
    command
}

#[track_caller]
fn run(dir: &Path, args: &[&str]) -> String {
    let output = cli(dir).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[track_caller]
fn report(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&run(dir, args)).unwrap()
}

#[track_caller]
fn png_pixels(bytes: Vec<u8>) -> baozi::SharedBytes {
    let data = ImageData::Encoded {
        bytes: bytes.into(),
        media_type: Some("image/png".into()),
        uri: None,
    };
    let decoded = baozi::image_codec::decode_image_rgba8(
        &Image::new(data),
        Default::default(),
        &baozi::CancellationToken::default(),
    )
    .unwrap();
    assert_eq!((decoded.width, decoded.height), (64, 64));
    decoded.bytes
}

#[test]
fn fresh_mcp_session_repairs_a_module_that_was_already_broken() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let main = MAIN.replace("./rotor.bzi", "./sub.bzi");
    fs::write(dir.join("main.bzi"), &main).unwrap();
    let module = dir.join("sub.bzi");
    fs::write(&module, "bzi 1\n@\n").unwrap();

    let mut server = mcp_stdio::Server::start(dir, &["--init", "--recipe", "main.bzi"]);
    server.init("2025-03-26");
    let inspected = server.call("query", json!({"action":"inspect"}), true);
    assert_eq!(inspected["head"]["commit_seq"], 0);
    assert_eq!(inspected["head"]["recipe_rev"], Value::Null);
    assert_eq!(inspected["committed"], false);
    assert_eq!(
        inspected["data"]["diagnostics"],
        json!([{
            "file":"sub.bzi", "line":2, "column":1,
            "code":"bzi.syntax_error", "message":"unexpected text character"
        }])
    );

    let repair = json!({"request_id":"first-repair", "expected_head":{"exact":{
        "store_instance_id":inspected["head"]["store_instance_id"], "commit_seq":0, "recipe_rev":null}},
        "ops":[{"op":"write_module", "path":"./sub.bzi", "content":rotor(16)}]});
    let fixed = server.call("edit", repair, false);
    assert_eq!(fixed["committed"], true);
    assert_eq!(fixed["head"]["commit_seq"], 1);
    assert!(fixed["head"]["recipe_rev"].is_string());
    assert_eq!(fs::read_to_string(&module).unwrap(), rotor(16));
    assert_eq!(fs::read_to_string(dir.join("main.bzi")).unwrap(), main);
    server.finish(0);

    let mut server = mcp_stdio::Server::start(dir, &["--asset-root", "."]);
    server.init("2025-03-26");
    let inspected = server.call("query", json!({"action":"inspect"}), false);
    assert_eq!(inspected["head"], fixed["head"]);
    let external = rotor(20);
    fs::write(&module, &external).unwrap();
    let conflict = server.call(
        "edit",
        json!({"request_id":"pending-sync", "expected_head":"force_latest",
        "ops":[{"op":"write_module", "path":"./sub.bzi", "content":rotor(30)}]}),
        true,
    );
    assert_eq!(conflict["code"], "head_conflict");
    assert_eq!(conflict["head"], fixed["head"]);
    assert_eq!(fs::read_to_string(module).unwrap(), external);
    let synced = server.call("query", json!({"action":"inspect"}), false);
    assert_eq!(synced["head"]["commit_seq"], 2);
    assert_ne!(synced["head"]["recipe_rev"], fixed["head"]["recipe_rev"]);
    server.finish(0);
}

#[test]
fn broken_disk_module_keeps_mcp_reachable_and_accepts_a_verified_repair() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("main.bzi"), MAIN).unwrap();
    let module = dir.join("rotor.bzi");
    fs::write(&module, rotor(10)).unwrap();
    let mut server = mcp_stdio::Server::start(dir, &["--init", "--recipe", "main.bzi"]);
    server.init("2025-03-26");
    let initial = server.call("query", json!({"action":"inspect"}), false);
    fs::write(&module, rotor(20)).unwrap();
    let synced = server.call("query", json!({"action":"inspect"}), false);
    assert_ne!(synced["head"], initial["head"]);

    let broken = "bzi 1\n# malformed expression\n@\n";
    fs::write(&module, broken).unwrap();
    let described = server.call("query", json!({"action":"describe", "op":"box"}), false);
    assert_eq!(described["data"]["node_ops"][0]["name"], "box");
    let observed = server.call("query", json!({"action":"inspect"}), true);
    let validated = server.call("query", json!({"action":"validate"}), true);
    for rejected in [&observed, &validated] {
        assert_eq!(rejected["head"], synced["head"]);
        assert_eq!(rejected["committed"], false);
        let diagnostic = &rejected["data"]["diagnostics"][0];
        assert_eq!(diagnostic["file"], "rotor.bzi");
        assert_eq!(diagnostic["line"], 3);
        assert_eq!(diagnostic["column"], 1);
        assert_eq!(diagnostic["code"], "bzi.syntax_error");
        assert_eq!(diagnostic["message"], "unexpected text character");
    }

    let undo = server.call(
        "history",
        json!({"action":"undo", "request_id":"undo-sync", "expected_head":"force_latest"}),
        false,
    );
    assert_eq!(undo["head"]["recipe_rev"], initial["head"]["recipe_rev"]);
    let log = server.call("history", json!({"action":"log", "limit":1}), false);
    assert_eq!(log["data"]["commits"][0]["action"], "undo");
    assert_eq!(log["head"], undo["head"]);
    let status = server.call("query", json!({"action":"status"}), false);
    assert_eq!(status["head"], undo["head"]);
    assert_eq!(status["data"]["diagnostics"], Value::Null);
    assert_eq!(fs::read_to_string(&module).unwrap(), rotor(10));
    server.finish(0);

    let mut server = mcp_stdio::Server::start(dir, &["--recipe", "main.bzi"]);
    server.init("2025-03-26");
    let status = server.call("query", json!({"action":"status"}), false);
    assert_eq!(status["head"], undo["head"]);
    let redo = server.call(
        "history",
        json!({"action":"redo", "request_id":"redo-sync", "expected_head":"force_latest"}),
        false,
    );
    assert_eq!(redo["head"]["recipe_rev"], synced["head"]["recipe_rev"]);
    assert_eq!(fs::read_to_string(&module).unwrap(), rotor(20));

    let malformed = json!({"request_id":"malformed-repair", "expected_head":"force_latest",
        "ops":[{"op":"write_module", "path":"./rotor.bzi", "content":broken}]});
    for original in [broken, rotor(25).as_str()] {
        fs::write(&module, original).unwrap();
        let rejected = server.call("edit", malformed.clone(), true);
        assert_eq!(
            rejected["data"]["diagnostics"],
            observed["data"]["diagnostics"]
        );
        assert_eq!(rejected["gate_failures"], observed["gate_failures"]);
        assert_eq!(rejected["committed"], false);
        assert_eq!(rejected["head"], redo["head"]);
        assert_eq!(fs::read_to_string(&module).unwrap(), original);
    }
    fs::write(&module, broken).unwrap();

    let invalid = json!({"request_id":"invalid-repair", "expected_head":"force_latest",
        "ops":[{"op":"write_module", "path":"./rotor.bzi", "content":rotor(0)}]});
    let rejected = server.call("edit", invalid, true);
    assert_eq!(rejected["head"], redo["head"]);
    assert_eq!(fs::read_to_string(&module).unwrap(), broken);

    let repair = json!({"request_id":"repair", "expected_head":{"exact":{
        "store_instance_id":redo["head"]["store_instance_id"], "commit_seq":redo["head"]["commit_seq"],
        "recipe_rev":redo["head"]["recipe_rev"]}},
        "ops":[{"op":"write_module", "path":"./rotor.bzi", "content":rotor(30)}]});
    let fixed = server.call("edit", repair.clone(), false);
    assert_eq!(fixed["committed"], true);
    assert_eq!(
        fixed["head"]["commit_seq"].as_u64().unwrap(),
        redo["head"]["commit_seq"].as_u64().unwrap() + 1
    );
    assert_eq!(fs::read_to_string(&module).unwrap(), rotor(30));
    assert_eq!(server.call("edit", repair, false)["replayed"], true);
    let inspected = server.call("query", json!({"action":"inspect"}), false);
    assert_eq!(inspected["head"], fixed["head"]);
    let mut previews = Vec::new();
    for shading in ["toon", "matcap"] {
        let result = server.request(
            json!("render"),
            "tools/call",
            json!({"name":"query", "arguments":{
                "action":"render", "shading":shading, "size":64
            }}),
        );
        let rendered = mcp_stdio::tool_result(&result, false);
        assert_eq!(rendered["head"], fixed["head"]);
        assert_eq!(rendered["data"]["mode"], "shaded");
        assert_eq!(rendered["data"]["shading"], shading);
        let height = rendered["data"]["bounds"]["extents_mm"][2]
            .as_f64()
            .unwrap();
        assert!((height - 30.0).abs() < 1e-4, "{rendered}");
        let png = STANDARD
            .decode(result["result"]["content"][1]["data"].as_str().unwrap())
            .unwrap();
        previews.push(png_pixels(png));
    }
    assert_ne!(previews[0], previews[1]);
    server.finish(0);
}

#[test]
fn mcp_build_contact_lint_defaults_to_lenient_export() {
    let temp = tempfile::tempdir().unwrap();
    let mut server = mcp_stdio::Server::start(temp.path(), &["--init"]);
    server.init("2025-03-26");
    let applied = server.call("edit", json!({
        "request_id":"export-probe", "expected_head":"force_latest", "ops":[{
            "op":"replace_recipe", "recipe":"bzi 1\nbody = box(15mm, 20mm, 30mm)\nnode { source: body, ground: true }\n"
        }]
    }), false);
    assert_eq!(applied["committed"], true);

    let mut build = json!({"exports":[{"filename":"body.glb"}]});
    let baseline = server.call("build", build.clone(), false);
    build["lint"] = json!({"contact_config":{"enabled":true}});
    let lenient = server.call("build", build.clone(), false);
    assert_eq!(
        lenient["artifacts"][0]["sha256"],
        baseline["artifacts"][0]["sha256"]
    );
    let warnings: Vec<_> = lenient["new_findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["severity"] == "warning")
        .map(|finding| finding["code"].as_str().unwrap())
        .collect();
    assert_eq!(warnings, ["gltf.position_precision"], "{lenient}");
    assert_eq!(lenient["data"]["exports"][0]["loss_occurred"], true);

    build["lint"]["strict"] = json!(true);
    let rejected = server.call("build", build, true);
    assert_eq!(rejected["gate_failures"][0]["code"], "export_failed");
    assert!(
        rejected["gate_failures"][0]["message"]
            .as_str()
            .unwrap()
            .contains("gltf.position_precision"),
        "{rejected}"
    );
    assert_eq!(rejected["artifacts"], json!([]));
    server.finish(0);
}

#[test]
fn mcp_build_renders_a_pbr_vlm_hud_png() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("main.bzi"), MAIN).unwrap();
    fs::write(dir.join("rotor.bzi"), rotor(30)).unwrap();
    let mut server = mcp_stdio::Server::start(dir, &["--init", "--recipe", "main.bzi"]);
    server.init("2025-03-26");
    let render = |server: &mut mcp_stdio::Server, hud| {
        let response = server.request(
            json!("hud"),
            "tools/call",
            json!({
                "name":"build", "arguments":{"renders":[{
                    "filename":"hud.png", "mode":"pbr", "view":"front", "size":64, "vlm_hud":hud
                }]}
            }),
        );
        let receipt = mcp_stdio::tool_result(&response, false);
        assert_eq!(receipt["artifacts"][0]["filename"], "hud.png");
        let png = STANDARD
            .decode(response["result"]["content"][1]["data"].as_str().unwrap())
            .unwrap();
        png_pixels(png)
    };
    assert_ne!(render(&mut server, true), render(&mut server, false));
    server.finish(0);
}

#[test]
fn cli_and_mcp_share_the_primer_and_keep_tool_discovery_compact() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let primer = run(dir, &["describe", "primer"]);
    assert!(primer.len() < 7_200 && !primer.trim().is_empty());
    for token in [
        "loft",
        "subdivide",
        "deform",
        "skeleton",
        "skin",
        "1rad",
        "agnostic",
        "assembly",
        "project_decal",
        "collision_proxy",
        "use \"./parts.bzi\" as parts",
        "kind: bone_proximity, falloff: 4.0, max_influences: 4",
        "--shading",
    ] {
        assert!(primer.contains(token), "missing {token}");
    }
    assert!(run(dir, &["describe"]).contains("primer"));
    let collision = run(dir, &["describe", "collision_proxy"]);
    assert!(!collision.contains("sphere"), "{collision}");
    for kind in ["box", "capsule", "convex_hull", "convex_decomposition"] {
        assert!(collision.contains(kind), "{collision}");
    }
    let bake = run(dir, &["describe", "bake_surface_maps"]);
    for token in ["persistence", "0.1..=0.9", "persistence_bp", "100..=900"] {
        assert!(bake.contains(token), "{bake}");
    }

    let mut server = mcp_stdio::Server::start(dir, &["--init"]);
    server.init("2025-03-26");
    for key in ["op", "topic"] {
        let described = server.call("query", json!({"action":"describe", (key):"primer"}), false);
        assert_eq!(described["data"]["primer"], primer);
    }
    let listed = server.list_tools(json!("tools"), "2025-03-26");
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(
        tools[2]["inputSchema"]["properties"]["shading"]["anyOf"][0]["enum"],
        json!(["pbr", "toon", "matcap"])
    );
    assert_unique_alternatives(&listed);
    server.finish(0);
}

#[test]
fn mcp_describe_matches_cli_topics_and_resolves_module_aliases() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut server = mcp_stdio::Server::start(dir, &["--init"]);
    server.init("2025-03-26");

    let std = server.call("query", json!({"action":"describe", "op":"std"}), false);
    assert_eq!(std["data"], report(dir, &["describe", "std", "--json"]));
    let modules = std["data"]["modules"].as_array().unwrap();
    assert_eq!(modules.len(), 3);
    for (module, alias) in modules.iter().zip(["fasteners", "humanoid", "profiles"]) {
        let topic = format!("std/{alias}");
        assert_eq!(module["name"], topic);
        assert!(!module["exports"].as_array().unwrap().is_empty());
        let cli = report(dir, &["describe", &topic, "--json"]);
        assert_eq!(cli, json!({"modules": [module]}));
        for op in [topic.as_str(), alias] {
            let mcp = server.call("query", json!({"action":"describe", "op":op}), false);
            assert_eq!(mcp["data"], cli, "{op}");
        }
    }

    let formats = server.call("query", json!({"action":"describe", "op":"formats"}), false);
    assert_eq!(
        formats["data"],
        report(dir, &["describe", "formats", "--json"])
    );
    for direction in ["importers", "exporters"] {
        assert!(
            formats["data"][direction]
                .as_array()
                .unwrap()
                .iter()
                .any(|format| {
                    format["id"] == "usd"
                        && format["extensions"]
                            .as_array()
                            .unwrap()
                            .contains(&json!("usdz"))
                })
        );
    }
    server.finish(0);
}

#[test]
fn mcp_build_selects_an_openusd_clip_and_hashes_the_selection() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let out = dir.join("exports");
    fs::create_dir(&out).unwrap();
    let mut server = mcp_stdio::Server::start(&dir, &["--init", "--export-root", "exports"]);
    server.init("2025-03-26");
    let recipe = r#"bzi 1
body = box(10mm, 20mm, 30mm)
node { name: moving, source: body }
animation { clip: a_idle, target: moving, timestamps: [0s, 1s],
    values: { translation: [[0mm, 0mm, 0mm], [10mm, 0mm, 0mm]] } }
animation { clip: action_pose, target: moving, timestamps: [0s, 2s],
    values: { translation: [[0mm, 0mm, 0mm], [40mm, 0mm, 0mm]] } }
"#;
    server.call(
        "edit",
        json!({"request_id":"animated", "expected_head":"force_latest",
            "ops":[{"op":"replace_recipe", "recipe":recipe}]}),
        false,
    );

    let mut build = |clip, duration| {
        let receipt = server.call(
            "build",
            json!({
                "exports": [{"filename":"model.usdz", "clip":clip}],
                "materialize": {"output_dir":out, "overwrite":true},
            }),
            false,
        );
        let imported = baozi::Importer::default()
            .read_file(out.join("model.usdz"))
            .unwrap();
        let [animation] = imported.scene.animations.as_slice() else {
            panic!("expected one OpenUSD timeline");
        };
        assert_eq!(animation.duration, duration);
        receipt["build_key"].as_str().unwrap().to_owned()
    };
    let action_key = build("action_pose", 2.0);
    assert_eq!(build("action_pose", 2.0), action_key);
    build("1", 2.0);
    assert_ne!(build("a_idle", 1.0), action_key);

    let rejected = server.call(
        "build",
        json!({
            "exports": [{"filename":"model.glb", "clip":"action_pose"}],
            "materialize": {"output_dir":out},
        }),
        true,
    );
    assert_eq!(rejected["code"], "invalid_request");
    assert!(rejected["message"].as_str().unwrap().contains("OpenUSD"));
    assert!(!out.join("model.glb").exists());
    server.finish(0);
}

fn assert_unique_alternatives(schema: &Value) {
    match schema {
        Value::Object(fields) => {
            if let Some(alternatives) = fields.get("anyOf").and_then(Value::as_array) {
                for (index, option) in alternatives.iter().enumerate() {
                    assert!(!alternatives[..index].contains(option), "{alternatives:?}");
                }
            }
            fields.values().for_each(assert_unique_alternatives);
        }
        Value::Array(items) => items.iter().for_each(assert_unique_alternatives),
        _ => {}
    }
}

const MODEL: &str = "bzi 1\nbody = sphere(16mm)\nnode { source: body, name: housing }\n";

#[track_caller]
fn build_from_stdin(dir: &Path, source: &str, args: &[&str]) -> Value {
    let mut child = cli(dir)
        .args(["build", "-", "--json"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn build_help_and_stdin_support_bzi_and_json() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let help = run(dir, &["build", "--help"]);
    assert!(help.contains("bzi 1 defaults to +Z up"), "{help}");
    assert!(help.contains("JSON Recipe v1 defaults to +Y up"), "{help}");
    let json_recipe = r#"{"schema_version":1,"defs":{"body":{"op":"box","size":[0.03,0.02,0.01]}},"roots":[{"source":"body"}]}"#;
    for source in [MODEL, json_recipe] {
        let report = build_from_stdin(dir, source, &["--dry-run"]);
        assert_eq!(report["dry_run"], true);
        assert_eq!(report["planned_files"], json!([]));
        assert_eq!(report["written_files"], json!([]));
        assert!(report["counts"]["vertices"].as_u64().unwrap() > 0);
    }
    let planned = build_from_stdin(dir, MODEL, &["--dry-run", "-o", "out.glb"]);
    assert_eq!(planned["planned_files"], json!(["out.glb"]));
    assert!(!dir.join("out.glb").exists());
    let built = build_from_stdin(dir, MODEL, &["-o", "out.glb"]);
    assert_eq!(built["written_files"], json!(["out.glb"]));
    assert_eq!(&fs::read(dir.join("out.glb")).unwrap()[..4], b"glTF");
    let missing_output = cli(dir).args(["build", "-"]).output().unwrap();
    assert_eq!(missing_output.status.code(), Some(2));
}

#[test]
fn cli_shading_changes_pixels_for_render_and_build_in_every_panel() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("model.bzi"), MODEL).unwrap();
    let mut images = Vec::new();
    for shading in ["pbr", "toon", "matcap"] {
        let filename = format!("{shading}.png");
        let rendered = report(
            dir,
            &[
                "render",
                "model.bzi",
                &filename,
                "--shading",
                shading,
                "--size",
                "64",
                "--json",
            ],
        );
        assert_eq!(rendered["diagnostics"], json!([]));
        assert_eq!(rendered["outputs"][0]["mode"], "shaded");
        let png = png_pixels(fs::read(dir.join(filename)).unwrap());
        let preview = format!("build-{shading}.png");
        let built = report(
            dir,
            &[
                "build",
                "model.bzi",
                "--render",
                &preview,
                "--shading",
                shading,
                "--layout",
                "quad",
                "--size",
                "64",
                "--json",
            ],
        );
        assert_eq!(built["renders"][0]["mode"], "shaded");
        assert_eq!(built["renders"][0]["layout"], "quad");
        assert_eq!(built["renders"][0]["panels"].as_array().unwrap().len(), 4);
        assert_eq!(png, png_pixels(fs::read(dir.join(preview)).unwrap()));
        images.push(png);
    }
    for (i, image) in images.iter().enumerate() {
        assert!(images[..i].iter().all(|previous| previous != image));
    }
}

#[test]
fn lint_and_inspect_import_a_mesh_card_glb_without_baozi_extras() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("card.bzi"),
        concat!(
            "bzi 1\nbody = box(60mm, 38mm, 6mm)\nlet f = face_frame(body, top)\n",
            "marked = body | project_decal { on: f, at: [0mm, 0mm], width: 24mm, height: 8mm, ",
            "mode: mesh_card, resolution: 64, pattern: text { text: \"24V\" } }\n",
            "node { source: marked, name: enclosure, ground: true }\n",
        ),
    )
    .unwrap();
    run(dir, &["build", "card.bzi", "card.glb"]);
    let bytes = fs::read(dir.join("card.glb")).unwrap();
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut document: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let nodes = document["nodes"].as_array_mut().unwrap();
    let card = nodes
        .iter_mut()
        .find(|node| node["extras"]["baozi"]["roles"] == json!(["visual"]))
        .unwrap();
    assert_eq!(card["extras"]["baozi"]["v"], 1);
    let inspected = report(
        dir,
        &[
            "inspect",
            "card.glb",
            "--ignore-baozi-extras",
            "--scene",
            "0",
            "--json",
        ],
    );
    assert_eq!(inspected["counts"]["meshes"], 2);
    let linted = report(
        dir,
        &["lint", "card.glb", "--ignore-baozi-extras", "--json"],
    );
    assert_eq!(linted["passed"], true);

    // Give the same mesh an internal collider-only role to distinguish blind inspection.
    card["extras"]["baozi"]["roles"] = json!(["collider"]);
    let mut json_chunk = serde_json::to_vec(&document).unwrap();
    json_chunk.resize(json_chunk.len().next_multiple_of(4), b' ');
    let tail = &bytes[20 + json_len..];
    let mut rebuilt = bytes[..8].to_vec();
    rebuilt.extend(
        u32::try_from(20 + json_chunk.len() + tail.len())
            .unwrap()
            .to_le_bytes(),
    );
    rebuilt.extend(u32::try_from(json_chunk.len()).unwrap().to_le_bytes());
    rebuilt.extend(b"JSON");
    rebuilt.extend(json_chunk);
    rebuilt.extend(tail);
    fs::write(dir.join("roles.glb"), rebuilt).unwrap();
    let native = report(dir, &["inspect", "roles.glb", "--json"]);
    let blind = report(
        dir,
        &["inspect", "roles.glb", "--ignore-baozi-extras", "--json"],
    );
    assert!(
        blind["occurrences"].as_array().unwrap().len()
            > native["occurrences"].as_array().unwrap().len()
    );
}
