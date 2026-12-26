#[path = "../support/mcp_stdio.rs"]
#[allow(dead_code)]
mod mcp_stdio;

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::image_codec::decode_image_rgba8;
use baozi::scene::{Image, NormalMapHandedness, TextureRole};
use serde_json::{Value, json};

const MIMIC: &str = r#"bzi 1
link = box(0.125m, 0.125m, 0.25m)
node { name: base, source: link, rigid_body: { kind: static }, children: [
    node { name: driver, source: link, translate: [-0.5m, 0, 0],
        rigid_body: { kind: dynamic, mass: 1kg },
        joint: { name: lead, kind: prismatic, axis: [1, 0, 0],
            limits: { lower: -0.125m, upper: 0.125m } } },
    node { name: follower, source: link, translate: [0.5m, 0, 0],
        rigid_body: { kind: dynamic, mass: 1kg },
        joint: { name: coupled, kind: prismatic, axis: [1, 0, 0], qpos0: 0.0078125m,
            mimic: { joint: lead, multiplier: -1, offset: 0.0078125m } } }
] }
"#;

const BATCHES: &str = r#"bzi 1
first = box(250mm, 250mm, 250mm)
second = box(375mm, 250mm, 250mm)
third = box(500mm, 250mm, 250mm)
node { name: group, children: [
    node { source: first },
    node { source: second, translate: [500mm, 0, 0] },
    node { source: third, translate: [3m, 0, 0] }
] }
"#;

const CONTACTS: &str = r#"bzi 1
body = box(60mm, 38mm, 6mm)
let f = face_frame(body, top)
marked = body | project_decal { on: f, at: [0mm, 0mm], width: 24mm, height: 8mm,
    mode: mesh_card, resolution: 64, pattern: text { text: "24V" } }
node { source: marked, name: enclosure }
node { source: body, name: obstacle, translate: [200mm, 0, 0] }
"#;

const CORE_MIMIC_LOSS: &str = "usd.mimic_no_core_schema";

#[track_caller]
fn run(dir: &Path, args: &[&str], exit: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[track_caller]
fn no_mimic_loss(output: &Output) {
    for bytes in [&output.stdout, &output.stderr] {
        assert!(!String::from_utf8_lossy(bytes).contains(CORE_MIMIC_LOSS));
    }
}

#[test]
fn cli_selects_native_usd_mimic_schemas_and_strict_core_rejects_loss() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("arm.bzi"), MIMIC).unwrap();
    let core = run(
        dir,
        &["build", "arm.bzi", "core.usda", "--strict", "--json"],
        1,
    );
    assert!(String::from_utf8_lossy(&core.stdout).contains(CORE_MIMIC_LOSS));
    assert!(!dir.join("core.usda").exists());

    for (dialect, schema) in [
        ("newton", "NewtonMimicAPI"),
        ("physx", "PhysxMimicJointAPI"),
    ] {
        let layer = format!("{dialect}.usda");
        let package = format!("{dialect}.usdz");
        for filename in [&layer, &package] {
            no_mimic_loss(&run(
                dir,
                &[
                    "build",
                    "arm.bzi",
                    filename,
                    "--usd-physics-dialect",
                    dialect,
                    "--strict",
                ],
                0,
            ));
        }
        assert!(
            fs::read_to_string(dir.join(&layer))
                .unwrap()
                .contains(schema)
        );
        assert!(
            baozi::load_file(dir.join(&package))
                .unwrap()
                .scene
                .nodes
                .iter()
                .any(|node| {
                    node.joint
                        .as_ref()
                        .is_some_and(|joint| joint.mimic.is_some())
                })
        );
        let converted = format!("convert-{dialect}.usda");
        no_mimic_loss(&run(
            dir,
            &[
                "convert",
                &package,
                &converted,
                "--usd-physics-dialect",
                dialect,
                "--loss-policy",
                "strict",
            ],
            0,
        ));
        assert!(
            fs::read_to_string(dir.join(converted))
                .unwrap()
                .contains(schema)
        );
    }

    let mut server = mcp_stdio::Server::start(
        dir,
        &["--init", "--recipe", "arm.bzi", "--export-root", "."],
    );
    server.init("2025-03-26");
    let receipt = server.call(
        "build",
        json!({
            "lint": {"strict": true},
            "exports": [
                {"filename": "mcp-newton.usda", "usd_physics_dialect": "newton"},
                {"filename": "mcp-physx.usda", "usd_physics_dialect": "physx"}
            ],
            "materialize": {"output_dir": "exports"}
        }),
        false,
    );
    assert!(!receipt.to_string().contains(CORE_MIMIC_LOSS));
    for (filename, schema) in [
        ("mcp-newton.usda", "NewtonMimicAPI"),
        ("mcp-physx.usda", "PhysxMimicJointAPI"),
    ] {
        assert!(
            fs::read_to_string(dir.join("exports").join(filename))
                .unwrap()
                .contains(schema)
        );
    }
    server.finish(0);
}

