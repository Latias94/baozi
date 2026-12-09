use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use baozi::CancellationToken;
use baozi::image_codec::decode_image_rgba8;
use baozi::scene::{Image, ImageData};
use serde_json::{Value, json};

const BOX: &str = "bzi 1\nstock = box(480mm, 200mm, 140mm)\nnode { source: stock, ground: true }\n";

fn cli(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_baozi"));
    command.current_dir(dir).args(args);
    command
}

#[track_caller]
fn run(dir: &Path, args: &[&str], exit_code: i32) -> Output {
    let output = cli(dir, args).output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(exit_code),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    output
}

#[track_caller]
fn report(dir: &Path, args: &[&str], exit_code: i32) -> Value {
    serde_json::from_slice(&run(dir, args, exit_code).stdout).unwrap()
}

#[track_caller]
fn finding<'a>(report: &'a Value, code: &str) -> &'a Value {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["code"] == code)
        .unwrap_or_else(|| panic!("missing {code} in {report}"))
}

#[track_caller]
fn assert_lint_passed(report: &Value) {
    assert_eq!(report["passed"], true, "{report}");
    assert_eq!(report["summary"]["errors"], 0, "{report}");
    assert_eq!(report["summary"]["warnings"], 0, "{report}");
}

#[test]
fn exported_3mf_passes_warning_threshold_without_vertex_normals() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("box.bzi"), BOX).unwrap();
    run(dir, &["build", "box.bzi", "--out", "box.3mf"], 0);
    let report = report(
        dir,
        &["lint", "box.3mf", "--fail-on", "warning", "--json"],
        0,
    );
    assert_lint_passed(&report);
    let normals = finding(&report, "geometry.missing_normals");
    assert_eq!(normals["severity"], "info");
    assert!(
        normals["message"]
            .as_str()
            .unwrap()
            .contains("triangle winding")
    );
}

#[test]
fn usd_round_trips_tangents_and_lint_distinguishes_missing_usd_and_obj_tangents() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let recipe = json!({
        "schema_version": 1,
        "defs": {"stock": {"op": "box", "size": [0.48, 0.2, 0.14]}},
        "materials": {"surface": {"normal_texture": {"texture": "normal"}}},
        "textures": {"normal": {"kind": "normal_map", "width": 8, "height": 8,
            "height_source": {"kind": "sine", "cycles": [1, 1]}}},
        "roots": [{"source": "stock", "material": "surface", "ground": true}]
    });
    fs::write(dir.join("box.json"), recipe.to_string()).unwrap();
    let missing_code = "geometry.missing_tangents_for_normal_map";
    for asset in ["box.usdz", "box.usda", "box.usdc"] {
        run(
            dir,
            &["build", "box.json", "--out", asset, "--overwrite"],
            0,
        );
        let report = report(dir, &["lint", asset, "--fail-on", "warning", "--json"], 0);
        assert_lint_passed(&report);
        let scene = baozi::load_file(dir.join(asset)).unwrap().scene;
        assert!(scene.meshes[0].primitives[0].tangents.is_some());
    }

    run(dir, &["build", "box.json", "--out", "box.gltf"], 0);
    let mut scene = baozi::load_file(dir.join("box.gltf")).unwrap().scene;
    for draw in scene
        .meshes
        .iter_mut()
        .flat_map(|mesh| &mut mesh.primitives)
    {
        draw.tangents = None;
    }
    for (asset, exit, severity) in [("missing.usda", 1, "warning"), ("missing.obj", 0, "info")] {
        baozi::export_file(dir.join(asset), &scene).unwrap();
        let report = report(
            dir,
            &["lint", asset, "--fail-on", "warning", "--json"],
            exit,
        );
        assert_eq!(finding(&report, missing_code)["severity"], severity);
    }

    let path = dir.join("box.gltf");
    let mut gltf: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for primitive in gltf["meshes"][0]["primitives"].as_array_mut().unwrap() {
        let attributes = primitive["attributes"].as_object_mut().unwrap();
        assert!(attributes.remove("NORMAL").is_some());
        assert!(attributes.remove("TANGENT").is_some());
    }
    fs::write(&path, gltf.to_string()).unwrap();
    let report = report(
        dir,
        &["lint", "box.gltf", "--fail-on", "warning", "--json"],
        1,
    );
    for code in [
        "geometry.missing_normals",
        "geometry.missing_tangents_for_normal_map",
    ] {
        assert_eq!(finding(&report, code)["severity"], "warning");
    }
}

