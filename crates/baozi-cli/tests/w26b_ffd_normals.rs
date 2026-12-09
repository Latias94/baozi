//! End-to-end coverage for lattice deformation and projected shading normals.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use baozi::eval::preview::{
    PreviewConfig, PreviewImage, PreviewMode, PreviewView, ShadingStyle, render_scene_preview,
};
use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use baozi::model::mesh::FaceId;
use baozi::model::ops::{Axis, DeformKind, make_deform};
use baozi::model::primitives::make_sphere;
use baozi::model::recipe::text::{format_recipe_bzi, parse_recipe_bzi};
use baozi::model::{
    CompileOptions, CompiledModel, ModelBudget, ModelLedger, Recipe, compile_recipe,
};
use baozi::scene::{
    AnimationClipId, AttributeDomain, MeshInstanceId, Primitive, TexcoordValues, TextureRole,
};
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;

const ROUND_TRIP: &str = r#"bzi 1
option up_axis = +Y
blank=box(1m,1m,1m)
proxy=box(3m, 4m, 5m) | transfer_normals {
    mode: {kind: sphere, center: [0m, 0m, 0m], radii: [1.5m, 2m, 2.5m]}, blend: 1
}
cage=blank | lattice_deform {
    dims: [2,2,2], mirror_x: true,
    offsets: [[0,0,0],[0,0,0],[0,0,0],[0,0,0],[0,4cm,0],[0,4cm,0],[0,0,0],[0,0,0]]
}
polished=cage | transfer_normals { mode: {kind: from_surface, proxy: proxy}, blend: 0.5, face_selector: top }
node{source:polished}
"#;

const PIPELINE: &str = r#"bzi 1
option up_axis = +Y
skeleton rig { joints: [{name: hinge}] }
texture relief = normal_map {
    width: 16, height: 16,
    height_source: {kind: diamond_knurl, cells_u: 2, cells_v: 2, depth_bp: 200}
}
material enamel {base_color: [0.2, 0.45, 0.7, 1], normal_texture: {texture: relief}}
styled = box(2m, 2.5m, 1.8m) | transfer_normals {
    mode: {kind: sphere, center: [0m, 0m, 0m], radii: [1m, 1.25m, 0.9m]}, blend: 0.5
}
mirrored = styled | mirror(x)
scaled = mirrored | scale([1.17, 0.88, 0.73])
warped = scaled | lattice_deform {
    dims: [2, 2, 2], offsets: [[0,0,0], [0,0,0], [0,0,0], [0,0,0],
                              [0,0,0], [0,0,0], [0,0,0], [4cm,6cm,-2cm]],
}
smooth = warped | subdivide {levels: 1, scheme: catmull_clark}
tool = box(0.68m, 0.54m, 3m) | transfer_normals {
    mode: {kind: sphere, center: [0m, 0m, 0m]}, blend: 0.6
}
cut = smooth | difference(tool, engine = robust)
coated = cut | auto_uv {resolution: 128, gutter_px: 2} | paint(all, enamel)
baked = coated | bake_surface_maps {
    resolution: 128, gutter_px: 2,
    cavity_ao: {ao_darkening: 0.4, ao_roughness_boost: 0.2, ray_samples: 8, max_distance: 0.6m},
}
node { source: styled }
node { source: mirrored }
node { source: scaled }
node { source: warped }
node { source: smooth }
node { source: cut }
node { source: baked }
node { source: baked, name: animated, skin: {skeleton: rig, weights: {kind: rigid, joint: hinge}} }
animation {target: "animated/hinge", timestamps: [0s, 1s], interpolation: slerp,
           values: {axis_angle_deg: {axis: [0, 0, 1], angles_deg: [0deg, 90deg]}}}
"#;