#[track_caller]
fn assert_spatial_lightmap(dir: &Path, filename: &str) {
    let gltf: Value = serde_json::from_slice(&fs::read(dir.join(filename)).unwrap()).unwrap();
    let scene = baozi::load_file(dir.join(filename)).unwrap().scene;
    // The two nearby placements merge and the remote placement stays separate.
    assert_eq!(scene.mesh_instances.len(), 2);
    for mesh in gltf["meshes"].as_array().unwrap() {
        for primitive in mesh["primitives"].as_array().unwrap() {
            let position = primitive["attributes"]["POSITION"].as_u64().unwrap() as usize;
            let bounds = &gltf["accessors"][position];
            for axis in 0..3 {
                assert!(
                    bounds["max"][axis].as_f64().unwrap() - bounds["min"][axis].as_f64().unwrap()
                        <= 1.0
                );
            }
            assert!(primitive["attributes"]["TEXCOORD_1"].is_number());
        }
    }
    for draw in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        let uv = draw.texcoord(1).unwrap();
        for &uv in &uv.values.clone().into_vec2().unwrap() {
            assert!(uv.into_iter().all(|value| (0.0..=1.0).contains(&value)));
        }
    }
}

#[test]
fn build_convert_and_mcp_generate_lightmap_uvs_after_spatial_batching() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("layout.bzi"), BATCHES).unwrap();
    run(dir, &["build", "layout.bzi", "base.gltf"], 0);
    for (command, input, output) in [
        ("build", "layout.bzi", "build.gltf"),
        ("convert", "base.gltf", "convert.gltf"),
    ] {
        run(
            dir,
            &[
                command,
                input,
                output,
                "--lightmap-uv",
                "--max-batch-extent",
                "1.0",
            ],
            0,
        );
        assert_spatial_lightmap(dir, output);
    }
    run(
        dir,
        &[
            "convert",
            "base.gltf",
            "normalized.gltf",
            "--max-batch-extent",
            "1.0",
            "--normalize-extent",
            "30",
        ],
        0,
    );
    assert_eq!(
        baozi::load_file(dir.join("normalized.gltf"))
            .unwrap()
            .scene
            .mesh_instances
            .len(),
        3,
        "enlarged placements must respect the metric extent in the normalized output"
    );

    let mut server = mcp_stdio::Server::start(
        dir,
        &["--init", "--recipe", "layout.bzi", "--export-root", "."],
    );
    server.init("2025-03-26");
    let receipt = server.call(
        "build",
        json!({
            "delivery": {"lightmap_uv": true, "max_batch_extent": 1.0},
            "exports": [{"filename": "mcp.gltf"}],
            "materialize": {"output_dir": "exports"},
        }),
        false,
    );
    assert_eq!(receipt["data"]["exports"][0]["filename"], "mcp.gltf");
    assert_spatial_lightmap(&dir.join("exports"), "mcp.gltf");
    server.finish(0);
}

#[test]
fn cli_contact_roles_exclude_visual_overlays() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("overlays.bzi"), CONTACTS).unwrap();
    for (flags, bodies) in [
        (&["--check-contacts"][..], 2),
        (&["--contact-roles", "all"][..], 3),
        (&["--contact-roles", "collider"][..], 2),
    ] {
        let args = [&["lint", "overlays.bzi", "--json"][..], flags].concat();
        let report: Value = serde_json::from_slice(&run(dir, &args, 0).stdout).unwrap();
        assert_eq!(report["contacts"]["body_count"], bodies, "{report}");
    }
    let report: Value = serde_json::from_slice(
        &run(
            dir,
            &[
                "build",
                "overlays.bzi",
                "--dry-run",
                "--contact-roles",
                "collider",
                "--json",
            ],
            0,
        )
        .stdout,
    )
    .unwrap();
    assert_eq!(report["lint"]["contacts"]["body_count"], 2);

    let mut server = mcp_stdio::Server::start(dir, &["--init", "--recipe", "overlays.bzi"]);
    server.init("2025-03-26");
    for (role, bodies) in [
        ("All", 3),
        ("all", 3),
        ("CollisionOnly", 2),
        ("collision_only", 2),
        ("collider", 2),
    ] {
        let report = server.call(
            "build",
            json!({"lint": {"contact_config": {"enabled": true, "role_filter": role}}}),
            false,
        );
        assert_eq!(
            report["data"]["lint"]["contacts"]["body_count"], bodies,
            "{report}"
        );
    }
    server.finish(0);
}

