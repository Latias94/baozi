#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::export::formats::gltf::GltfImageLayout;
use baozi::image_codec::ImageContainerFormat::{Jpeg, Png, WebP};
use baozi::image_codec::{
    DecodeLimits, TextureTranscoder, decode_image_rgba8, encode_rgba8_png, inspect_image_data,
};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, Image, ImageData, LogicalMesh, Material, MaterialVariant, Node, Primitive,
    SheenFactors, TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole,
    TopologyKind,
};
use baozi::{CancellationToken, Exporter, Importer, Pipeline, Scene, SceneSpace};
use serde_json::{Value, json};

const OPENGL_NORMAL: [u8; 4] = [101, 61, 221, 255];
const DIRECTX_NORMAL: [u8; 4] = [101, 194, 221, 255];

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn report(dir: &Path, args: &[&str], status: i32) -> Value {
    let output = run(dir, args);
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn convert(dir: &Path, input: &str, output: &str, flags: &[&str]) -> Value {
    let mut args = vec!["convert", input, output, "--json"];
    args.extend_from_slice(flags);
    report(dir, &args, 0)
}

fn render(dir: &Path, input: &str, output: &str, flags: &[&str]) -> Value {
    let args = [&["render", input, output, "--json"][..], flags].concat();
    report(dir, &args, 0)
}

fn finding<'a>(report: &'a Value, code: &str) -> &'a Value {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["code"] == code)
        .unwrap_or_else(|| panic!("missing {code} in {}", report["findings"]))
}

fn cube(size: f32, offset: [f32; 3], inverted: bool) -> Scene {
    let corners = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    let positions =
        corners.map(|point| std::array::from_fn(|axis| offset[axis] + point[axis] * size));
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.to_vec().into());
    let mut triangles = [
        [0, 3, 2],
        [0, 2, 1],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    if inverted {
        triangles.iter_mut().for_each(|face| face.swap(1, 2));
    }
    primitive.indices = Some(triangles.into_iter().flatten().collect());
    let uvs = corners.map(|[x, y, z]| [0.5 * x + 0.25 * z, 0.5 * y + 0.25 * z]);
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uvs.to_vec()),
    ));
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let root = scene.add_root_node(Node::new());
    scene.add_mesh_instance(root, mesh).unwrap();
    scene
}

fn write_scene(dir: &Path, name: &str, scene: &Scene) {
    let exported = Exporter::default()
        .export_to_file(dir.join(name), scene)
        .unwrap();
    assert!(exported.diagnostics.is_empty(), "{exported:?}");
}

fn add_map(scene: &mut Scene, material: &mut Material, role: TextureRole, image: Image) {
    let image = scene.add_image(image);
    let texture = scene.add_texture(Texture::new(image));
    material.bindings.push(TextureBinding::new(role, texture));
}

fn assign_material(scene: &mut Scene, material: Material) {
    let material = scene.add_material(material);
    scene.meshes[0].primitives[0].material = Some(material);
}

fn png(width: u32, height: u32, pixel: [u8; 4]) -> Image {
    let rgba = pixel.repeat((width * height) as usize);
    encoded(encode_rgba8_png(width, height, &rgba).unwrap(), "image/png")
}

fn encoded(bytes: Vec<u8>, media_type: &str) -> Image {
    Image::new(ImageData::Encoded {
        bytes: bytes.into(),
        media_type: Some(media_type.to_owned()),
        uri: None,
    })
}

