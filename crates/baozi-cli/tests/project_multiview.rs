//! Exercise projection flags, asset protection, and GLB delivery end to end.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::image_codec::{DecodeLimits, DecodedImage, decode_image_rgba8, encode_rgba8_png};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, AuthoredTransform, ColorInterpretation, Image, ImageData, LogicalMesh,
    Material, Node, NormalMapHandedness, PbrMetallicRoughness, Primitive, Quat, TexcoordChannel,
    TexcoordValues, Texture, TextureBinding, TextureChannelSwizzle, TextureRole, TopologyKind,
    TypedAttribute, Vec3,
};
use baozi::{CancellationToken, Exporter, ImportMode, Importer, Scene, SceneSpace};
use serde_json::{Value, json};

const ALBEDO: [u8; 4] = [235, 41, 22, 255];
const NORMAL: [u8; 4] = [199, 172, 222, 255];
const ROUGHNESS: [u8; 4] = [227, 77, 21, 255];

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn succeed(dir: &Path, args: &[&str]) -> Output {
    let output = run(dir, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    output
}

fn rejected(dir: &Path, args: &[&str], message: &str) -> Vec<u8> {
    let output = run(dir, args);
    assert!(!output.status.success(), "{args:?}: {output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(message),
        "{args:?}: {output:?}"
    );
    output.stderr
}

fn solid(dir: &Path, name: &str, size: [u32; 2], color: [u8; 4]) {
    write_png(dir, name, size, &color.repeat((size[0] * size[1]) as usize));
}

fn write_png(dir: &Path, name: &str, [width, height]: [u32; 2], rgba: &[u8]) {
    fs::write(
        dir.join(name),
        encode_rgba8_png(width, height, rgba).unwrap(),
    )
    .unwrap();
}

fn decode(image: &Image) -> DecodedImage {
    decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap()
}

fn pixel(image: &DecodedImage, [x, y]: [u32; 2]) -> [u8; 4] {
    let start = ((y * image.width + x) * 4) as usize;
    image.bytes[start..start + 4].try_into().unwrap()
}

fn encoded(bytes: Vec<u8>) -> Image {
    Image::new(ImageData::Encoded {
        bytes: bytes.into(),
        media_type: Some("image/png".into()),
        uri: None,
    })
}

fn glb(dir: &Path, file: &str) -> (Value, Scene) {
    let bytes = fs::read(dir.join(file)).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let document = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let imported = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(file, &bytes)
        .unwrap();
    assert!(
        imported.diagnostics.is_empty(),
        "{:?}",
        imported.diagnostics
    );
    imported.scene.validate().unwrap();
    (document, imported.scene)
}

fn surface() -> Material {
    Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.0, 0.0, 1.0, 1.0],
        metallic: 0.6,
        roughness: 0.5,
    })
}

fn fixture(closed: bool) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut positions = vec![
        [-0.5, 0.0, 0.5],
        [0.5, 0.0, 0.5],
        [0.5, 1.0, 0.5],
        [-0.5, 1.0, 0.5],
    ];
    let mut indices = vec![0, 1, 2, 0, 2, 3];
    let mut normals = vec![[0.0, 0.0, 1.0]; 6];
    if closed {
        positions.extend([
            [-0.5, 0.0, -0.5],
            [0.5, 0.0, -0.5],
            [0.5, 1.0, -0.5],
            [-0.5, 1.0, -0.5],
        ]);
        for (face, normal) in [
            ([5, 4, 7, 5, 7, 6], [0.0, 0.0, -1.0]),
            ([4, 0, 3, 4, 3, 7], [-1.0, 0.0, 0.0]),
            ([1, 5, 6, 1, 6, 2], [1.0, 0.0, 0.0]),
            ([3, 2, 6, 3, 6, 7], [0.0, 1.0, 0.0]),
            ([4, 5, 1, 4, 1, 0], [0.0, -1.0, 0.0]),
        ] {
            indices.extend(face);
            normals.extend([normal; 6]);
        }
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(indices);
    primitive.normals = Some(TypedAttribute::new(AttributeDomain::Corner, normals));
    primitive.material = Some(scene.add_material(surface()));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let root = scene.add_root_node(Node::new());
    scene.add_mesh_instance(root, mesh).unwrap();
    scene
}