const OVOID: &str = r#"bzi 1
option up_axis = +Y
material skin {base_color: [0.82, 0.51, 0.38, 1]}
head = sphere(1m, 12, 8) | scale([0.84, 1.15, 0.69]) | deform {
    deform: {kind: taper, axis: y, scale_start: [0.4, 0.82], scale_end: [1.08, 1.45]}
}
projected = head | transfer_normals {
    mode: {kind: sphere, center: [0m, 0m, 0m], radii: [0.84m, 1.15m, 0.69m]}, blend: BLEND,
}
node {source: HEAD, material: skin}
"#;

fn parse(source: &str) -> Recipe {
    parse_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap()
    .recipe()
    .clone()
}

fn compile(recipe: &Recipe, options: &CompileOptions) -> CompiledModel {
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        options,
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
}

#[track_caller]
fn cli(dir: &Path, args: &[&str], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(status),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn bzi_json_cli_and_mcp_share_the_operator_contract() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let recipe = parse(ROUND_TRIP);
    let digest = recipe.digest().unwrap();
    let json = recipe.to_canonical_json().unwrap();
    let decoded = Recipe::from_json_bounded(json.as_bytes(), &ModelBudget::default()).unwrap();
    let canonical = format_recipe_bzi(&decoded, &Default::default(), &Default::default()).unwrap();
    let reparsed = parse(&canonical);
    assert_eq!(reparsed.to_canonical_json().unwrap(), json);
    assert_eq!(reparsed.digest().unwrap(), digest);
    assert_eq!(
        format_recipe_bzi(&reparsed, &Default::default(), &Default::default()).unwrap(),
        canonical
    );
    for (file, source) in [
        ("rough.bzi", ROUND_TRIP),
        ("canonical.bzi", &canonical),
        ("recipe.json", &json),
    ] {
        fs::write(dir.join(file), source).unwrap();
        let checked = cli(dir, &["check", file, "--json"], 0);
        assert_eq!(checked["files"][0]["lowered_digest"], digest);
    }
    cli(dir, &["fmt", "--check", "rough.bzi", "--json"], 1);
    assert_eq!(
        cli(dir, &["fmt", "rough.bzi", "--json"], 0)["files"][0]["changed"],
        true
    );
    assert_eq!(
        cli(dir, &["fmt", "rough.bzi", "--json"], 0)["files"][0]["changed"],
        false
    );
    cli(dir, &["fmt", "canonical.bzi", "--json"], 0);
    cli(
        dir,
        &["fmt", "--check", "rough.bzi", "canonical.bzi", "--json"],
        0,
    );
    assert_eq!(
        parse(&fs::read_to_string(dir.join("rough.bzi")).unwrap())
            .digest()
            .unwrap(),
        digest
    );

    for (before, after, field, expected) in [
        ("dims: [2,2,2]", "dims: [3,2,2]", "message", "12 offsets"),
        (
            "proxy: proxy",
            "proxy: missing",
            "code",
            "bzi.unknown_definition",
        ),
        (
            "proxy: proxy",
            "proxy: polished",
            "code",
            "bzi.definition_cycle",
        ),
    ] {
        fs::write(dir.join("invalid.bzi"), ROUND_TRIP.replace(before, after)).unwrap();
        let failed = cli(dir, &["check", "invalid.bzi", "--json"], 1);
        assert!(
            failed["files"][0]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| {
                    diagnostic["severity"] == "error"
                        && diagnostic[field]
                            .as_str()
                            .unwrap()
                            .to_lowercase()
                            .contains(expected)
                }),
            "{failed}"
        );
    }

    for version in ["2024-11-05", "2025-03-26"] {
        let mut server = mcp_stdio::Server::start(dir, &["--init", "--recipe", "canonical.bzi"]);
        assert_eq!(server.init(version)["protocolVersion"], version);
        server.list_tools(json!("tools"), version);
        for op in ["lattice_deform", "transfer_normals"] {
            let cli = cli(dir, &["describe", op, "--json"], 0);
            let mcp = server.call("query", json!({"action": "describe", "op": op}), false);
            assert_eq!(cli, mcp["data"]);
            let node = &cli["node_ops"][0];
            assert_eq!(node["name"], op);
            let schema = &node["schema"];
            if op == "lattice_deform" {
                assert_eq!(schema["properties"]["dims"]["items"]["minimum"], 2.0);
                assert_eq!(schema["properties"]["offsets"]["maxItems"], 216);
                assert!(
                    schema["properties"]["offsets"]["description"]
                        .as_str()
                        .unwrap()
                        .contains("ix + dims[0] * (iy + dims[1] * iz)")
                );
            } else {
                let modes = schema["$defs"]["normal_transfer_mode"]["oneOf"]
                    .as_array()
                    .unwrap();
                assert_eq!(modes[0]["properties"]["kind"]["const"], "sphere");
                assert_eq!(modes[1]["properties"]["kind"]["const"], "from_surface");
                assert!(modes[1]["properties"]["proxy"].is_object());
            }
        }
        server.finish(0);
    }
}