#[test]
fn lint_json_detects_ungrounded_inverted_and_texture_issues() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut clean = cube(1.0, [0.0; 3], false);
    Pipeline::realtime_fast().run(&mut clean).unwrap();
    write_scene(dir, "clean.glb", &clean);
    let clean = report(dir, &["lint", "clean.glb", "--json"], 0);
    assert_eq!(clean["passed"], true);
    assert_eq!(
        clean["summary"],
        json!({"errors": 0, "warnings": 0, "infos": 0}),
        "{clean}"
    );
    assert_eq!(clean["metrics"]["is_watertight"], true);

    let mut scene = cube(1.0, [0.0, 2.0, 0.0], true);
    let mut material = Material::default();
    for (role, image) in [
        (TextureRole::BaseColor, png(3, 5, [80, 90, 100, 255])),
        (TextureRole::Emissive, png(2, 2, [1, 2, 3, 255])),
    ] {
        add_map(&mut scene, &mut material, role, image);
    }
    assign_material(&mut scene, material);
    let exported = Exporter::default()
        .with_option(GltfImageLayout::SeparateFiles)
        .export_to_file(dir.join("issues.gltf"), &scene)
        .unwrap();
    assert!(exported.diagnostics.is_empty(), "{exported:?}");
    let gltf: Value = serde_json::from_slice(&fs::read(dir.join("issues.gltf")).unwrap()).unwrap();
    fs::remove_file(dir.join(gltf["images"][1]["uri"].as_str().unwrap())).unwrap();

    let args = [
        "lint",
        "issues.gltf",
        "--target=web",
        "--max-texture-size=4",
        "--json",
    ];
    let issues = report(dir, &args, 0);
    assert_eq!(issues["target"], "web");
    assert_eq!(issues["fail_on"], "error");
    assert_eq!(issues["passed"], true);
    assert_eq!(issues["metrics"]["min_up_meters"], 2.0);
    assert_eq!(issues["metrics"]["signed_volume"], -1.0);
    for code in [
        "bounds.ungrounded",
        "quality.negative_signed_volume",
        "image.external_uri",
        "image.non_power_of_two",
        "image.oversized_dimension",
    ] {
        let row = finding(&issues, code);
        assert_eq!(row["severity"], "warning");
        assert!(!row["hint"].as_str().unwrap().is_empty(), "{row}");
    }
    assert_eq!(finding(&issues, "missing-image")["severity"], "warning");
    assert_eq!(issues["images"][0]["width"], 3);
    assert_eq!(issues["images"][0]["height"], 5);
    assert_eq!(issues["images"][0]["format"], "png");
    assert_eq!(issues["images"][1]["is_external_uri"], true);
    assert_eq!(issues["images"][1]["encoded_bytes"], 0);

    let strict_threshold = [args.as_slice(), &["--fail-on", "warning"]].concat();
    let failed = report(dir, &strict_threshold, 1);
    assert_eq!(failed["passed"], false);
    assert_eq!(failed["summary"], issues["summary"]);
    assert_eq!(failed["findings"], issues["findings"]);
    let strict = run(dir, &[args.as_slice(), &["--strict"]].concat());
    assert_eq!(strict.status.code(), Some(1));
    assert!(strict.stdout.is_empty(), "{strict:?}");
    assert!(!strict.stderr.is_empty(), "{strict:?}");
}