fn write_scene(dir: &Path, scene: &Scene) {
    Exporter::default()
        .export_to_file(dir.join("in.glb"), scene)
        .unwrap();
}

fn image_for<'a>(
    scene: &'a Scene,
    primitive: &Primitive,
    role: TextureRole,
) -> (&'a TextureBinding, &'a Image) {
    let binding = scene[primitive.material.unwrap()].binding(role).unwrap();
    (binding, &scene[scene[binding.texture].image])
}

fn render_center(dir: &Path, asset: &str, out: &str) -> [u8; 4] {
    succeed(
        dir,
        &[
            "render",
            asset,
            out,
            "--mode",
            "albedo",
            "--view",
            "front",
            "--size",
            "33",
            "--no-grid",
            "--no-overlay",
        ],
    );
    pixel(
        &decode(&encoded(fs::read(dir.join(out)).unwrap())),
        [16, 16],
    )
}

#[test]
fn shortest_convert_updates_the_preview_and_passes_lint() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, &fixture(true));
    solid(dir, "f.png", [31, 35], ALBEDO);

    succeed(
        dir,
        &[
            "convert",
            "in.glb",
            "out.glb",
            "--project-albedo",
            "front=f.png",
        ],
    );
    let (_, scene) = glb(dir, "out.glb");
    let (_, image) = image_for(
        &scene,
        &scene.meshes[0].primitives[0],
        TextureRole::BaseColor,
    );
    let atlas = decode(image);
    assert_eq!([atlas.width, atlas.height], [1024; 2]);
    let [r, g, blue, a] = render_center(dir, "in.glb", "before.png");
    assert_eq!([r, g, a], [0, 0, 255]);
    assert!(blue > 200);
    let light = ColorInterpretation::srgb_to_linear_channel(f32::from(blue) / 255.0);
    let after = render_center(dir, "out.glb", "after.png");
    for (&authored, &rendered) in ALBEDO[..3].iter().zip(&after[..3]) {
        let linear = ColorInterpretation::srgb_to_linear_channel(f32::from(authored) / 255.0);
        let expected = ColorInterpretation::linear_to_srgb_channel(linear * light);
        assert!(
            rendered.abs_diff((expected * 255.0).round() as u8) <= 1,
            "{after:?}"
        );
    }
    assert_eq!(after[3], 255);

    let lint = succeed(dir, &["lint", "out.glb", "--fail-on", "warning", "--json"]);
    let lint: Value = serde_json::from_slice(&lint.stdout).unwrap();
    assert_eq!(
        lint["summary"],
        json!({"errors": 0, "warnings": 0, "infos": 0}),
        "{lint}"
    );
}

#[test]
fn both_targets_condition_the_new_atlas_and_dry_run_checks_the_same_export() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, &fixture(false));
    solid(dir, "f.png", [31, 35], ALBEDO);
    solid(dir, "n.png", [31, 35], NORMAL);
    let mut opengl = None;
    for (target, convention, compressed) in [("web", "opengl", true), ("unreal", "directx", false)]
    {
        let args = [
            "convert",
            "in.glb",
            "out.glb",
            "--project-albedo",
            "front=f.png",
            "--project-normal",
            "front=n.png",
            "--project-resolution",
            "128",
            "--max-texture-size",
            "64",
            "--target",
            target,
            "--normal-handedness",
            convention,
            "--texture-format",
            "png",
            "--json",
        ];
        let dry: Value = serde_json::from_slice(
            &succeed(dir, &[args.as_slice(), &["--dry-run"]].concat()).stdout,
        )
        .unwrap();
        assert!(!dir.join("out.glb").exists());
        assert_eq!(dry["dry_run"], true);
        let real: Value = serde_json::from_slice(&succeed(dir, &args).stdout).unwrap();
        assert_eq!(dry["diagnostics"], real["diagnostics"]);
        let (document, scene) = glb(dir, "out.glb");
        let primitive = &scene.meshes[0].primitives[0];
        let (_, albedo) = image_for(&scene, primitive, TextureRole::BaseColor);
        let (_, normal) = image_for(&scene, primitive, TextureRole::Normal);
        for image in [albedo, normal] {
            let decoded = decode(image);
            assert_eq!([decoded.width, decoded.height], [64; 2]);
        }
        let uses_meshopt = document["extensionsUsed"]
            .as_array()
            .is_some_and(|exts| exts.contains(&json!("EXT_meshopt_compression")));
        assert_eq!(uses_meshopt, compressed);
        let green = atlas_triangle_pixel(&decode(normal), primitive, 0)[1];
        if let Some(opengl) = opengl {
            assert_eq!(normal.normal_handedness, NormalMapHandedness::DirectX);
            assert!(green.abs_diff(255 - opengl) <= 1);
        } else {
            assert_eq!(normal.normal_handedness, NormalMapHandedness::OpenGl);
            assert!(green.abs_diff(128) > 10);
            opengl = Some(green);
        }
        fs::remove_file(dir.join("out.glb")).unwrap();
    }
}