fn corner_normal(primitive: &Primitive, corner: usize) -> Vec3D {
    let normals = primitive.normals.as_ref().unwrap();
    let index = match normals.domain {
        AttributeDomain::Corner => corner,
        AttributeDomain::Vertex => primitive.try_vertex_index(corner).unwrap(),
        domain => panic!("unexpected shading domain: {domain:?}"),
    };
    normals.values[index].map(f64::from)
}

#[track_caller]
fn near(actual: Vec3D, expected: Vec3D, tolerance: f64) {
    assert!(
        length(sub(actual, expected)) < tolerance,
        "{actual:?} != {expected:?}"
    );
}

fn assert_outward(
    primitive: &Primitive,
    point: impl Fn(usize) -> Vec3D,
    normal: impl Fn(usize) -> Vec3D,
) {
    for first in (0..primitive.corner_count()).step_by(3) {
        let [a, b, c] = [first, first + 1, first + 2]
            .map(|corner| point(primitive.try_vertex_index(corner).unwrap()));
        let geometric = normalize(cross(sub(b, a), sub(c, a))).unwrap();
        for corner in first..first + 3 {
            let n = normal(corner);
            assert!((length(n) - 1.0).abs() < 1e-5);
            assert!(
                dot(geometric, n) > 0.0,
                "triangle {first} has {geometric:?}, corner {corner} has {n:?}"
            );
        }
    }
}

fn cavity_samples(primitive: &Primitive) -> usize {
    let mut samples = 0;
    let radius = length([0.34, 0.27, 1.5]);
    for start in (0..primitive.corner_count()).step_by(3) {
        let points = [start, start + 1, start + 2].map(|i| {
            primitive
                .positions
                .get_f64(primitive.try_vertex_index(i).unwrap())
        });
        let [a, b, c] = points;
        let geometric = normalize(cross(sub(b, a), sub(c, a))).unwrap();
        let in_cavity = points
            .iter()
            .all(|p| p[0].abs() <= 0.340001 && p[1].abs() <= 0.270001)
            && geometric[2].abs() < 1e-6;
        if in_cavity {
            for (corner, point) in points.into_iter().enumerate() {
                let expected = normalize(add(
                    mul_scalar(geometric, 0.4),
                    mul_scalar(point, -0.6 / radius),
                ))
                .unwrap();
                near(corner_normal(primitive, start + corner), expected, 1e-6);
                samples += 1;
            }
        }
    }
    samples
}