#[test]
fn lint_for_export_usdz_reports_specific_material_losses() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut scene = cube(1.0, [0.0; 3], false);
    let mut material = Material::default();
    material.sheen = Some(SheenFactors {
        color: [0.4, 0.3, 0.2],
        roughness: 0.5,
    });
    material.double_sided = true;
    assign_material(&mut scene, material.clone());
    // Exporter defaults cap diagnostics at 1024. Each material produces its own messages.
    for index in 1..1026 {
        let material = scene.add_material(material.clone());
        let variant = scene.add_material_variant(MaterialVariant::new(format!("Sheen {index}")));
        scene.meshes[0].primitives[0]
            .material_variants
            .push((variant, material));
    }
    write_scene(dir, "sheen.glb", &scene);

    let args = "lint sheen.glb --for-export=usdz --json --fail-on=warning";
    let report = report(dir, &args.split_ascii_whitespace().collect::<Vec<_>>(), 1);
    let simulation = &report["export_simulation"];
    let diagnostics = simulation["diagnostics"].as_array().unwrap();
    assert_eq!(simulation["format"], "usdz");
    assert!(simulation["output_bytes"].as_u64().unwrap() > 0);
    assert_eq!(simulation["sidecar_count"], 0);
    assert_eq!(simulation["total_diagnostics"], diagnostics.len());
    assert_eq!(simulation["unexpected_loss_count"], diagnostics.len());
    let mut sheen = diagnostics
        .iter()
        .filter(|row| row["code"] == "usd.material_factors");
    assert_eq!(sheen.clone().count(), 1026);
    let last = sheen.next_back().unwrap();
    assert_eq!(last["expected"], false);
    let last_message = last["message"].as_str().unwrap();
    assert!(last_message.contains("sheen"));
    assert!(
        diagnostics
            .iter()
            .any(|row| row["code"] == "usd.material_double_sided")
    );
    let unexpected: Vec<_> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["code"] == "export.unexpected_loss")
        .collect();
    assert_eq!(unexpected.len(), diagnostics.len());
    assert!(unexpected.iter().all(|row| row["severity"] == "warning"));
    assert!(unexpected.iter().any(|row| {
        let message = row["message"].as_str().unwrap();
        message.contains("usd.material_factors") && message.contains(last_message)
    }));
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[test]
fn lint_separates_expected_stl_losses_from_lost_geometry() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut scene = cube(1.0, [0.0; 3], false);
    assign_material(&mut scene, Material::default());
    scene.meshes[0].primitives.push(Primitive::new(
        TopologyKind::Points,
        vec![[0.5_f32; 3]].into(),
    ));
    write_scene(dir, "mixed.glb", &scene);

    let report = report(
        dir,
        &["lint", "mixed.glb", "--for-export", "stl", "--json"],
        0,
    );
    let diagnostics = report["export_simulation"]["diagnostics"]
        .as_array()
        .unwrap();
    for (code, expected) in [("stl.materials", true), ("stl.topology", false)] {
        assert_eq!(
            diagnostics.iter().find(|row| row["code"] == code).unwrap()["expected"],
            expected
        );
    }
    assert_eq!(finding(&report, "export.expected_loss")["severity"], "info");
    assert_eq!(
        finding(&report, "export.unexpected_loss")["severity"],
        "warning"
    );
}

#[test]
fn lint_reports_a_fatal_export_simulation_in_json() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("wide.ply"), b"ply\nformat ascii 1.0\nelement vertex 3\n\
        property double x\nproperty double y\nproperty double z\nelement face 1\n\
        property list uchar int vertex_indices\nend_header\n1e40 0 0\n2e40 0 0\n1e40 1 0\n3 0 1 2\n").unwrap();
    let failed = report(dir, &["lint", "wide.ply", "--for-export=stl", "--json"], 1);
    assert_eq!(failed["passed"], false);
    assert_eq!(failed["summary"]["errors"], 1);
    let error = finding(&failed, "export.simulation_failed");
    assert_eq!(error["severity"], "error");
    let simulation = &failed["export_simulation"];
    assert_eq!(simulation["output_bytes"], 0);
    assert_eq!(simulation["unexpected_loss_count"], 1);
    assert_eq!(simulation["diagnostics"][0]["code"], "export.invalid_data");
    assert_eq!(simulation["diagnostics"][0]["expected"], false);

    let quiet = run(dir, &["lint", "wide.ply", "--for-export=stl", "--quiet"]);
    assert_eq!(quiet.status.code(), Some(1));
    assert!(quiet.stdout.is_empty());
    assert!(String::from_utf8_lossy(&quiet.stderr).contains("export.invalid_data"));
}

#[test]
fn lint_pose_at_evaluates_animated_bounds() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut scene = cube(1.0, [0.0; 3], false);
    let root = scene.mesh_instances_iter().next().unwrap().1.node;
    for end in [[2.0, 4.0, 0.0], [0.0, 8.0, 0.0]] {
        scene.add_animation(AnimationClip::new(
            1.0,
            vec![AnimationChannel::new(
                AnimationTarget::NodeTranslation(root),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[0.0; 3], end]),
            )],
        ));
    }
    write_scene(dir, "motion.glb", &scene);
    let rest = report(dir, &["lint", "motion.glb", "--json"], 0);
    assert!(rest.get("pose_at").is_none());
    assert_eq!(rest["metrics"]["bounds_min_meters"], json!([0.0, 0.0, 0.0]));
    for (time, clip, bounds) in [
        ("0.5", None, [1.0, 2.0, 0.0]),
        ("0.5", Some("--clip=1"), [0.0, 4.0, 0.0]),
        ("-1", Some("--clip=0"), [0.0; 3]),
    ] {
        let mut args = vec!["lint", "motion.glb", "--pose-at", time, "--json"];
        args.extend(clip);
        let pose = report(dir, &args, 0);
        assert_eq!(pose["pose_at"], time.parse::<f64>().unwrap());
        assert_eq!(pose["metrics"]["bounds_min_meters"], json!(bounds));
        assert_eq!(pose["metrics"]["min_up_meters"], bounds[1]);
    }
    let flags = ["--pose-at=0.5", "--clip=1", "--view=bottom", "--size=96"];
    let rendered = render(dir, "motion.glb", "pose.png", &flags);
    assert_eq!(rendered["pose_at"], 0.5);
    assert_eq!(rendered["outputs"][0]["panels"][0]["view"], "bottom");
    let coverage = &rendered["outputs"][0]["coverage"];
    assert_eq!(coverage["bounds_min"], json!([0.0, 4.0, 0.0]));
}