#[test]
fn projection_uses_the_static_scene_selected_by_bake_frame() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut scene = fixture(false);
    let node = scene.roots[0];
    scene[node].transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0]]),
        )],
    ));
    write_scene(dir, &scene);
    solid(dir, "f.png", [31, 35], ALBEDO);
    let args = [
        "convert",
        "in.glb",
        "out.glb",
        "--project-albedo",
        "front=f.png",
        "--project-resolution",
        "128",
    ];
    rejected(dir, &args, "bake scene animation before projecting");
    assert!(!dir.join("out.glb").exists());
    succeed(dir, &[args.as_slice(), &["--bake-frame", "1"]].concat());
    let (_, baked) = glb(dir, "out.glb");
    assert!(baked.animations.is_empty());
    let worlds = baked.compute_world_transforms();
    let placement = baked.placements(&worlds).next().unwrap();
    let primitive = &baked[placement.mesh].primitives[0];
    assert!(
        (placement
            .transform
            .transform_point3_f64(primitive.positions.get_f64(0))[0]
            - 1.5)
            .abs()
            < 1e-6
    );
    let (albedo, image) = image_for(&baked, primitive, TextureRole::BaseColor);
    assert_eq!(
        atlas_triangle_pixel(&decode(image), primitive, albedo.uv_set),
        ALBEDO
    );
}

