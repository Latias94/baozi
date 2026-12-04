#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::image_codec::encode_rgba8_png;
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, Image, ImageData, LogicalMesh, Material, Node, Positions, Primitive, Scene,
    SceneSpace, TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole,
    TopologyKind,
};
use baozi::{Exporter, Importer, export_file};
use serde_json::Value;

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn solid_png(pixel: [u8; 4]) -> Image {
    let rgba = pixel.repeat(4);
    Image::new(ImageData::Encoded {
        bytes: encode_rgba8_png(2, 2, &rgba).unwrap().into(),
        media_type: Some("image/png".into()),
        uri: None,
    })
}

fn quad_scene(uv1_rotated: bool) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut prim = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]),
    );
    prim.indices = Some(vec![0, 1, 2, 0, 2, 3]);
    prim.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
    ));
    if uv1_rotated {
        // Rotate UV1 by 90 degrees relative to UV0 so +U points along +Y instead of +X.
        prim.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0, 1.0], [0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]),
        ));
    }
    let normal_img = scene.add_image(solid_png([128, 128, 255, 255]));
    let normal_tex = scene.add_texture(Texture::new(normal_img));
    let mut material = Material::default();
    let mut normal_binding = TextureBinding::new(TextureRole::Normal, normal_tex);
    if uv1_rotated {
        normal_binding.uv_set = 1;
    }
    material.bindings.push(normal_binding);
    let color_img = scene.add_image(solid_png([180, 90, 40, 255]));
    let color_tex = scene.add_texture(Texture::new(color_img));
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, color_tex));
    let mat_id = scene.add_material(material);
    prim.material = Some(mat_id);

    let mesh_id = scene.add_mesh(LogicalMesh::new(vec![prim]));
    let node_id = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node_id, mesh_id).unwrap();
    scene
}

#[test]
fn render_refuses_to_overwrite_input_file_and_writes_inside_dot_png_dir() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let input = dir.join("model.glb");
    export_file(&input, &quad_scene(false)).unwrap();
    let original = fs::read(&input).unwrap();

    let overwrite = run(dir, &["render", "model.glb", "model.glb"]);
    assert!(!overwrite.status.success(), "{overwrite:?}");
    let stderr = std::str::from_utf8(&overwrite.stderr).unwrap();
    assert!(
        stderr.contains("refusing to overwrite input asset"),
        "{stderr}"
    );
    assert_eq!(fs::read(&input).unwrap(), original);

    #[cfg(unix)]
    {
        let link = dir.join("alias.png");
        std::os::unix::fs::symlink(&input, &link).unwrap();
        let via_link = run(dir, &["render", "model.glb", "alias.png"]);
        assert!(!via_link.status.success(), "{via_link:?}");
        assert_eq!(fs::read(&input).unwrap(), original);
    }

    let gallery = dir.join("gallery.png");
    fs::create_dir(&gallery).unwrap();
    let multi = run(
        dir,
        &[
            "render",
            "model.glb",
            "gallery.png",
            "--mode",
            "clay,normals",
            "--size",
            "64",
            "--json",
        ],
    );
    assert!(multi.status.success(), "{multi:?}");
    assert!(gallery.join("clay.png").is_file());
    assert!(gallery.join("normals.png").is_file());
    assert!(!dir.join("gallery-clay.png").exists());
}

#[test]
fn convert_target_web_to_usdz_keeps_textures_and_target_uses_uv1_tangents() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    export_file(dir.join("quad.glb"), &quad_scene(true)).unwrap();

    // P1-2: --target web writing .usdz must not default to unsupported WebP and drop textures.
    let usdz = run(
        dir,
        &[
            "convert",
            "quad.glb",
            "quad.usdz",
            "--target",
            "web",
            "--dry-run",
            "--json",
        ],
    );
    assert!(usdz.status.success(), "{usdz:?}");
    let usdz_json: Value = serde_json::from_slice(&usdz.stdout).unwrap();
    let export_diags = usdz_json["diagnostics"]["export"].as_array().unwrap();
    assert!(
        !export_diags
            .iter()
            .any(|diag| diag["code"] == "usd.texture_asset"),
        "unexpected texture drop under --target web -> usdz: {export_diags:?}"
    );

    // P1-3: --target bevy must generate tangents matching the normal map's UV1 set (+Y axis).
    let bevy = run(
        dir,
        &["convert", "quad.glb", "quad-bevy.glb", "--target", "bevy"],
    );
    assert!(bevy.status.success(), "{bevy:?}");
    let loaded = Importer::default()
        .read_file(dir.join("quad-bevy.glb"))
        .unwrap()
        .scene;
    let tangents = &loaded.meshes[0].primitives[0]
        .tangents
        .as_ref()
        .expect("tangents generated")
        .values;
    assert!(
        tangents
            .iter()
            .all(|t| t[1].abs() > 0.9 && t[0].abs() < 0.1),
        "expected tangents aligned with UV1 (+Y), got {tangents:?}"
    );
}

#[test]
fn lint_matches_embedded_gltf_classifies_obj_deformation_and_rejects_static_clip() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let static_scene = quad_scene(false);
    export_file(dir.join("static.glb"), &static_scene).unwrap();

    // P2-1: lint --for-export gltf matches convert's embedded default (0 sidecars).
    let lint_gltf = run(
        dir,
        &["lint", "static.glb", "--for-export", "gltf", "--json"],
    );
    assert!(lint_gltf.status.success(), "{lint_gltf:?}");
    let gltf_json: Value = serde_json::from_slice(&lint_gltf.stdout).unwrap();
    assert_eq!(gltf_json["export_simulation"]["sidecar_count"], 0);

    // P2-6: explicit --clip on a static model fails cleanly for both lint and render.
    let bad_lint = run(
        dir,
        &["lint", "static.glb", "--pose-at", "0", "--clip", "1"],
    );
    assert!(!bad_lint.status.success(), "{bad_lint:?}");
    let bad_render = run(
        dir,
        &[
            "render",
            "static.glb",
            "out.png",
            "--pose-at",
            "0",
            "--clip",
            "1",
        ],
    );
    assert!(!bad_render.status.success(), "{bad_render:?}");

    // P2-3: OBJ export simulation marks animation/deformation drops as expected losses.
    let mut animated = static_scene;
    let node_id = animated.roots[0];
    animated.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(node_id),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], [0.0, 1.0, 0.0]]),
        )],
    ));
    Exporter::default()
        .export_to_file(dir.join("anim.glb"), &animated)
        .unwrap();

    let lint_obj = run(dir, &["lint", "anim.glb", "--for-export", "obj", "--json"]);
    assert!(lint_obj.status.success(), "{lint_obj:?}");
    let obj_json: Value = serde_json::from_slice(&lint_obj.stdout).unwrap();
    let diags = obj_json["export_simulation"]["diagnostics"]
        .as_array()
        .unwrap();
    let deformation = diags
        .iter()
        .find(|d| d["code"] == "export.deformation")
        .expect("export.deformation diagnostic present");
    assert_eq!(deformation["expected"], true);
}