#[test]
fn render_quad_multi_mode_and_coverage_json() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "in.glb", &cube(1.0, [0.0; 3], false));
    let flags = ["--layout", "quad", "--mode", "clay,normals"];
    let rendered = render(dir, "in.glb", "preview.png", &flags);
    let outputs = rendered["outputs"].as_array().unwrap();
    assert_eq!(outputs.len(), 2);
    assert!(!dir.join("preview.png").exists());
    for (row, mode) in outputs.iter().zip(["clay", "normals"]) {
        let path = format!("preview-{mode}.png");
        let bytes = fs::read(dir.join(&path)).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        for dimension in [&bytes[16..20], &bytes[20..24]] {
            assert_eq!(dimension, 1024_u32.to_be_bytes());
        }
        assert_eq!(row["mode"], mode);
        assert_eq!(row["path"], path);
        assert_eq!(row["width"], 1024);
        assert_eq!(row["height"], 1024);
        assert_eq!(row["bytes"], bytes.len());
        assert_eq!(row["layout"], "quad");
        let coverage = &row["coverage"];
        assert_eq!(coverage["is_empty_scene"], false);
        assert_eq!(coverage["rendered_triangles"], 12);
        assert_eq!(coverage["rendered_instances"], 1);
        assert_eq!(coverage["total_pixel_count"], 1024 * 1024);
        let panels = row["panels"].as_array().unwrap();
        assert_eq!(panels.len(), 4);
        let mut covered = 0;
        for (panel, view) in panels.iter().zip(["front", "right", "top", "iso"]) {
            assert_eq!(panel["view"], view);
            let pixels = panel["covered_pixels"].as_u64().unwrap();
            assert!(pixels > 0);
            covered += pixels;
        }
        assert_eq!(coverage["covered_pixel_count"], covered);
    }
    assert_ne!(
        fs::read(dir.join("preview-clay.png")).unwrap(),
        fs::read(dir.join("preview-normals.png")).unwrap()
    );
}

#[test]
fn render_point_only_ply_and_budget_limit() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("points.ply"), b"ply\nformat ascii 1.0\nelement vertex 2\nproperty float x\nproperty float y\nproperty float z\nend_header\n0 0 0\n1 0 1\n").unwrap();
    let rendered = render(dir, "points.ply", "points.png", &["--view", "top"]);
    let out = &rendered["outputs"][0];
    assert_eq!(out["path"], "points.png");
    assert_eq!(out["layout"], "single");
    assert_eq!(out["width"], 512);
    assert_eq!(out["coverage"]["unrendered_points"], 2);
    assert_eq!(out["coverage"]["rendered_triangles"], 0);
    assert_eq!(out["coverage"]["is_empty_scene"], false);
    let text = run(dir, &["render", "points.ply", "small.png", "--size", "32"]);
    assert!(text.status.success(), "{text:?}");
    assert!(String::from_utf8_lossy(&text.stdout).contains("2 points"));

    write_scene(dir, "in.glb", &cube(1.0, [0.0; 3], false));
    let args = [
        "render",
        "in.glb",
        "limited.png",
        "--max-triangles=1",
        "--json",
    ];
    let failed = run(dir, &args);
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&failed.stderr).contains("triangles budget exceeded"),
        "{failed:?}"
    );
    assert!(failed.stdout.is_empty() && !dir.join("limited.png").exists());
}