#[test]
fn render_vlm_hud_shows_authored_xyz_in_a_z_up_recipe() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("box.bzi"),
        BOX.replacen("bzi 1\n", "bzi 1\noption up_axis = +Z\n", 1),
    )
    .unwrap();
    run(
        dir,
        &[
            "render",
            "box.bzi",
            "preview.png",
            "--layout",
            "single",
            "--view",
            "front",
            "--no-grid",
            "--no-overlay",
            "--vlm-hud",
            "--size",
            "320",
        ],
        0,
    );
    let image = Image::new(ImageData::Encoded {
        bytes: fs::read(dir.join("preview.png")).unwrap().into(),
        media_type: Some("image/png".into()),
        uri: None,
    });
    let image = decode_image_rgba8(&image, Default::default(), &CancellationToken::new()).unwrap();
    let pixels = image.bytes.as_chunks::<4>().0;
    let width = image.width as usize;
    let height = image.height as usize;
    let text = b"480X200X140 MM";
    let glyph = |byte| match byte {
        b'0' => [14, 17, 19, 21, 25, 17, 14],
        b'1' => [4, 12, 4, 4, 4, 4, 14],
        b'2' => [14, 17, 1, 2, 4, 8, 31],
        b'4' => [2, 6, 10, 18, 31, 2, 2],
        b'8' => [14, 17, 17, 14, 17, 17, 14],
        b'X' => [17, 17, 10, 4, 10, 17, 17],
        b'M' => [17, 27, 21, 21, 17, 17, 17],
        b' ' => [0; 7],
        _ => unreachable!(),
    };
    let glyphs: Vec<_> = text.iter().copied().map(glyph).collect();
    let found = (0..=height - 7).any(|y| {
        (0..=width - (6 * text.len() - 1)).any(|x| {
            glyphs.iter().enumerate().all(|(index, rows)| {
                rows.iter().enumerate().all(|(dy, row)| {
                    (0..5).all(|dx| {
                        let ink = [231, 238, 248, 255];
                        let pixel = pixels[(y + dy) * width + x + 6 * index + dx];
                        (pixel == ink) == (row & (16 >> dx) != 0)
                    })
                })
            })
        })
    });
    assert!(found, "missing 480X200X140 MM readout");
}

#[test]
fn focus_error_and_inspect_json_share_sorted_occurrence_labels() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("arm.bzi"),
        r#"bzi 1
link = box(40mm, 20mm, 10mm)
node { name: base_link, source: link, children: [
    node { name: link1, source: link, translate: [30mm, 0, 0], children: [
        node { name: link2, children: [
            node { name: m12_barrel, source: link, translate: [60mm, 0, 0] },
            node { name: cap, source: link, translate: [100mm, 0, 0] }
        ] }
    ] }
] }
"#,
    )
    .unwrap();
    run(dir, &["build", "arm.bzi", "--out", "arm.glb"], 0);
    let barrel = "base_link/link1/link2/m12_barrel";
    let inspected = report(dir, &["inspect", "arm.glb", "--json"], 0);
    assert_eq!(
        inspected["occurrences"],
        json!([
            "base_link",
            "base_link/link1",
            "base_link/link1/link2/cap",
            barrel
        ]),
    );
    let failed = run(
        dir,
        &[
            "render",
            "arm.glb",
            "arm.png",
            "--size",
            "96",
            "--focus-part",
            "nonexistent",
        ],
        1,
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(
        stderr.contains(&format!(
            "available parts: base_link, base_link/link1, base_link/link1/link2/cap, {barrel}"
        )),
        "{stderr}",
    );
    let focus = |query| {
        report(
            dir,
            &[
                "render",
                "arm.glb",
                "arm.png",
                "--size",
                "96",
                "--focus-part",
                query,
                "--json",
            ],
            0,
        )["outputs"][0]["coverage"]
            .clone()
    };
    let leaf = focus("m12_barrel");
    assert_eq!(leaf, focus(barrel));
    let group = focus("link2");
    assert_eq!(group, focus("base_link/link1/link2"));
    let x = |coverage: &Value| coverage["recenter_offset_world"][0].as_f64().unwrap();
    assert!((x(&group) - x(&leaf) - 0.02).abs() < 1e-6, "{group}");
}

#[test]
fn default_preview_memory_admits_1280_pixel_section_and_explicit_cap_applies() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("assembly.bzi"),
        "bzi 1\nball = sphere(40mm, 128, 64)\nfor i in 0..6 {\n    node { source: ball, translate: [85mm * i, 5mm, 0] }\n}\n",
    )
    .unwrap();
    let args = [
        "render",
        "assembly.bzi",
        "section.png",
        "--size",
        "1280",
        "--section-plane",
        "y=0",
        "--vlm-hud",
        "--json",
    ];
    let result = report(dir, &args, 0);
    let section = &result["outputs"][0];
    assert_eq!(section["width"], 1280);
    assert!(section["coverage"]["section_cap_pixels"].as_u64().unwrap() > 0);
    let rejected = run(dir, &[&args[..], &["--max-memory-mb", "64"]].concat(), 1);
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("preview memory_bytes budget exceeded")
    );
}

