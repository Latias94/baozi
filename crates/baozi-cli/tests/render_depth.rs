#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Command};

use baozi::image_codec::decode_image_rgba8;
use baozi::scene::{Image, ImageData};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;

const RECIPE: &str = "bzi 1\nbody = box(40mm, 25mm, 30mm)\nroot { source: body, name: body }\n";

#[track_caller]
fn run(dir: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[track_caller]
fn assert_depth_png(png: Vec<u8>) {
    let image = Image::new(ImageData::Encoded {
        bytes: png.into(),
        media_type: Some("image/png".into()),
        uri: None,
    });
    let image = decode_image_rgba8(&image, Default::default(), &Default::default()).unwrap();
    assert_eq!((image.width, image.height), (161, 161));
    let pixels = image.bytes.as_chunks::<4>().0;
    assert_eq!(pixels[0], [0, 0, 0, 255]);
    assert!(pixels.iter().any(|p| (40..255).contains(&p[0])));
    assert!(
        pixels
            .iter()
            .all(|p| { (p[0] == 0 || p[0] >= 40) && p[0] == p[1] && p[0] == p[2] && p[3] == 255 })
    );
}

#[test]
fn mixed_render_keeps_clay_decorations_and_matches_standalone_depth() {
    let temp = tempfile::tempdir().unwrap();
    let dir = &temp.path().canonicalize().unwrap();
    fs::write(dir.join("box.bzi"), RECIPE).unwrap();
    run(dir, &["build", "box.bzi", "box.glb"]);
    let run_mode = |filename, modes| {
        run(
            dir,
            &[
                "render",
                "box.glb",
                filename,
                "--mode",
                modes,
                "--size",
                "161",
                "--vlm-hud",
                "--ssao",
            ],
        )
    };
    let depth = run_mode("depth.png", "depth");
    assert_eq!(depth["outputs"][0]["mode"], "depth");
    run_mode("clay.png", "clay");
    let mixed = run_mode("mixed.png", "clay,depth");
    assert_eq!(mixed["outputs"][0]["mode"], "clay");
    assert_eq!(mixed["outputs"][1]["mode"], "depth");
    let read = |name: &str| fs::read(dir.join(name)).unwrap();
    assert_eq!(read("clay.png"), read("mixed-clay.png"));
    assert_eq!(read("depth.png"), read("mixed-depth.png"));
    assert_depth_png(read("mixed-depth.png"));
    run(
        dir,
        &[
            "render",
            "box.glb",
            "bare-clay.png",
            "--mode",
            "clay",
            "--size",
            "161",
            "--no-grid",
            "--no-overlay",
        ],
    );
    assert_ne!(read("clay.png"), read("bare-clay.png"));
}

#[test]
fn build_session_and_mcp_produce_matching_depth_pngs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = &temp.path().canonicalize().unwrap();
    fs::write(dir.join("box.bzi"), RECIPE).unwrap();
    let built = run(
        dir,
        &[
            "build",
            "box.bzi",
            "--render",
            "build.png",
            "--mode",
            "depth",
            "--size",
            "161",
        ],
    );
    assert_eq!(built["renders"][0]["mode"], "depth");
    let expected = fs::read(dir.join("build.png")).unwrap();
    assert_depth_png(expected.clone());

    let applied = run(
        dir,
        &[
            "session",
            "apply",
            "box.bzi",
            "--session",
            "work",
            "--init",
            "--render",
            "apply.png",
            "--mode",
            "depth",
            "--size",
            "161",
        ],
    );
    assert_eq!(applied["committed"], true);
    assert_eq!(fs::read(dir.join("apply.png")).unwrap(), expected);
    run(
        dir,
        &[
            "session",
            "build",
            "--session",
            "work",
            "--render",
            "session.png",
            "--mode",
            "clay,depth",
            "--size",
            "161",
        ],
    );
    assert!(dir.join("session-clay.png").is_file());
    assert_eq!(fs::read(dir.join("session-depth.png")).unwrap(), expected);

    let mut server = mcp_stdio::Server::start(dir, &[]);
    let version = "2025-03-26";
    server.init(version);
    let catalog = server.list_tools(json!("tools"), version);
    let query = catalog["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "query")
        .unwrap();
    assert!(
        query["inputSchema"]["properties"]["mode"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("depth"))
    );
    let response = server.request(
        json!("depth"),
        "tools/call",
        json!({"name":"query", "arguments":{"action":"render", "mode":"depth", "size":161, "vlm_hud":true, "ssao":true}}),
    );
    let receipt = mcp_stdio::tool_result(&response, false);
    assert_eq!(receipt["data"]["mode"], "depth");
    assert_eq!(receipt["committed"], false);
    let image = &response["result"]["content"][1];
    assert_eq!(image["mimeType"], "image/png");
    assert_eq!(
        STANDARD.decode(image["data"].as_str().unwrap()).unwrap(),
        expected
    );
    server.finish(0);
}