#[test]
fn render_output_paths_deduplicate_modes_and_reject_invalid_flags() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "in.glb", &cube(1.0, [0.0; 3], false));
    fs::create_dir(dir.join("existing")).unwrap();
    let flags = [
        "--layout=single",
        "--mode=wireframe,meshlets,wireframe",
        "--size=32",
        "--no-grid",
        "--no-overlay",
        "--no-backface-highlight",
    ];
    for (path, prefix, extension) in [
        ("existing", "existing/", "png"),
        ("folder/Preview.PNG", "folder/Preview-", "PNG"),
        ("prefix", "prefix-", "png"),
    ] {
        let rendered = render(dir, "in.glb", path, &flags);
        let outputs = rendered["outputs"].as_array().unwrap();
        assert_eq!(outputs.len(), 2);
        for (row, mode) in outputs.iter().zip(["wireframe", "meshlets"]) {
            let path = format!("{prefix}{mode}.{extension}");
            assert!(dir.join(&path).is_file());
            assert_eq!(Path::new(row["path"].as_str().unwrap()), Path::new(&path));
            assert_eq!(row["panels"][0]["view"], "iso");
        }
    }
    for flags in [
        &["--layout", "quad", "--view", "front"][..],
        &["--mode", ""],
        &["--size", "2049"],
        &["--pose-at", "inf"],
        &["--clip", "0"],
    ] {
        let args = [&["render", "in.glb", "invalid.png"][..], flags].concat();
        let failed = run(dir, &args);
        assert_eq!(failed.status.code(), Some(2), "{args:?}: {failed:?}");
        assert!(failed.stdout.is_empty());
        assert!(!dir.join("invalid.png").exists());
    }
}

fn textured_cube() -> Scene {
    let mut scene = cube(2.0, [0.0, 2.0, 0.0], false);
    let mut material = Material::default();
    for (role, pixel) in [
        (TextureRole::Occlusion, [51, 0, 0, 255]),
        (TextureRole::MetallicRoughness, [0, 93, 173, 255]),
        (TextureRole::Normal, OPENGL_NORMAL),
    ] {
        add_map(&mut scene, &mut material, role, png(2, 2, pixel));
    }
    assign_material(&mut scene, material);
    scene
}

fn read_scene(dir: &Path, name: &str) -> Scene {
    Importer::default().read_file(dir.join(name)).unwrap().scene
}

fn texture_image(scene: &Scene, role: TextureRole) -> &Image {
    let material = scene.meshes[0].primitives[0].material.unwrap();
    let texture = scene[material].binding(role).unwrap().texture;
    &scene[scene[texture].image]
}

fn texture_pixel(scene: &Scene, role: TextureRole) -> [u8; 4] {
    let image = texture_image(scene, role);
    let decoded =
        decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
    decoded.bytes[..4].try_into().unwrap()
}

fn assert_orm(scene: &Scene) {
    let mr = texture_image(scene, TextureRole::MetallicRoughness);
    let ao = texture_image(scene, TextureRole::Occlusion);
    assert!(std::ptr::eq(mr, ao));
    assert_eq!(
        texture_pixel(scene, TextureRole::MetallicRoughness),
        [51, 93, 173, 255]
    );
}

#[test]
fn convert_target_presets_pack_orm_for_godot_and_bevy() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "material.glb", &textured_cube());
    for target in ["godot", "bevy"] {
        let name = format!("{target}.glb");
        let converted = convert(dir, "material.glb", &name, &["--target", target]);
        assert_eq!(converted["target"], target);
        assert_eq!(converted["output_space"], json!(SceneSpace::GLTF));
        let document = glb_document(&dir.join(&name));
        assert_eq!(document["images"].as_array().unwrap().len(), 2);
        assert_eq!(document["textures"].as_array().unwrap().len(), 2);
        let output = read_scene(dir, &name);
        assert_orm(&output);
        assert_eq!(texture_pixel(&output, TextureRole::Normal), OPENGL_NORMAL);
        assert!(output.meshes[0].primitives[0].tangents.is_some());
        assert!(output.meshes[0].primitives[0].normals.is_some());
        let strict = report(dir, &["validate", &name, "--strict", "--json"], 0);
        assert_eq!(strict["valid"], true);
    }
}