#[test]
fn recipe_build_and_render_apply_compile_budget_overrides() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("sphere.bzi"),
        "bzi 1\nshell = sphere(40mm, 128, 64)\nnode { source: shell, ground: true }\n",
    )
    .unwrap();
    fs::write(
        dir.join("work.bzi"),
        r#"bzi 1
stock = box(40mm, 20mm, 10mm)
for i in 0..128 {
    assert i >= 0 && i < 128 && i + 1 > 0 && i * 2 < 256 && i / 2 < 128 && i - 1 < 128
}
node { source: stock, ground: true }
"#,
    )
    .unwrap();
    for args in [
        &["build", "sphere.bzi", "--out", "sphere.glb", "--dry-run"][..],
        &[
            "render",
            "sphere.bzi",
            "sphere.png",
            "--quality",
            "draft",
            "--size",
            "64",
        ][..],
    ] {
        run(
            dir,
            &[
                args,
                &[
                    "--max-compile-memory-mb",
                    "512",
                    "--max-work-steps",
                    "500000000",
                ],
            ]
            .concat(),
            0,
        );
        let memory = run(dir, &[args, &["--max-compile-memory-mb", "1"]].concat(), 1);
        assert!(String::from_utf8_lossy(&memory.stderr).contains("memory bytes"));
        let mut work = args.to_vec();
        work[1] = "work.bzi";
        let capped = run(dir, &[&work[..], &["--max-work-steps", "4096"]].concat(), 1);
        assert!(
            String::from_utf8_lossy(&capped.stderr).contains("work steps: 4097 exceeds limit 4096")
        );
        run(
            dir,
            &[&work[..], &["--max-work-steps", "32768"]].concat(),
            0,
        );
        for limit in [
            ["--max-compile-memory-mb", "2049"],
            ["--max-work-steps", "2000000001"],
        ] {
            run(dir, &[args, &limit].concat(), 2);
        }
    }
}

#[test]
fn describe_resolves_more_bzi_topics_and_explains_build_thresholds() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for (alias, operation) in [
        ("cut_on", "face_feature"),
        ("boss_on", "face_feature"),
        ("face_frame", "face_feature"),
        ("polyline_3d", "sweep"),
        ("mesh_card", "project_decal"),
        ("top_fillet", "extrude"),
        ("bottom_fillet", "extrude"),
        ("mimic", "upsert_root"),
        ("virtual_inertia", "upsert_root"),
        ("disable_collision_with", "upsert_root"),
    ] {
        let describe = |op| report(dir, &["describe", op, "--json"], 0);
        assert_eq!(describe(alias), describe(operation), "{alias}");
    }
    let help = run(dir, &["build", "--help"], 0);
    let help = String::from_utf8_lossy(&help.stdout);
    for phrase in [
        "lint findings",
        "export format losses",
        "option up_axis = +Z",
        "Maximum estimated recipe compilation memory in MiB [default: 512]",
    ] {
        assert!(help.contains(phrase), "missing {phrase} in {help}");
    }
}

#[test]
fn describe_standard_modules_lists_embedded_exports() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let std = report(dir, &["describe", "std", "--json"], 0);
    let modules = std["modules"].as_array().unwrap();
    assert_eq!(modules.len(), 3);
    let describe = |topic: &str| report(dir, &["describe", topic, "--json"], 0);
    for ((name, alias), module) in [
        ("fasteners", "iso"),
        ("humanoid", "h"),
        ("profiles", "prof"),
    ]
    .into_iter()
    .zip(modules)
    {
        let path = format!("std/{name}");
        assert_eq!(describe(name), json!({ "modules": [module] }));
        assert_eq!(describe(name), describe(&path));
        assert_eq!(module["name"], path);
        assert_eq!(module["import"], format!("use \"{path}\" as {alias}"));
    }
    let text = run(dir, &["describe", "std"], 0);
    let text = std::str::from_utf8(&text.stdout).unwrap();
    for module in modules {
        assert!(
            text.lines()
                .any(|line| line == module["name"].as_str().unwrap())
        );
        for export in module["exports"].as_array().unwrap() {
            let card: String = export
                .as_str()
                .unwrap()
                .lines()
                .map(|line| format!("  {line}\n"))
                .collect();
            assert!(text.contains(&card));
        }
    }
    for signature in [
        "fn bolt_clearance(m: float) -> length",
        "part counterbore_cutter(m: float, through_depth: length, head_extra: length, radial_clearance: length = 0.3mm) -> shape",
        "fn iso9409_flange(pcd: length, bolt_r: length, count: uint, outer_r: length, pilot_r: length) -> profile",
        "fn ellipse(rx: length, ry: length, segments: uint) -> profile",
        "fn mounting_tab(w: length, h: length, hole_r: length) -> profile",
    ] {
        assert!(text.contains(signature), "{text}");
    }
    let humanoid = modules[1]["exports"].as_array().unwrap();
    assert!(humanoid[0].as_str().unwrap().contains("foot_len: length"));
    for callable in [
        "fn proportions(",
        "part rig_joints(",
        "part stylized_body(",
        "part hand_hull(",
        "part stylized_head(",
        "part anime_eye_sketch(",
        "part face_blush_sketch(",
    ] {
        assert!(
            humanoid
                .iter()
                .any(|export| export.as_str().unwrap().starts_with(callable)),
            "missing {callable}"
        );
    }
}

#[test]
fn closed_stdout_pipe_is_a_quiet_success_for_describe() {
    let temp = tempfile::tempdir().unwrap();
    for args in [
        &["describe", "face_feature"][..],
        &["describe", "face_feature", "--json"][..],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = cli(temp.path(), args)
            .stdout(Stdio::from(writer))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}