#[test]
fn staged_shading_survives_difference_bake_and_evaluated_skinning() {
    let compiled = compile(&parse(PIPELINE), &CompileOptions::default());
    let scene = &compiled.scene;
    assert_eq!(scene.mesh_instances.len(), 8);
    assert!(compiled.stats.usage.bake_compute_units > 0);
    for (stage, instance) in scene.mesh_instances.iter().enumerate() {
        for primitive in &scene[instance.mesh].primitives {
            assert_outward(
                primitive,
                |i| primitive.positions.get_f64(i),
                |c| corner_normal(primitive, c),
            );
        }
        if stage >= 5 {
            assert!(
                scene[instance.mesh]
                    .primitives
                    .iter()
                    .map(cavity_samples)
                    .sum::<usize>()
                    >= 12
            );
        }
    }

    let static_mesh = &scene[scene.mesh_instances[6].mesh];
    let instance_id = MeshInstanceId::new(7);
    let animated = &scene[instance_id];
    assert!(animated.skin.is_some());
    let mesh = &scene[animated.mesh];
    assert_eq!(mesh.primitives.len(), static_mesh.primitives.len());
    let mut pose = ScenePose::from_rest(scene).unwrap();
    let evaluator = SceneEvaluator::new();
    evaluator
        .evaluate_clip(scene, AnimationClipId::new(0), 0.5, &mut pose)
        .unwrap();
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let rotated = |[x, y, z]: Vec3D| [s * (x - y), s * (x + y), z];
    let mut seam = false;
    let mut baked = false;
    for (index, (primitive, original)) in mesh
        .primitives
        .iter()
        .zip(&static_mesh.primitives)
        .enumerate()
    {
        let normals = primitive.normals.as_ref().unwrap();
        let uv = &primitive.texcoords[0];
        let tangents = primitive.tangents.as_ref().unwrap();
        for domain in [normals.domain, uv.domain, tangents.domain] {
            assert_eq!(domain, AttributeDomain::Vertex);
        }
        let original_tangents = original.tangents.as_ref().unwrap();
        assert_eq!(original_tangents.domain, AttributeDomain::Corner);
        let TexcoordValues::Vec2(uvs) = &uv.values else {
            panic!("expected two-dimensional UVs");
        };
        let TexcoordValues::Vec2(original_uvs) = &original.texcoords[0].values else {
            panic!("expected two-dimensional UVs");
        };
        assert_eq!(primitive.corner_count(), original.corner_count());
        let material = &scene[primitive.material.unwrap()];
        baked |= material.binding(TextureRole::Occlusion).is_some();
        let weights = primitive.influences.as_ref().unwrap();
        for (c, &j) in primitive.indices.as_ref().unwrap().iter().enumerate() {
            let j = j as usize;
            let k = original.try_vertex_index(c).unwrap();
            assert_eq!(
                primitive.positions.get_f64(j),
                original.positions.get_f64(k)
            );
            assert_eq!(uvs[j], original_uvs[c]);
            assert_eq!(tangents.values[j], original_tangents.values[c]);
            near(
                normals.values[j].map(f64::from),
                corner_normal(original, c),
                1e-7,
            );
            assert_eq!(weights.row(j), Some((&[0][..], &[1.0][..])));
        }
        let mut seen = BTreeMap::new();
        for (j, normal) in normals.values.iter().enumerate() {
            let key = primitive.positions.get_f64(j).map(f64::to_bits);
            if let Some(previous) = seen.insert(key, normal) {
                seam |= length(sub(previous.map(f64::from), normal.map(f64::from))) > 1e-3;
            }
        }
        let mut frame = EvaluatedPrimitive::default();
        evaluator
            .deform_primitive(scene, &pose, instance_id, index, &mut frame)
            .unwrap();
        for (j, &normal) in normals.values.iter().enumerate() {
            near(
                frame.positions[j].map(f64::from),
                rotated(primitive.positions.get_f64(j)),
                1e-5,
            );
            near(
                frame.normals().unwrap()[j].map(f64::from),
                rotated(normal.map(f64::from)),
                1e-5,
            );
            let [x, y, z, sign] = frame.tangents().unwrap()[j];
            assert!(
                dot(
                    [f64::from(x), f64::from(y), f64::from(z)],
                    frame.normals().unwrap()[j].map(f64::from)
                )
                .abs()
                    < 1e-5
            );
            assert_eq!(sign, tangents.values[j][3]);
        }
        assert_outward(
            primitive,
            |i| frame.positions[i].map(f64::from),
            |c| frame.normals().unwrap()[primitive.try_vertex_index(c).unwrap()].map(f64::from),
        );
    }
    assert!(
        seam,
        "the fixture must have duplicated positions with distinct normals"
    );
    assert!(baked, "the fixture must run cavity AO and use its texture");
}