#[test]
fn convert_unreal_and_unity_target_profiles_follow_the_output_format() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "material.glb", &textured_cube());
    for (target, space, packed, normal) in [
        (
            "unreal",
            SceneSpace::UNREAL,
            [51, 93, 173, 255],
            DIRECTX_NORMAL,
        ),
        ("unity", SceneSpace::UNITY, [173, 0, 0, 162], OPENGL_NORMAL),
    ] {
        let name = format!("{target}.obj");
        let converted = convert(dir, "material.glb", &name, &["--target", target]);
        assert_eq!(converted["output_space"], json!(space));
        let scene = read_scene(dir, &name);
        assert_eq!(texture_pixel(&scene, TextureRole::Metallic), packed);
        assert_eq!(texture_pixel(&scene, TextureRole::Normal), normal);
        let (min, max) = scene.compute_bounds_f64().unwrap();
        let (up, units) = if target == "unreal" {
            (2, 100.0)
        } else {
            (1, 1.0)
        };
        // The OBJ writer emits coordinates in the conditioned basis and units.
        assert_eq!(min[up], 2.0 * units);
        assert_eq!(max[up], 4.0 * units);

        let name = format!("{target}.glb");
        let profile_code = format!("target.{target}_gltf_profile");
        let converted = convert(dir, "material.glb", &name, &["--target", target]);
        let diagnostics = converted["diagnostics"]["postprocess"].as_array().unwrap();
        assert!(diagnostics.iter().any(|row| row["code"] == profile_code));
        assert_eq!(converted["output_space"], json!(SceneSpace::GLTF));
        let scene = read_scene(dir, &name);
        assert_orm(&scene);
        assert_eq!(texture_pixel(&scene, TextureRole::Normal), OPENGL_NORMAL);
        let flags = [
            "convert",
            "material.glb",
            &name,
            "--target",
            target,
            "--dry-run",
        ];
        let text = run(dir, &flags);
        assert!(text.status.success(), "{text:?}");
        assert!(
            String::from_utf8_lossy(&text.stderr).contains(&profile_code),
            "{text:?}"
        );
    }

    for target_flags in [&["--target", "unreal"][..], &[]] {
        let args = [target_flags, &["--normal-handedness", "directx"]].concat();
        convert(dir, "material.glb", "directx.glb", &args);
        let directx = read_scene(dir, "directx.glb");
        assert_eq!(texture_pixel(&directx, TextureRole::Normal), DIRECTX_NORMAL);
    }
    let flags = [
        "--target=unreal",
        "--space=gltf",
        "--unit=mm",
        "--normal-handedness=opengl",
    ];
    let overrides = convert(dir, "material.glb", "override.obj", &flags);
    let mut millimeters = SceneSpace::GLTF;
    millimeters.unit_scale_to_meters = Some(0.001);
    assert_eq!(overrides["output_space"], json!(millimeters));
    let scene = read_scene(dir, "override.obj");
    assert_eq!(texture_pixel(&scene, TextureRole::Normal), OPENGL_NORMAL);
    assert_eq!(scene.compute_bounds_f64().unwrap().1[1], 4000.0);
}

fn noisy_jpeg() -> Image {
    let mut state = 19_u32;
    let pixels: Vec<u8> = (0..64 * 64)
        .flat_map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let gray = (state >> 24) as u8;
            [gray, gray, gray, 255]
        })
        .collect();
    let mut scene = Scene::new();
    let mut material = Material::default();
    let image = encoded(encode_rgba8_png(64, 64, &pixels).unwrap(), "image/png");
    add_map(&mut scene, &mut material, TextureRole::BaseColor, image);
    scene.add_material(material);
    Pipeline::new()
        .with(TextureTranscoder::jpeg().with_jpeg_quality(30).into_pass())
        .run(&mut scene)
        .unwrap();
    scene.images.pop().unwrap()
}

fn encoded_bytes(image: &Image) -> &[u8] {
    let ImageData::Encoded { bytes, .. } = &image.data else {
        panic!("expected an encoded image");
    };
    bytes.as_ref()
}

