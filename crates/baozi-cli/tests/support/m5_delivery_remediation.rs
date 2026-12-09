use std::fs;

use serde_json::{Value, json};

use super::{apply_box, assets, block, exit, json_output, run, session, write_recipe};

#[test]
fn later_delivery_protects_captured_native_models_and_sidecars() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let (model, sidecar) = assets::triangle();
    let mut model: Value = serde_json::from_slice(&model).unwrap();
    // Keep the buffer URI equal to the sidecar an OBJ export will generate.
    model["buffers"][0]["uri"] = json!("mesh.mtl");
    model["materials"] = json!([{"name": "Surface"}]);
    model["meshes"][0]["primitives"][0]["material"] = json!(0);
    let model = serde_json::to_vec(&model).unwrap();
    for root in ["source", "candidate"] {
        fs::create_dir(dir.join(root)).unwrap();
        fs::write(dir.join(root).join("mesh.gltf"), &model).unwrap();
        fs::write(dir.join(root).join("mesh.mtl"), &sidecar).unwrap();
    }
    let mut recipe = assets::external_recipe();
    write_recipe(dir, "asset.bzi", &recipe);
    let applied = session(
        dir,
        &[
            "session",
            "apply",
            "asset.bzi",
            "--init",
            "--asset-root",
            "source",
            "--out",
            "retained.glb",
            "--no-strict",
        ],
        0,
    );
    for (out, flags) in [
        ("source/mesh.gltf", &[][..]),
        ("source/mesh.obj", &[]),
        ("source/mesh.obj", &["--dry-run"]),
    ] {
        let protected = session(
            dir,
            &[
                &["session", "build", "--out", out, "--overwrite"][..],
                flags,
            ]
            .concat(),
            1,
        );
        assert_eq!(protected["code"], "path_excluded", "{protected}");
    }
    assert!(!dir.join("source/mesh.obj").exists());

    recipe["roots"][0]["transform"] = json!({"translate": [0.25, 0, 0]});
    write_recipe(dir, "candidate.bzi", &recipe);
    session(
        dir,
        &[
            "session",
            "apply",
            "candidate.bzi",
            "--asset-root",
            "candidate",
        ],
        0,
    );

    let id = applied["artifacts"][0]["artifact_id"].as_str().unwrap();
    for out in ["source/mesh.gltf", "source/mesh.mtl"] {
        let protected = session(
            dir,
            &[
                "session",
                "materialize",
                "--artifact",
                id,
                "--out",
                out,
                "--overwrite",
            ],
            1,
        );
        assert_eq!(protected["code"], "path_excluded", "{protected}");
    }
    for out in ["source/mesh.gltf", "candidate/mesh.mtl"] {
        let protected = session(
            dir,
            &[
                "session",
                "diff",
                "--from",
                "1",
                "--to",
                "head",
                "--visual",
                "--visual-size",
                "64",
                "--visual-out",
                out,
                "--overwrite",
            ],
            1,
        );
        assert_eq!(protected["code"], "path_excluded", "{protected}");
    }
    for root in ["source", "candidate"] {
        assert_eq!(fs::read(dir.join(root).join("mesh.gltf")).unwrap(), model);
        assert_eq!(fs::read(dir.join(root).join("mesh.mtl")).unwrap(), sidecar);
    }
}

#[test]
fn dry_run_checks_existing_and_prospective_session_paths() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    write_recipe(dir, "box.bzi", &block());
    let protected = session(
        dir,
        &[
            "session",
            "apply",
            "box.bzi",
            "--init",
            "--out",
            "work/model.glb",
            "--dry-run",
        ],
        1,
    );
    assert_eq!(protected["code"], "path_excluded");
    assert!(!dir.join("work").exists());

    let protected = json_output(
        &run(
            dir,
            &[
                "session",
                "apply",
                "box.bzi",
                "--init",
                "--out",
                "box.obj",
                "--dry-run",
                "--no-strict",
                "--session",
                "box.mtl",
                "--json",
            ],
        ),
        1,
    );
    assert_eq!(protected["code"], "path_excluded", "{protected}");
    assert!(!dir.join("box.mtl").exists());
    assert!(!dir.join("box.obj").exists());

    apply_box(dir, &[]);
    let head = fs::read(dir.join("work/HEAD")).unwrap();
    let protected = session(
        dir,
        &[
            "session",
            "build",
            "--out",
            "work/model.glb",
            "--overwrite",
            "--dry-run",
        ],
        1,
    );
    assert_eq!(protected["code"], "path_excluded");
    assert!(!dir.join("work/model.glb").exists());
    assert_eq!(fs::read(dir.join("work/HEAD")).unwrap(), head);
}