#[test]
fn ovoid_transfer_matches_ellipsoid_gradient_in_toon_preview() {
    let mut options = CompileOptions::default();
    options.smooth_angle_deg = 0.0;
    let head = |name, blend| {
        compile(
            &parse(&OVOID.replace("HEAD", name).replace("BLEND", blend)),
            &options,
        )
        .scene
    };
    let baseline = head("head", "1");
    let full = head("projected", "1");
    let half = head("projected", "0.5");
    let original = &baseline.meshes[0].primitives[0];
    let mut cage = make_sphere(1.0, 12, 8).unwrap();
    cage.transform(&baozi::model::math::scale([0.84, 1.15, 0.69]))
        .unwrap();
    let cage = make_deform(
        &cage,
        DeformKind::Taper {
            axis: Axis::Y,
            scale_start: [0.4, 0.82],
            scale_end: [1.08, 1.45],
        },
        None,
        &mut ModelLedger::new(&Default::default()),
        None,
    )
    .unwrap();
    let mut parent_normals = Vec::new();
    for (face, polygon) in cage.faces.iter().enumerate() {
        let triangles = cage.triangulate_face(FaceId(face as u32)).unwrap();
        let mut first = vec![None; polygon.corners.len()];
        let start = parent_normals.len();
        for (triangle, local) in triangles.iter().enumerate() {
            for (i, &corner) in local.iter().enumerate() {
                let row = start + 3 * triangle + i;
                let vertex = original.try_vertex_index(row).unwrap();
                assert_eq!(
                    original.positions.get_f64(vertex),
                    cage.positions[polygon.corners[corner].vertex.0 as usize]
                );
                parent_normals
                    .push(*first[corner].get_or_insert_with(|| corner_normal(original, row)));
            }
        }
    }
    for (scene, blend) in [(&full, 1.0), (&half, 0.5)] {
        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(primitive.positions, original.positions);
        assert_eq!(primitive.indices, original.indices);
        assert_eq!(parent_normals.len(), primitive.corner_count());
        for (corner, &source_normal) in parent_normals.iter().enumerate() {
            let point = primitive
                .positions
                .get_f64(primitive.try_vertex_index(corner).unwrap());
            let gradient = normalize(std::array::from_fn(|i| {
                point[i] / [0.84_f64, 1.15, 0.69][i].powi(2)
            }))
            .unwrap();
            let expected = normalize(add(
                mul_scalar(source_normal, 1.0 - blend),
                mul_scalar(gradient, blend),
            ))
            .unwrap();
            near(corner_normal(primitive, corner), expected, 1e-5);
        }
    }
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(192)
        .with_height(192)
        .with_mode(PreviewMode::Shaded)
        .with_shading_style(ShadingStyle::Toon)
        .with_show_grid(false)
        .with_show_overlay(false);
    let before = render_scene_preview(&baseline, &config, None).unwrap();
    let pixel = |image: &PreviewImage, x: usize, y: usize| -> [u8; 4] {
        let index = 4 * (y * image.width as usize + x);
        image.rgba[index..index + 4].try_into().unwrap()
    };
    let after = [half, full].map(|scene| render_scene_preview(&scene, &config, None).unwrap());
    for preview in &after {
        assert_eq!(preview.report.coverage, before.report.coverage);
    }
    // Sample both sides of the cheek's diagonal at two different heights.
    for (y, left, right) in [(77, 61, 63), (84, 64, 69)] {
        let dark = pixel(&before.image, left, y);
        let bright = pixel(&before.image, right, y);
        assert_ne!(dark, pixel(&before.image, 0, y));
        assert!(bright[0].saturating_sub(dark[0]) >= 30);
        for preview in &after {
            assert_eq!(pixel(&preview.image, left, y), bright);
            assert_eq!(pixel(&preview.image, right, y), bright);
        }
    }
}
