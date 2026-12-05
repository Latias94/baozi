#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::export::Exporter;
use baozi::image_codec::{DecodeLimits, decode_image_rgba8, encode_rgba8_png};
use baozi::scene::{
    AlphaMode, AttributeDomain, Image, ImageData, LogicalMesh, Material, Node, Primitive,
    TangentAttribute, TangentBasis, TexcoordChannel, TexcoordValues, Texture, TextureBinding,
    TextureRole, TopologyKind, TypedAttribute,
};
use baozi::{CancellationToken, ImportMode, Importer, Scene, SceneSpace};
use serde_json::Value;

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn convert(dir: &Path, input: &str, output: &str, flags: &[&str]) -> Output {
    run(
        dir,
        &[&["convert", input, output, "--json"], flags].concat(),
    )
}

fn readback(dir: &Path, name: &str) -> Scene {
    Importer::default()
        .with_mode(ImportMode::Strict)
        .read_file(dir.join(name))
        .unwrap()
        .scene
}

const PIXELS: [[u8; 4]; 4] = [
    [210, 20, 40, 255],
    [20, 180, 60, 0],
    [10, 40, 200, 192],
    [240, 200, 10, 64],
];

fn textured_glb(dir: &Path) {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Default::default()
    };
    let mut mat = Material::default();
    mat.alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    for (role, set, pixels) in [
        (TextureRole::BaseColor, 0, PIXELS),
        (TextureRole::Normal, 1, [[128, 128, 255, 255]; 4]),
    ] {
        let png = encode_rgba8_png(2, 2, &pixels.concat()).unwrap();
        let image = scene.add_image(Image::new(ImageData::Encoded {
            bytes: png.into(),
            media_type: Some("image/png".into()),
            uri: None,
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut binding = TextureBinding::new(role, texture);
        binding.uv_set = set;
        mat.bindings.push(binding);
    }
    let positions = vec![
        [0_f32, 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [2., 0., 0.],
        [3., 0., 0.],
        [2., 1., 0.],
    ];
    let mut draw = Primitive::new(TopologyKind::Triangles, positions.into());
    draw.material = Some(scene.add_material(mat));
    let vertex = AttributeDomain::Vertex;
    draw.normals = Some(TypedAttribute::new(vertex, vec![[0., 0., 1.]; 6]));
    draw.tangents = Some(TangentAttribute::new(
        vertex,
        vec![[-1., 0., 0., 1.]; 6],
        TangentBasis::MikkTSpace(1),
    ));
    for uvs in [
        [[0.125, 0.125], [0.875, 0.125], [0.125, 0.875]],
        [[0.875, 0.125], [0.125, 0.125], [0.875, 0.875]],
    ] {
        draw.texcoords.push(TexcoordChannel::new(
            vertex,
            TexcoordValues::Vec2(uvs.repeat(2)),
        ));
    }
    let mesh = scene.add_mesh(LogicalMesh::new(vec![draw]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    Exporter::default()
        .export_to_file(dir.join("panel.glb"), &scene)
        .unwrap();
}

fn uv(draw: &Primitive, set: usize, vertex: usize) -> [f32; 2] {
    let ch = &draw.texcoords[set];
    assert_eq!(ch.domain, AttributeDomain::Vertex);
    let TexcoordValues::Vec2(values) = &ch.values else {
        panic!("expected glTF VEC2 texcoords")
    };
    values[vertex]
}

#[derive(Debug, PartialEq)]
struct Corner {
    position: [f32; 3],
    color_uv: [f32; 2],
    normal_uv: [f32; 2],
    tangent: [f32; 4],
    rgba: [u8; 4],
}

fn appearance(scene: &Scene, sets: usize) -> Vec<Corner> {
    let draw = &scene.meshes[0].primitives[0];
    assert_eq!(draw.face_count(), 2);
    assert_eq!(draw.texcoords.len(), sets);
    let mat = &scene[draw.material.unwrap()];
    assert_eq!(mat.alpha_mode, AlphaMode::Mask { cutoff: 0.5 });
    assert_eq!(mat.binding(TextureRole::Normal).unwrap().uv_set, 1);
    let color = mat.binding(TextureRole::BaseColor).unwrap();
    assert_eq!(color.uv_set, 0);
    assert!(mat.bindings.iter().all(|b| b.uv_set < 2));
    let image = decode_image_rgba8(
        &scene[scene[color.texture].image],
        DecodeLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!((image.width, image.height), (2, 2));
    let tangent = draw.tangents.as_ref().unwrap();
    let mut corners = Vec::new();
    for corner in 0..draw.corner_count() {
        let vertex = draw.vertex_index(corner);
        let [u, v] = uv(draw, 0, vertex);
        let pixel = (v * 2.) as usize * 2 + (u * 2.) as usize;
        corners.push(Corner {
            position: draw.positions.get_f32(vertex),
            color_uv: [u, v],
            normal_uv: uv(draw, 1, vertex),
            tangent: tangent.values[vertex],
            rgba: image.bytes[pixel * 4..pixel * 4 + 4].try_into().unwrap(),
        });
    }
    corners.sort_by(|a, b| a.position.partial_cmp(&b.position).unwrap());
    corners
}

fn assert_atlas(scene: &Scene, padding: f32, resolution: f32) {
    let draw = &scene.meshes[0].primitives[0];
    let bounds = [0, 1].map(|face| {
        let triangle = draw
            .triangle_corners(face)
            .unwrap()
            .map(|corner| uv(draw, 2, draw.vertex_index(corner)));
        let [[ax, ay], [bx, by], [cx, cy]] = triangle;
        assert!(((bx - ax) * (cy - ay) - (by - ay) * (cx - ax)).abs() > 0.01);
        [0, 1].map(|axis| {
            let coords = triangle.map(|p| p[axis] * resolution);
            let lo = coords.into_iter().fold(f32::INFINITY, f32::min);
            let hi = coords.into_iter().fold(f32::NEG_INFINITY, f32::max);
            assert!(
                lo >= padding - 0.02 && hi <= resolution - padding + 0.02,
                "{coords:?}"
            );
            (lo, hi)
        })
    });
    assert!(
        (0..2).any(|axis| {
            let [(a, b), (c, d)] = bounds.map(|rect| rect[axis]);
            (c - b).max(a - d) >= 2. * padding - 0.02
        }),
        "islands lack clearance: {bounds:?}"
    );
}

#[test]
fn auto_preserves_textured_uvs_mask_and_tangents_and_appends_an_atlas() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    textured_glb(dir);
    let original = appearance(&readback(dir, "panel.glb"), 2);
    for color in &PIXELS[..3] {
        assert!(original.iter().any(|c| c.rgba == *color));
    }
    for (flags, padding, resolution) in [
        (&[][..], 4., 1024.),
        (
            &[
                "--preset",
                "none",
                "--uv-padding",
                "6",
                "--uv-resolution",
                "128",
                "--uv-destination",
                "new:2",
            ],
            6.,
            128.,
        ),
        (&["--target", "unity"], 4., 1024.),
        (&["--target", "bevy"], 4., 1024.),
        (&["--target", "web"], 4., 1024.),
        (&["--preset", "web"], 4., 1024.),
    ] {
        let output = convert(
            dir,
            "panel.glb",
            "atlas.glb",
            &[&["--pack-uvs"][..], flags].concat(),
        );
        assert!(
            output.status.success(),
            "{flags:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let scene = readback(dir, "atlas.glb");
        assert_atlas(&scene, padding, resolution);
        assert_eq!(appearance(&scene, 3), original, "{flags:?}");
        fs::remove_file(dir.join("atlas.glb")).unwrap();
    }
    let output = convert(
        dir,
        "panel.glb",
        "unsafe.glb",
        &["--pack-uvs", "--uv-destination", "replace:0"],
    );
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("UV packing") && (error.contains("sampled") || error.contains("provenance")),
        "{error}"
    );
    assert!(!dir.join("unsafe.glb").exists());
}

#[test]
fn obj_reports_dropped_atlas_and_strict_mode_refuses_publication() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("source.obj"),
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
    )
    .unwrap();
    let output = convert(dir, "source.obj", "lenient.obj", &["--pack-uvs"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        report["diagnostics"]["export"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "obj.texcoords")
    );
    let read_uv = |name| {
        readback(dir, name).meshes[0].primitives[0]
            .texcoords
            .clone()
    };
    assert_eq!(read_uv("source.obj"), read_uv("lenient.obj"));
    let output = convert(
        dir,
        "source.obj",
        "strict.obj",
        &["--pack-uvs", "--loss-policy", "strict"],
    );
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("first texture coordinate channel"),
        "{error}"
    );
    assert!(!dir.join("strict.obj").exists());
}

#[test]
fn zero_uv_resolution_is_rejected_before_opening_the_input() {
    let dir = tempfile::tempdir().unwrap();
    let output = convert(
        dir.path(),
        "missing.obj",
        "out.glb",
        &["--pack-uvs", "--uv-resolution", "0"],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--uv-resolution"));
}

#[test]
fn both_commands_require_pack_uvs_for_tuning_flags() {
    let dir = tempfile::tempdir().unwrap();
    for cmd in [
        &["build", "in.json", "-o", "out.glb"][..],
        &["convert", "in.glb", "out.glb"],
    ] {
        for flag in [
            ["--uv-resolution", "64"],
            ["--uv-padding", "2"],
            ["--uv-scope", "scene"],
            ["--uv-destination", "auto"],
        ] {
            let output = run(dir.path(), &[cmd, &flag].concat());
            assert_eq!(output.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&output.stderr).contains("--pack-uvs"));
        }
    }
}