#[test]
fn inspect_contacts_reports_audit_gates_and_keeps_the_definition() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let mut recipe = block();
    recipe["roots"] = json!([
        {"source": "block", "name": "a"},
        {"source": "block", "name": "b", "transform": {"translate": [0.8, 0.2, 0.1]}},
    ]);
    write_recipe(dir, "overlap.bzi", &recipe);
    session(dir, &["session", "apply", "overlap.bzi", "--init"], 0);

    let inspected = session(
        dir,
        &["session", "inspect", "--part", "block", "--contacts"],
        1,
    );
    assert_eq!(inspected["data"]["definition"]["op"], "box");
    assert_eq!(
        inspected["data"]["contacts"]["status_counts"]["intersecting"],
        1
    );
    assert!(
        inspected["gate_failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|failure| failure["code"] == "contact.intersecting")
    );

    let lint = session(dir, &["session", "lint", "--check-contacts"], 1);
    for field in [
        "gate_failures",
        "finding_set_complete",
        "delta_mode",
        "build_key",
        "audit_profile_key",
        "audited_recipe_rev",
    ] {
        assert_eq!(inspected[field], lint[field], "{field}");
    }
}

#[test]
fn build_samples_previews_and_audits_and_accepts_bake_clip() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let mut recipe = block();
    recipe["roots"] = json!([
        {"source": "block", "name": "body"},
        {"source": "block", "name": "mover", "transform": {"translate": [3, 0, 0]}},
    ]);
    recipe["animations"] = json!([
        {"clip": "idle", "target": "mover", "timestamps": [0, 1], "values": {"translation": [[3, 0, 0], [3, 0, 0]]}},
        {"clip": "slide", "target": "mover", "timestamps": [0, 1], "values": {"translation": [[3, 0, 0], [5, 0, 0]]}},
    ]);
    write_recipe(dir, "moving.bzi", &recipe);
    session(dir, &["session", "apply", "moving.bzi", "--init"], 0);

    let render = [
        "session", "build", "--view", "front", "--size", "64", "--render",
    ];
    let rest = session(dir, &[&render[..], &["rest.png"]].concat(), 0);
    let posed = session(
        dir,
        &[
            &render[..],
            &["posed.png", "--pose-at", "0.5", "--clip", "slide"],
        ]
        .concat(),
        0,
    );
    assert_ne!(
        rest["artifacts"][0]["sha256"],
        posed["artifacts"][0]["sha256"]
    );
    assert!(posed["data"]["lint"].is_null());

    let audited = session(
        dir,
        &[
            "session",
            "build",
            "--lint",
            "--contacts",
            "--pose-at",
            "0.5",
            "--clip",
            "slide",
        ],
        0,
    );
    let lint = &audited["data"]["lint"];
    assert_eq!(lint["bounds_max_meters"][0], 4.5);
    assert_eq!(lint["contacts"]["status_counts"]["disjoint"], 1);
    let contacts = session(dir, &["session", "build", "--check-contacts"], 0);
    assert_eq!(
        contacts["data"]["lint"]["contacts"]["status_counts"]["disjoint"],
        1
    );

    let baked = [
        "session",
        "build",
        "--out",
        "baked.glb",
        "--bake-at",
        "0.25",
        "--clip",
        "slide",
    ];
    session(dir, &baked, 0);
    session(dir, &[&baked[..], &["--pose-at", "0.5"]].concat(), 0);
    assert!(
        fs::read(dir.join("baked.glb"))
            .unwrap()
            .starts_with(b"glTF")
    );

    let rejected = session(dir, &["session", "build", "--fail-on", "warning"], 1);
    assert!(
        rejected["gate_failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|failure| failure["code"] == "bounds.ungrounded")
    );
    let default = session(dir, &["session", "build", "--fail-on", "error"], 0);
    let strict = session(dir, &["session", "build", "--strict"], 0);
    let lenient = session(dir, &["session", "build", "--no-strict"], 0);
    assert_eq!(default["audit_profile_key"], lenient["audit_profile_key"]);
    assert_ne!(strict["audit_profile_key"], lenient["audit_profile_key"]);
    for audited in [default, strict, lenient] {
        assert!(audited["data"]["lint"].is_object());
    }
}

#[test]
fn build_rejects_incompatible_pose_export_and_verification_flags() {
    let temporary = tempfile::tempdir().unwrap();
    for flags in [
        &["--render", "preview.png", "--bake-at", "0.5"][..],
        &["--clip", "slide"],
        &["--strict", "--no-strict"],
        &["--contact-tolerance", "0.001"],
        &[
            "--contacts",
            "--contact-tolerance",
            "0.01",
            "--near-gap",
            "0.005",
        ],
    ] {
        let output = run(
            temporary.path(),
            &[
                &["session", "build", "--session", "work", "--json"][..],
                flags,
            ]
            .concat(),
        );
        exit(&output, 2);
        assert!(output.stdout.is_empty());
    }
}