#[test]
fn glb_roundtrip_preserves_ao_and_encodes_camera_normals_with_signed_tangents() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut scene = fixture(false);
    let mr_png = encode_rgba8_png(1, 1, &[13, 190, 204, 255]).unwrap();
    let image = scene.add_image(encoded(mr_png));
    let texture = scene.add_texture(Texture::new(image));
    let id = scene.meshes[0].primitives[0].material.unwrap();
    let primitive = &mut scene.meshes[0].primitives[0];
    let uv0 = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uv0.clone()),
    ));
    for role in [TextureRole::MetallicRoughness, TextureRole::Occlusion] {
        scene[id].bindings.push(TextureBinding::new(role, texture));
    }
    let mesh = scene.meshes_iter().next().unwrap().0;
    let mut reflected = Node::new();
    reflected.transform = AuthoredTransform::Trs {
        translation: Vec3::new(1.5, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    let reflected = scene.add_root_node(reflected);
    scene.add_mesh_instance(reflected, mesh).unwrap();
    write_scene(dir, &scene);
    solid(dir, "f.png", [43, 35], ALBEDO);
    solid(dir, "n.png", [43, 35], NORMAL);
    solid(dir, "r.png", [43, 35], ROUGHNESS);
    succeed(
        dir,
        &[
            "convert",
            "in.glb",
            "out.glb",
            "--project-albedo",
            "front=f.png",
            "--project-normal",
            "front=n.png",
            "--project-roughness",
            "front=r.png",
            "--project-resolution",
            "128",
        ],
    );
    let (document, scene) = glb(dir, "out.glb");
    let worlds = scene.compute_world_transforms();
    let expected = Vec3::from_array(NORMAL[..3].try_into().map(normal_sample).unwrap());
    assert_eq!(scene.meshes.len(), 2);
    for placement in scene.placements(&worlds) {
        let primitive = &scene[placement.mesh].primitives[0];
        let attributes = &document["meshes"][placement.mesh.index()]["primitives"][0]["attributes"];
        assert!(attributes["TANGENT"].is_u64());
        let tangent = primitive.tangents.as_ref().unwrap();
        let [x, y, z, sign] = tangent.values[primitive.vertex_index(0)];
        assert!(sign == -1.0 || sign == 1.0);
        let t = placement.transform.transform_vector3(Vec3::new(x, y, z));
        let n =
            Vec3::from_array(primitive.normals.as_ref().unwrap().values[primitive.vertex_index(0)]);
        let determinant_sign = placement.transform.determinant3x3_f64().signum() as f32;
        let b = n.cross(t) * (sign * determinant_sign);

        let (binding, normal) = image_for(&scene, primitive, TextureRole::Normal);
        assert_eq!(normal.normal_handedness, NormalMapHandedness::OpenGl);
        assert_eq!(binding.uv_set, 1);
        let [r, g, b_sample, _] = atlas_triangle_pixel(&decode(normal), primitive, 1);
        let [r, g, b_sample] = normal_sample([r, g, b_sample]);
        let reconstructed = t * r + b * g + n * b_sample;
        assert!(
            (reconstructed - expected).length() < 0.015,
            "{reconstructed:?} != {expected:?}"
        );

        let (mr, mr_image) = image_for(&scene, primitive, TextureRole::MetallicRoughness);
        assert_eq!(mr.uv_set, 1);
        assert_eq!(mr.color_interpretation, ColorInterpretation::Data);
        assert_eq!(mr.swizzle, TextureChannelSwizzle::BLUE_GREEN);
        assert_eq!(
            atlas_triangle_pixel(&decode(mr_image), primitive, 1),
            [255, 77, 122, 255]
        );
        let pbr = scene[primitive.material.unwrap()]
            .pbr_metallic_roughness
            .unwrap();
        assert_eq!([pbr.metallic, pbr.roughness], [1.0, 1.0]);
        let (ao, ao_image) = image_for(&scene, primitive, TextureRole::Occlusion);
        assert_eq!(ao.uv_set, 0);
        assert_eq!(pixel(&decode(ao_image), [0, 0]), [13, 190, 204, 255]);
        let TexcoordValues::Vec2(original_uv) = &primitive.texcoord(0).unwrap().values else {
            panic!()
        };
        assert_eq!(original_uv[..4], uv0);
    }
}

fn normal_sample(rgb: [u8; 3]) -> [f32; 3] {
    Vec3::from_array(rgb.map(|c| f32::from(c) * (2.0 / 255.0) - 1.0))
        .normalize_or_zero()
        .to_array()
}

fn atlas_triangle_pixel(image: &DecodedImage, primitive: &Primitive, uv_set: u32) -> [u8; 4] {
    let TexcoordValues::Vec2(values) = &primitive.texcoord(uv_set).unwrap().values else {
        panic!()
    };
    let uv = [0, 1, 2].map(|corner| values[primitive.vertex_index(corner)]);
    let xy = std::array::from_fn(|axis| {
        ((uv[0][axis] + uv[1][axis] + uv[2][axis]) / 3.0 * [image.width, image.height][axis] as f32)
            as u32
    });
    pixel(image, xy)
}

#[test]
fn grid4_matches_four_individual_views_and_rejects_odd_or_duplicate_inputs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, &fixture(true));
    let colors = [
        ALBEDO,
        [22, 191, 50, 255],
        [45, 37, 224, 255],
        [226, 200, 52, 255],
    ];
    let mut pixels = Vec::new();
    for y in 0..38 {
        for x in 0..34 {
            pixels.extend(colors[(y / 19) * 2 + x / 17]);
        }
    }
    write_png(dir, "grid.png", [34, 38], &pixels);
    solid(dir, "odd.png", [35, 38], ALBEDO);
    let views = ["front", "left", "back", "right"];
    let flags = views.map(|view| format!("{view}={view}.png"));
    for (view, color) in views.into_iter().zip(colors) {
        solid(dir, &format!("{view}.png"), [17, 19], color);
    }
    let base = [
        "convert",
        "in.glb",
        "out.glb",
        "--project-resolution",
        "128",
        "--project-albedo",
    ];
    succeed(dir, &[base.as_slice(), &["grid4=grid.png"]].concat());
    let grid = fs::read(dir.join("out.glb")).unwrap();
    let inputs = [
        flags[3].as_str(),
        "--project-albedo",
        &flags[1],
        "--project-albedo",
        &flags[2],
        "--project-albedo",
        &flags[0],
    ];
    succeed(dir, &[base.as_slice(), &inputs].concat());
    assert_eq!(fs::read(dir.join("out.glb")).unwrap(), grid);
    rejected(
        dir,
        &[base.as_slice(), &["grid4=odd.png"]].concat(),
        "grid4 requires even image width and height",
    );
    rejected(
        dir,
        &[
            base.as_slice(),
            &["grid4=missing.png", "--project-albedo", "front=missing.png"],
        ]
        .concat(),
        "duplicate --project-albedo view",
    );
}