fn pixels(image: &Image) -> Vec<u8> {
    decode_image_rgba8(image, Default::default(), &baozi::CancellationToken::new())
        .unwrap()
        .bytes
        .to_vec()
}

#[test]
fn normal_handedness_survives_delivery_and_round_trips_without_double_flipping() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut recipe = json!({
        "schema_version": 1,
        "defs": {"stock": {"op": "box", "size": [0.48, 0.2, 0.14]}},
        "materials": {"surface": {"normal_texture": {"texture": "normal"}}},
        "textures": {"normal": {"kind": "normal_map", "width": 8, "height": 8,
            "height_source": {"kind": "sine", "cycles": [1, 1]}}},
        "roots": [{"source": "stock", "material": "surface"}]
    });
    fs::write(dir.join("normal.json"), recipe.to_string()).unwrap();
    run(dir, &["build", "normal.json", "opengl.glb"], 0);
    run(
        dir,
        &[
            "build",
            "normal.json",
            "directx.glb",
            "--normal-handedness",
            "directx",
        ],
        0,
    );
    run(
        dir,
        &[
            "convert",
            "directx.glb",
            "same.glb",
            "--normal-handedness",
            "directx",
        ],
        0,
    );
    run(
        dir,
        &[
            "convert",
            "directx.glb",
            "restored.glb",
            "--normal-handedness",
            "opengl",
        ],
        0,
    );
    let normal = |name: &str| {
        let scene = baozi::load_file(dir.join(name)).unwrap().scene;
        let image = &scene.images[0];
        (image.normal_handedness, pixels(image))
    };
    let (convention, original) = normal("opengl.glb");
    assert_eq!(convention, NormalMapHandedness::OpenGl);
    let (convention, directx) = normal("directx.glb");
    assert_eq!(convention, NormalMapHandedness::DirectX);
    assert_eq!(normal("same.glb"), (convention, directx.clone()));
    assert_eq!(original.len(), directx.len());
    assert!(
        original
            .as_chunks::<4>()
            .0
            .iter()
            .zip(directx.as_chunks::<4>().0)
            .all(|(a, b)| [a[0], 255 - a[1], a[2], a[3]] == *b)
    );
    assert_eq!(
        normal("restored.glb"),
        (NormalMapHandedness::OpenGl, original)
    );

    recipe["defs"]["unwrapped"] = json!({
        "op": "auto_uv", "source": "stock", "resolution": 64, "gutter_px": 4
    });
    recipe["defs"]["painted"] = json!({
        "op": "paint_material", "source": "unwrapped", "selector": "all", "material": "surface"
    });
    recipe["defs"]["baked"] = json!({
        "op": "bake_surface_maps", "source": "painted", "resolution": 64,
        "micro_roughness_noise": {"amplitude": 0.1, "scale": 4, "octaves": 2,
            "persistence_bp": 500, "seed": 17}
    });
    recipe["defs"]["imported"] = json!({"op": "external_part", "logical_ref": "directx.glb"});
    recipe["roots"] = json!([
        {"source": "baked", "name": "baked"},
        {"source": "imported", "name": "imported", "transform": {"translate": [2, 0, 0]}}
    ]);
    fs::write(dir.join("mixed.json"), recipe.to_string()).unwrap();
    run(
        dir,
        &[
            "build",
            "mixed.json",
            "mixed.glb",
            "--normal-handedness",
            "directx",
        ],
        0,
    );
    let scene = baozi::load_file(dir.join("mixed.glb")).unwrap().scene;
    let normal_images = scene
        .materials
        .iter()
        .flat_map(|material| &material.bindings)
        .filter(|binding| binding.role == TextureRole::Normal)
        .map(|binding| scene[binding.texture].image)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(normal_images.len(), 2);
    for id in normal_images {
        let image = &scene[id];
        assert_eq!(image.normal_handedness, NormalMapHandedness::DirectX);
        assert_eq!(pixels(image), directx);
    }
}