fn glb_document(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.starts_with(b"glTF"));
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + len]).unwrap()
}

#[test]
fn convert_target_web_keeps_compact_jpeg_and_normalizes_physical_extent() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let jpeg = noisy_jpeg();
    assert_eq!(inspect_image_data(&jpeg.data).format, Jpeg);
    let mut scene = cube(4.0, [4.0, 8.0, 4.0], false);
    let mut material = Material::default();
    for (role, image) in [
        (TextureRole::Normal, jpeg.clone()),
        (TextureRole::MetallicRoughness, jpeg.clone()),
        (TextureRole::BaseColor, png(2050, 1, [80, 90, 100, 255])),
    ] {
        add_map(&mut scene, &mut material, role, image);
    }
    assign_material(&mut scene, material);
    write_scene(dir, "noisy.glb", &scene);

    let flags = ["--target", "web", "--ground", "--normalize-extent", "1.0"];
    let converted = convert(dir, "noisy.glb", "web.glb", &flags);
    assert_eq!(converted["target"], "web");
    let web_doc = glb_document(&dir.join("web.glb"));
    assert!(
        web_doc["extensionsUsed"]
            .as_array()
            .unwrap()
            .contains(&json!("EXT_meshopt_compression"))
    );
    let web = read_scene(dir, "web.glb");
    let base_color = inspect_image_data(&texture_image(&web, TextureRole::BaseColor).data);
    assert_eq!(base_color.width, Some(2048));
    assert_eq!(base_color.height, Some(1));
    let flags = ["--target=web", "--texture-format=webp"];
    convert(dir, "noisy.glb", "lossless.glb", &flags);
    let lossless = read_scene(dir, "lossless.glb");
    let source = encoded_bytes(&jpeg);
    for role in [TextureRole::Normal, TextureRole::MetallicRoughness] {
        assert_eq!(encoded_bytes(texture_image(&web, role)), source);
        let larger = texture_image(&lossless, role);
        assert_eq!(inspect_image_data(&larger.data).format, WebP);
        assert!(encoded_bytes(larger).len() > source.len());
    }
    let lint = report(dir, &["lint", "web.glb", "--json"], 0);
    assert_eq!(lint["metrics"]["unit_scale_to_meters"], 1.0);
    assert!((lint["metrics"]["max_extent_meters"].as_f64().unwrap() - 1.0).abs() < 1e-6);
    assert!(lint["metrics"]["min_up_meters"].as_f64().unwrap().abs() < 1e-6);
}

#[test]
fn convert_target_respects_explicit_pipeline_and_texture_flags() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "in.glb", &textured_cube());
    let args = "convert in.glb override.glb --target=web --preset=fast --optimize=false \
        --compress=none --texture-format=png --max-texture-size=1 --normal-handedness=directx \
        --center --simplify=0.5 --progress --json";
    let output = run(dir, &args.split_ascii_whitespace().collect::<Vec<_>>());
    assert!(output.status.success(), "{output:?}");
    let progress = std::str::from_utf8(&output.stderr).unwrap();
    assert!(!progress.contains("optimize_vertex_cache"));
    assert!(progress.contains("generate_tangents"), "{progress}");
    let pack = progress.find("postprocess pack_pbr_channels").unwrap();
    let flip = progress.find("postprocess flip_normal_green").unwrap();
    let transcode = progress.find("postprocess transcode_images").unwrap();
    assert!(pack < flip && flip < transcode);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report["counts_after"]["triangles"].as_u64().unwrap() < 12);
    let doc = glb_document(&dir.join("override.glb"));
    assert!(!doc.to_string().contains("EXT_meshopt_compression"));
    let scene = read_scene(dir, "override.glb");
    assert_orm(&scene);
    for role in [TextureRole::Normal, TextureRole::MetallicRoughness] {
        let metadata = inspect_image_data(&texture_image(&scene, role).data);
        assert_eq!(metadata.format, Png);
        assert_eq!(metadata.width, Some(1));
        assert_eq!(metadata.height, Some(1));
    }
    let (min, max) = scene.compute_bounds_f64().unwrap();
    assert!(
        min.iter()
            .zip(max)
            .all(|(min, max)| (min + max).abs() < 1e-6)
    );
}