#[test]
fn flag_and_format_errors_precede_all_projection_image_reads() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for extension in ["obj", "urdf", "usdz"] {
        let out = format!("out.{extension}");
        rejected(
            dir,
            &[
                "convert",
                "missing.glb",
                &out,
                "--project-albedo",
                "front=missing.png",
            ],
            "requires .gltf or .glb output",
        );
    }
    let base = ["convert", "missing.glb", "out.glb"];
    for (flag, value) in [
        ("--project-normal", "front=missing.png"),
        ("--project-roughness", "front=missing.png"),
        ("--project-resolution", "128"),
    ] {
        rejected(
            dir,
            &[base.as_slice(), &[flag, value]].concat(),
            "requires --project-albedo",
        );
    }
    for (flags, error) in [
        (&["--simplify", "0.5"][..], "--simplify cannot be combined"),
        (
            &["--project-normal", "top=missing.png"][..],
            "matching --project-albedo view",
        ),
        (
            &[
                "--project-normal",
                "front=missing.png",
                "--project-normal",
                "front=also-missing.png",
            ][..],
            "duplicate --project-normal view",
        ),
        (
            &[
                "--project-roughness",
                "front=missing.png",
                "--project-roughness",
                "front=also-missing.png",
            ][..],
            "duplicate --project-roughness view",
        ),
    ] {
        rejected(
            dir,
            &[
                base.as_slice(),
                &["--project-albedo", "front=missing.png"],
                flags,
            ]
            .concat(),
            error,
        );
    }
}

#[test]
fn every_projection_channel_protects_existing_sidecars_with_force() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, &fixture(false));
    solid(dir, "f.png", [21, 19], ALBEDO);
    solid(dir, "n.png", [21, 19], NORMAL);
    solid(dir, "r.png", [21, 19], ROUGHNESS);
    let args = [
        "convert",
        "in.glb",
        "out.gltf",
        "--gltf-images",
        "separate",
        "-f",
        "--project-resolution",
        "128",
        "--project-albedo",
        "front=f.png",
        "--project-normal",
        "front=n.png",
        "--project-roughness",
        "front=r.png",
    ];
    for (index, source) in ["f.png", "n.png", "r.png"].into_iter().enumerate() {
        let sidecar = format!("out_image_{index}.png");
        let original = fs::read(dir.join(source)).unwrap();
        fs::hard_link(dir.join(source), dir.join(&sidecar)).unwrap();
        assert_same_path_error(dir, &args, &sidecar);
        assert_eq!(fs::read(dir.join(source)).unwrap(), original);
        assert_eq!(fs::read(dir.join(&sidecar)).unwrap(), original);
        fs::remove_file(dir.join(&sidecar)).unwrap();
    }
    fs::copy(dir.join("f.png"), dir.join("out_image_0.png")).unwrap();
    let mut direct = args;
    direct[9] = "front=out_image_0.png";
    assert_same_path_error(dir, &direct, "out_image_0.png");
    #[cfg(unix)]
    {
        let alias = dir.join("alias.png");
        std::os::unix::fs::symlink(dir.join("out_image_0.png"), &alias).unwrap();
        direct[9] = "front=alias.png";
        assert_same_path_error(dir, &direct, "out_image_0.png");
    }
    assert!(!dir.join("out.gltf").exists());
    fs::hard_link(dir.join("f.png"), dir.join("alias.glb")).unwrap();
    assert_same_path_error(
        dir,
        &[
            "convert",
            "in.glb",
            "alias.glb",
            "--project-albedo",
            "front=f.png",
        ],
        "alias.glb",
    );
}

fn assert_same_path_error(dir: &Path, args: &[&str], sidecar: &str) {
    let message = format!("refusing to overwrite input with output {sidecar}");
    let dry = rejected(dir, &[args, &["--dry-run"]].concat(), &message);
    let real = rejected(dir, args, &message);
    assert_eq!(dry, real);
}
