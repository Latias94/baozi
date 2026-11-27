use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::Value;

struct Corpus(PathBuf);

impl Corpus {
    fn empty() -> Self {
        let root = std::env::temp_dir().join(format!(
            "baozi-comparison-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn new() -> Self {
        let corpus = Self::empty();
        let python = std::env::var_os("BAOZI_WORKLOAD_PYTHON")
            .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
        let status = Command::new(python)
            .arg(
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../scripts/generate_asset_workloads.py"),
            )
            .arg("--comparison")
            .arg("--output-dir")
            .arg(&corpus.0)
            .status()
            .expect("Python corpus generator starts");
        assert!(status.success(), "corpus generation succeeds");
        corpus
    }
}

impl Drop for Corpus {
    fn drop(&mut self) {
        // This exact directory was exclusively created by this test.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn probe(
    root: &Path,
    stage: &str,
    io: &str,
    asset: &str,
    fields: &str,
    normals: &str,
) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_baozi-asset-consumer"))
        .arg(root)
        .args([
            asset,
            "--comparison",
            stage,
            "--io-mode",
            io,
            "--fields",
            fields,
            "--normals",
            normals,
        ])
        .output()
        .expect("comparison worker starts")
}

fn run(root: &Path, stage: &str, io: &str, asset: &str, fields: &str, normals: &str) -> Value {
    let output = probe(root, stage, io, asset, fields, normals);
    assert!(
        output.status.success(),
        "{stage}/{io}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("one JSON observation")
}

#[test]
fn asset_cli_confines_primary_paths_to_the_requested_root() {
    let corpus = Corpus::empty();
    let root = corpus.0.join("root");
    std::fs::create_dir(&root).unwrap();
    let triangle = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let outside = corpus.0.join("outside.obj");
    std::fs::write(&outside, triangle).unwrap();
    std::fs::write(root.join("inside.obj"), triangle).unwrap();

    let load = |path: &Path| {
        Command::new(env!("CARGO_BIN_EXE_baozi-asset-consumer"))
            .arg(&root)
            .arg(path)
            .output()
            .unwrap()
    };
    let inside = load(Path::new("inside.obj"));
    assert!(inside.status.success(), "{inside:?}");
    let result: Value = serde_json::from_slice(&inside.stdout).unwrap();
    assert_eq!(result["primitives"], 1);

    let escapes = [
        (Path::new("../outside.obj"), "traverses above its root"),
        (outside.as_path(), "outside the filesystem root"),
    ];
    #[cfg(unix)]
    let escapes = {
        std::os::unix::fs::symlink(&outside, root.join("link.obj")).unwrap();
        escapes
            .into_iter()
            .chain([(Path::new("link.obj"), "outside the filesystem root")])
    };
    for (asset, diagnostic) in escapes {
        let output = load(asset);
        assert!(!output.status.success(), "{asset:?} must be rejected");
        assert!(output.stdout.is_empty(), "{asset:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{asset:?}: {output:?}"
        );
    }
}

fn write_width_fixture(
    root: &Path,
    asset: &str,
    position: &str,
    normal: Option<&str>,
    uv: Option<&str>,
) {
    let mut source = format!(
        "ply\nformat ascii 1.0\nelement vertex 3\nproperty {position} x\nproperty {position} y\nproperty {position} z\n"
    );
    if let Some(normal) = normal {
        for component in ["nx", "ny", "nz"] {
            source.push_str(&format!("property {normal} {component}\n"));
        }
    }
    if let Some(uv) = uv {
        source.push_str(&format!("property {uv} s\nproperty {uv} t\n"));
    }
    source.push_str("element face 1\nproperty list uchar int vertex_indices\nend_header\n");
    for (position, uv_tuple) in [("0 0 0", "0 0"), ("1 0 0", "1 0"), ("0 1 0", "0 1")] {
        source.push_str(position);
        if normal.is_some() {
            source.push_str(" 0 0 1");
        }
        if uv.is_some() {
            source.push(' ');
            source.push_str(uv_tuple);
        }
        source.push('\n');
    }
    source.push_str("3 0 1 2\n");
    std::fs::write(root.join(asset), source).unwrap();
}

#[test]
fn mixed_retained_selected_fields_are_ineligible_at_every_public_endpoint() {
    let corpus = Corpus::empty();
    for (asset, normal, uv, mixed_fields) in [
        ("mixed-normal.ply", Some("float"), None, "position-normal"),
        ("mixed-uv.ply", None, Some("double"), "position-normal-uv0"),
    ] {
        // The public scene retains both normals and UVs as F32, even for double PLY properties.
        write_width_fixture(&corpus.0, asset, "double", normal, uv);
        for stage in ["import", "prepare", "extract", "pipeline"] {
            let position = run(&corpus.0, stage, "memory", asset, "position", "missing");
            assert_eq!(position["status"], "success");
            assert_eq!(position["scalar_bytes"], 8);
            if normal.is_none() {
                let without_uv = run(
                    &corpus.0,
                    stage,
                    "memory",
                    asset,
                    "position-normal",
                    "missing",
                );
                assert_eq!(without_uv["status"], "success");
                assert_eq!(without_uv["scalar_bytes"], 8);
            }
            let output = probe(&corpus.0, stage, "memory", asset, mixed_fields, "missing");
            assert!(
                !output.status.success(),
                "{asset}/{stage} must be ineligible"
            );
            let rejected: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(rejected["schema"], "baozi-assimp-observation/v1");
            assert_eq!(rejected["stage"], stage);
            assert_eq!(rejected["fields"], mixed_fields);
            assert_eq!(rejected["normal_policy"], "missing");
            assert_eq!(rejected["status"], "unsupported");
            assert_eq!(rejected["failure_stage"], "observe");
            assert!(
                rejected["diagnostic"]
                    .as_str()
                    .unwrap()
                    .contains("mixed source widths")
            );
            assert!(rejected["scalar_bytes"].is_null());
            assert!(rejected["stage_ns"].is_null());
            assert!(rejected["observation"].is_null());
            assert!(rejected["output"].is_null());
        }
    }
}

#[test]
fn uniform_retained_width_survives_missing_normal_generation_at_every_public_endpoint() {
    let corpus = Corpus::empty();
    for (position, normal, uv, scalar_bytes) in [
        ("float", None, Some("float"), 4),
        ("float", Some("double"), Some("double"), 4),
        ("double", None, None, 8),
    ] {
        let asset = format!("{position}-{}.ply", normal.is_some());
        write_width_fixture(&corpus.0, &asset, position, normal, uv);
        let fields = if uv.is_some() {
            "position-normal-uv0"
        } else {
            "position-normal"
        };
        for stage in ["import", "prepare", "extract", "pipeline"] {
            let result = run(&corpus.0, stage, "file", &asset, fields, "missing");
            assert_eq!(result["status"], "success");
            assert_eq!(result["scalar_bytes"], scalar_bytes);
            assert_eq!(result["output_scalar_bytes"], 8);
            assert_eq!(result["observation_scalar_bytes"], 8);
            assert!(result["computation_scalar_bytes"].is_null());
            assert_eq!(
                result["observation"]["normal_bounds"].is_null(),
                stage == "import" && normal.is_none()
            );
            assert_eq!(
                result["observation"]["uv0_bounds"],
                uv.map(|_| serde_json::json!([[0.0, 0.0], [1.0, 1.0]]))
                    .unwrap_or(Value::Null)
            );
            assert_eq!(
                result["output"].is_null(),
                matches!(stage, "import" | "prepare")
            );
        }
    }
}

#[test]
fn every_endpoint_has_its_own_output_lifetime_and_no_hidden_conversion() {
    let corpus = Corpus::new();
    for io in ["memory", "file"] {
        for stage in ["import", "prepare", "extract", "pipeline"] {
            let result = run(
                &corpus.0,
                stage,
                io,
                "obj-grid-2.obj",
                "position-normal-uv0",
                "preserve",
            );
            assert_eq!(result["schema"], "baozi-assimp-observation/v1");
            assert_eq!(result["stage"], stage);
            assert_eq!(result["io_mode"], io);
            assert_eq!(result["status"], "success");
            assert_eq!(result["uv_convention"], "source");
            assert!(result["import_work"].is_null());
            assert_eq!(result["import_budget_enforced"], false);
            assert_eq!(
                result["observation"]["bounds"],
                serde_json::json!([[0.0, 0.0, 0.0], [2.0, 2.0, 0.0]])
            );
            assert_eq!(result["observation"]["tuples"], 24);
            assert_eq!(result["observation"]["area"], 4.0);
            assert_eq!(
                result["output"].is_null(),
                matches!(stage, "import" | "prepare")
            );
            assert!(result["stage_ns"].as_u64().unwrap() > 0);
        }
    }
}

#[test]
fn import_does_not_generate_unrequested_missing_normals() {
    let corpus = Corpus::new();
    let imported = run(
        &corpus.0,
        "import",
        "memory",
        "obj-repeated-1.obj",
        "position-normal",
        "missing",
    );
    assert!(imported["observation"]["normal_bounds"].is_null());
    let prepared = run(
        &corpus.0,
        "prepare",
        "memory",
        "obj-repeated-1.obj",
        "position-normal",
        "missing",
    );
    assert_eq!(
        prepared["observation"]["normal_bounds"],
        serde_json::json!([[0.0, 0.0, 1.0], [0.0, 0.0, 1.0]])
    );
}

#[test]
fn non_triangle_polygon_faces_strips_and_fans_are_not_comparable() {
    let corpus = Corpus::empty();
    std::fs::write(
        corpus.0.join("quad.obj"),
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n",
    )
    .unwrap();
    for (asset, mode) in [("strip.gltf", 5), ("fan.gltf", 6)] {
        let document = serde_json::json!({
            "asset": {"version": "2.0"},
            "buffers": [{
                "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA",
                "byteLength": 36
            }],
            "bufferViews": [{"buffer": 0, "byteLength": 36}],
            "accessors": [{
                "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0, 0, 0], "max": [1, 1, 0]
            }],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "mode": mode}]}],
            "nodes": [{"mesh": 0}], "scenes": [{"nodes": [0]}], "scene": 0
        });
        std::fs::write(corpus.0.join(asset), document.to_string()).unwrap();
    }
    for stage in ["import", "prepare", "extract", "pipeline"] {
        for asset in ["quad.obj", "strip.gltf", "fan.gltf"] {
            assert_ineligible(&corpus.0, asset, stage, "triangle lists");
        }
    }
}

#[test]
fn generated_normals_smooth_below_175_degrees_but_not_above() {
    use baozi_asset_consumer::comparison::{Fields, Options, Stage, measure_file};

    let corpus = Corpus::empty();
    for angle in [170.0_f64, 176.0] {
        let (sine, cosine) = angle.to_radians().sin_cos();
        let source = format!(
            "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\n\
             property float z\nelement face 2\nproperty list uchar int vertex_indices\nend_header\n\
             0 0 0\n1 0 0\n0 1 0\n0 {} {sine}\n3 0 1 2\n3 1 0 3\n",
            -cosine
        );
        let asset = "crease.ply";
        std::fs::write(corpus.0.join(asset), source).unwrap();
        let output = measure_file(
            &corpus.0,
            asset,
            Options {
                stage: Stage::Pipeline,
                fields: Fields::PositionNormal,
                generate_missing_normals: true,
                ..Options::default()
            },
        )
        .unwrap()
        .output
        .unwrap();
        let normals = output.draws[0].normals.as_ref().unwrap();
        assert_eq!(normals.len(), 6);
        assert_eq!(normals[2], [0.0, 0.0, 1.0]);
        if angle < 175.0 {
            let (half_sine, half_cosine) = (angle.to_radians() / 2.0).sin_cos();
            for index in [0, 1, 3, 4] {
                let [x, y, z] = normals[index];
                assert!(
                    x.abs() < 1.0e-6
                        && (y - half_sine).abs() < 1.0e-6
                        && (z - half_cosine).abs() < 1.0e-6,
                    "{angle}° at corner {index}: {:?}",
                    normals[index]
                );
            }
        } else {
            assert_eq!(&normals[..3], &[[0.0, 0.0, 1.0]; 3]);
            assert!((normals[3][2] - cosine).abs() < 1.0e-6);
        }
    }
}

fn assert_ineligible(root: &Path, asset: &str, stage: &str, diagnostic: &str) {
    let output = probe(root, stage, "file", asset, "position", "preserve");
    assert!(!output.status.success(), "{asset}/{stage} must be rejected");
    let rejected: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rejected["schema"], "baozi-assimp-observation/v1");
    assert_eq!(rejected["status"], "unsupported", "{asset}: {rejected}");
    assert_eq!(
        rejected["failure_stage"],
        if stage == "import" {
            "observe"
        } else {
            "prepare"
        }
    );
    assert!(
        rejected["diagnostic"]
            .as_str()
            .unwrap()
            .contains(diagnostic)
    );
    for field in ["stage_ns", "observation", "output"] {
        assert!(rejected[field].is_null(), "{asset}/{stage}: {field}");
    }
}

#[test]
fn fixed_geometry_comparison_rejects_assets_requiring_additional_capabilities() {
    let corpus = Corpus::empty();
    let upstream = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/upstream/Models");
    for (model, buffer) in [
        ("RiggedSimple", "RiggedSimple0.bin"),
        ("AnimatedMorphCube", "AnimatedMorphCube.bin"),
    ] {
        let source = upstream.join(model).join("glTF");
        let mut document: Value =
            serde_json::from_slice(&std::fs::read(source.join(format!("{model}.gltf"))).unwrap())
                .unwrap();
        assert!(
            document
                .as_object_mut()
                .unwrap()
                .remove("animations")
                .is_some()
        );
        std::fs::copy(source.join(buffer), corpus.0.join(buffer)).unwrap();
        std::fs::write(
            corpus.0.join(format!("{model}-static.gltf")),
            serde_json::to_vec(&document).unwrap(),
        )
        .unwrap();
    }
    for stage in ["import", "prepare", "extract", "pipeline"] {
        for (root, asset, diagnostic) in [
            (
                &upstream,
                "RiggedSimple/glTF/RiggedSimple.gltf",
                "animation",
            ),
            (&upstream, "BoxTextured/glTF/BoxTextured.gltf", "image"),
            (&corpus.0, "RiggedSimple-static.gltf", "skin"),
            (&corpus.0, "AnimatedMorphCube-static.gltf", "morph"),
        ] {
            assert_ineligible(root, asset, stage, diagnostic);
        }
    }
}

#[test]
fn file_import_resolves_a_relative_sidecar_from_its_scoped_root() {
    let corpus = Corpus::empty();
    let asset = "nested/triangle.gltf";
    std::fs::create_dir(corpus.0.join("nested")).unwrap();
    let bytes: Vec<u8> = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    std::fs::write(corpus.0.join("positions.bin"), bytes).unwrap();
    let document = serde_json::json!({
        "asset": {"version": "2.0"},
        "buffers": [{"uri": "../positions.bin", "byteLength": 36}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "accessors": [{
            "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0, 0, 0], "max": [1, 1, 0]
        }],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "nodes": [{"mesh": 0}], "scenes": [{"nodes": [0]}], "scene": 0
    });
    std::fs::write(corpus.0.join(asset), document.to_string()).unwrap();

    let file = run(&corpus.0, "import", "file", asset, "position", "preserve");
    assert_eq!(file["observation"]["area"], 0.5);

    let profiled = Command::new(env!("CARGO_BIN_EXE_baozi-asset-consumer"))
        .arg(&corpus.0)
        .arg(asset)
        .output()
        .unwrap();
    assert!(profiled.status.success(), "{profiled:?}");
    let summary: Value = serde_json::from_slice(&profiled.stdout).unwrap();
    assert_eq!(summary["draw_vertices"], 3);

    let memory = probe(&corpus.0, "import", "memory", asset, "position", "preserve");
    assert!(!memory.status.success());
    let rejected: Value = serde_json::from_slice(&memory.stdout).unwrap();
    assert_eq!(rejected["status"], "policy_rejected");
    assert_eq!(rejected["failure_stage"], "import");
}

#[test]
fn shared_draw_definitions_and_placements_are_not_flattened() {
    let corpus = Corpus::new();
    let result = run(
        &corpus.0,
        "pipeline",
        "memory",
        "gltf-shared-8.glb",
        "position-normal-uv0",
        "preserve",
    );
    assert_eq!(result["observation"]["draws"], 8);
    assert_eq!(result["observation"]["placements"], 16);
    assert_eq!(result["observation"]["tuples"], 24);
    assert_eq!(result["observation"]["translation_x_sum"], 16.0);
    assert_eq!(
        result["observation"]["uv0_bounds"],
        serde_json::json!([[0.0, 0.0], [1.0, 1.0]])
    );
}

#[test]
fn wide_geometry_is_not_relabelled_from_its_output_width() {
    let corpus = Corpus::new();
    let result = run(
        &corpus.0,
        "pipeline",
        "memory",
        "ply-f64-neighbors.ply",
        "position",
        "preserve",
    );
    assert_eq!(result["scalar_bytes"], 8);
    assert_eq!(
        result["observation"]["bounds"][1][0].as_f64().unwrap(),
        1.0 + 2_f64.powi(-30)
    );
    assert_eq!(
        result["observation"]["area"].as_f64().unwrap(),
        2_f64.powi(-31)
    );
}

#[test]
fn owned_grid_output_matches_every_analytic_tuple_after_native_teardown() {
    use baozi_asset_consumer::comparison::{Fields, Options, Stage, measure_file};
    let corpus = Corpus::new();
    for size in [2, 128] {
        let result = measure_file(
            &corpus.0,
            &format!("obj-grid-{size}.obj"),
            Options {
                stage: Stage::Pipeline,
                fields: Fields::PositionNormalUv0,
                ..Options::default()
            },
        )
        .unwrap();
        let output = result.output.unwrap();
        assert_eq!(output.draws.len(), 1);
        let draw = &output.draws[0];
        let expected: Vec<[f64; 3]> = (0..size)
            .flat_map(|y| {
                (0..size).flat_map(move |x| {
                    let (x, y) = (f64::from(x), f64::from(y));
                    [
                        [x, y, 0.0],
                        [x + 1.0, y, 0.0],
                        [x + 1.0, y + 1.0, 0.0],
                        [x, y, 0.0],
                        [x + 1.0, y + 1.0, 0.0],
                        [x, y + 1.0, 0.0],
                    ]
                })
            })
            .collect();
        assert_eq!(draw.positions, expected);
        assert_eq!(draw.normals.as_ref().unwrap().len(), expected.len());
        assert_eq!(draw.uv0.as_ref().unwrap().len(), expected.len());
        for (index, position) in expected.iter().enumerate() {
            assert_eq!(draw.normals.as_ref().unwrap()[index], [0.0, 0.0, 1.0]);
            assert_eq!(
                draw.uv0.as_ref().unwrap()[index],
                [position[0] / f64::from(size), position[1] / f64::from(size)]
            );
        }
        assert_eq!(output.placements.len(), 1);
        assert_eq!(output.placements[0].draw, 0);
        assert_eq!(
            output.placements[0].world,
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0]
            ]
        );
    }
}

#[test]
fn wide_detached_tuple_bits_include_neighbors_and_negative_zero() {
    use baozi_asset_consumer::comparison::{Options, Stage, measure_file};
    let corpus = Corpus::new();
    let result = measure_file(
        &corpus.0,
        "ply-f64-neighbors.ply",
        Options {
            stage: Stage::Pipeline,
            ..Options::default()
        },
    )
    .unwrap();
    let positions = &result.output.as_ref().unwrap().draws[0].positions;
    assert_eq!(
        positions[0].map(f64::to_bits),
        [1.0, -0.0, 0.0].map(f64::to_bits)
    );
    assert_eq!(positions[1][0].to_bits(), (1.0 + 2_f64.powi(-30)).to_bits());
    assert_eq!(positions[2], [1.0, 1.0, 0.0]);
}

#[test]
fn wide_geometry_observation_preserves_cancelling_area_for_each_cyclic_start() {
    let corpus = Corpus::empty();
    let base = 1_i64 << 27;
    let asset = "cancelling-area.ply";
    for corner in 0..3 {
        let source = format!(
            "ply\nformat ascii 1.0\nelement vertex 3\nproperty double x\nproperty double y\nproperty double z\n\
             element face 1\nproperty list uchar int vertex_indices\nend_header\n\
             0 0 0\n{base} {} 0\n{} {base} 0\n3 {corner} {} {}\n",
            base - 1,
            base + 1,
            (corner + 1) % 3,
            (corner + 2) % 3,
        );
        std::fs::write(corpus.0.join(asset), source).unwrap();
        for stage in ["import", "prepare", "extract", "pipeline"] {
            let result = run(&corpus.0, stage, "memory", asset, "position", "preserve");
            assert_eq!(result["scalar_bytes"], 8);
            assert_eq!(
                result["observation"]["area"].as_f64(),
                Some(0.5),
                "{stage}, first corner {corner}"
            );
        }
    }
}

#[test]
fn wide_geometry_observation_keeps_large_finite_area() {
    use baozi_asset_consumer::comparison::{Options, Stage, measure_file};

    let corpus = Corpus::empty();
    let base = 2.0_f64.powi(520);
    let adjacent = base + 2.0_f64.powi(497);
    let asset = "wide-area.ply";
    let ply = |x, y| {
        format!(
            "ply\nformat ascii 1.0\nelement vertex 3\nproperty double x\nproperty double y\nproperty double z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n{base:.17e} {base:.17e} 0\n{x:.17e} {y:.17e} 0\n3 0 1 2\n"
        )
    };
    std::fs::write(corpus.0.join(asset), ply(base, adjacent)).unwrap();
    for stage in [
        Stage::Import,
        Stage::Prepare,
        Stage::Extract,
        Stage::Pipeline,
    ] {
        let result = measure_file(
            &corpus.0,
            asset,
            Options {
                stage,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(result.summary["scalar_bytes"], 8);
        assert_eq!(
            result.summary["observation"]["area"].as_f64(),
            Some(2.0_f64.powi(1016)),
            "{stage:?}"
        );
    }

    std::fs::write(corpus.0.join(asset), ply(base, 2.0 * base)).unwrap();
    let output = probe(&corpus.0, "import", "memory", asset, "position", "preserve");
    assert!(!output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["status"], "unsupported");
    assert_eq!(result["failure_stage"], "observe");
    assert!(
        result["diagnostic"]
            .as_str()
            .unwrap()
            .contains("non-finite")
    );
}

#[test]
fn rejection_keeps_the_actual_failing_phase_instead_of_requested_endpoint() {
    let corpus = Corpus::empty();
    std::fs::write(
        corpus.0.join("bad.obj"),
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 99\n",
    )
    .unwrap();
    let output = probe(
        &corpus.0, "pipeline", "memory", "bad.obj", "position", "preserve",
    );
    assert!(!output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["stage"], "pipeline");
    assert_eq!(result["failure_stage"], "import");
    assert_eq!(result["status"], "policy_rejected");
    assert!(result["output"].is_null());
}

#[test]
fn shared_output_keeps_every_uv_tuple_matrix_and_draw_reference() {
    use baozi_asset_consumer::comparison::{Fields, Options, Stage, measure_file};
    let corpus = Corpus::new();
    let result = measure_file(
        &corpus.0,
        "gltf-shared-8.glb",
        Options {
            stage: Stage::Pipeline,
            fields: Fields::PositionNormalUv0,
            ..Options::default()
        },
    )
    .unwrap();
    let output = result.output.unwrap();
    for draw in &output.draws {
        assert_eq!(
            draw.positions,
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        );
        assert_eq!(
            draw.uv0.as_ref().unwrap(),
            &[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]
        );
        assert_eq!(draw.normals.as_ref().unwrap(), &[[0.0, 0.0, 1.0]; 3]);
    }
    assert_eq!(output.placements.len(), 16);
    for (index, placement) in output.placements.iter().enumerate() {
        assert_eq!(placement.draw, index % 8);
        let x = if index < 8 { 0.0 } else { 2.0 };
        assert_eq!(
            placement.world,
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [x, 0.0, 0.0, 1.0]
            ]
        );
    }
}

#[test]
fn nonuniform_mesh_draw_ranges_keep_instance_order_after_native_teardown() {
    use baozi_asset_consumer::comparison::{Options, Stage, measure_file};

    let corpus = Corpus::empty();
    let triangle = serde_json::json!({"attributes": {"POSITION": 0}});
    let mut document = serde_json::json!({
        "asset": {"version": "2.0"},
        "buffers": [{
            "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA",
            "byteLength": 36
        }],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "accessors": [{
            "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]
        }],
        "meshes": [
            {"primitives": [triangle.clone(), triangle.clone()]},
            {"primitives": [triangle]}
        ],
        "nodes": [
            {"mesh": 1, "translation": [3.0, 0.0, 0.0]},
            {"mesh": 0, "translation": [1.0, 0.0, 0.0]},
            {"mesh": 1, "translation": [-4.0, 0.0, 0.0]}
        ],
        "scenes": [{"nodes": [0, 1, 2, 3]}],
        "scene": 0
    });
    // A selected branch without mesh placements exceeds F64 when composed in full.
    let scale = 2_f32.powi(120);
    let nodes = document["nodes"].as_array_mut().unwrap();
    nodes.extend((3..12).map(|index| {
        let mut node = serde_json::json!({"scale": [scale, scale, scale]});
        if index < 11 {
            node["children"] = serde_json::json!([index + 1]);
        }
        node
    }));
    std::fs::write(corpus.0.join("nonuniform.gltf"), document.to_string()).unwrap();
    let output = measure_file(
        &corpus.0,
        "nonuniform.gltf",
        Options {
            stage: Stage::Extract,
            ..Options::default()
        },
    )
    .unwrap()
    .output
    .unwrap();
    drop(corpus);

    assert_eq!(output.draws.len(), 3);
    for draw in &output.draws {
        assert_eq!(draw.source_scalar_bytes, 4);
        assert_eq!(
            draw.positions,
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        );
    }
    assert_eq!(output.placements.len(), 4);
    for (placement, (draw, x)) in
        output
            .placements
            .iter()
            .zip([(0, 3.0), (1, 1.0), (2, 1.0), (0, -4.0)])
    {
        assert_eq!(placement.draw, draw);
        assert_eq!(
            placement.world,
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [x, 0.0, 0.0, 1.0],
            ]
        );
    }
}

#[test]
fn shared_ancestor_placements_ignore_an_unrepresentable_branch_at_every_stage() {
    use baozi::Importer;
    use baozi_asset_consumer::comparison::{Options, Stage, measure_file};
    use serde_json::json;

    let corpus = Corpus::empty();
    let asset = "sparse-placements.gltf";
    let mut document = json!({
        "asset": {"version": "2.0"},
        "buffers": [{
            "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA",
            "byteLength": 36
        }],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "accessors": [{
            "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0, 0, 0], "max": [1, 1, 0]
        }],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "nodes": [
            {"mesh": 0, "translation": [-4, 0, 0]},
            {"mesh": 0, "translation": [2, 0, 0]}
        ],
        "scenes": [{"nodes": [2, 11]}], "scene": 0
    });
    let scale = [2_f32.powi(120); 3];
    let nodes = document["nodes"].as_array_mut().unwrap();
    nodes.extend((2..=10).map(|index| match index {
        2 => json!({"children": [3], "translation": [10, 0, 0], "scale": [2, 3, 4]}),
        10 => json!({"children": [1, 0], "translation": [2.0_f32.powi(-30), 0, 0]}),
        _ => json!({"children": [index + 1]}),
    }));
    nodes.extend((11..20).map(|index| {
        let mut node = json!({"scale": scale});
        if index < 19 {
            node["children"] = json!([index + 1]);
        }
        node
    }));

    let translations = [2.0, 14.0].map(|x| x + 2.0_f64.powi(-29));
    for extra_root in [false, true] {
        if extra_root {
            document["nodes"].as_array_mut().unwrap().push(json!({}));
            document["scenes"][0]["nodes"] = json!([2, 11, 20]);
        }
        let source = serde_json::to_vec(&document).unwrap();
        let scene = Importer::default()
            .read_bytes(asset, &source)
            .unwrap()
            .scene;
        assert_eq!(scene.nodes.len(), 20 + usize::from(extra_root));
        assert!(!scene.compute_world_transforms()[19].is_finite());
        std::fs::write(corpus.0.join(asset), source).unwrap();

        for stage in [
            Stage::Extract,
            Stage::Import,
            Stage::Prepare,
            Stage::Pipeline,
        ] {
            let result = measure_file(
                &corpus.0,
                asset,
                Options {
                    stage,
                    ..Options::default()
                },
            )
            .unwrap_or_else(|error| panic!("{stage:?}, extra root {extra_root}: {error}"));
            let observation = &result.summary["observation"];
            assert_eq!(observation["placements"], 2);
            assert_eq!(observation["area"].as_f64(), Some(0.5));
            assert_eq!(
                observation["translation_x_sum"].as_f64(),
                Some(translations.iter().sum())
            );
            assert_eq!(
                result.output.is_some(),
                matches!(stage, Stage::Extract | Stage::Pipeline)
            );
            if let Some(output) = result.output {
                assert_eq!(output.draws.len(), 1);
                assert_eq!(
                    output.draws[0].positions,
                    [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
                );
                assert_eq!(output.placements.len(), 2);
                for (placement, x) in output.placements.iter().zip(translations) {
                    assert_eq!(placement.draw, 0);
                    let expected = [
                        [2.0, 0.0, 0.0, 0.0],
                        [0.0, 3.0, 0.0, 0.0],
                        [0.0, 0.0, 4.0, 0.0],
                        [x, 0.0, 0.0, 1.0],
                    ];
                    assert_eq!(
                        placement.world.map(|column| column.map(f64::to_bits)),
                        expected.map(|column| column.map(f64::to_bits)),
                    );
                }
            }
        }
    }
}

#[test]
fn invalid_cli_policy_still_returns_one_failure_object() {
    for (flag, argument, expected) in [
        ("--io-mode", "invalid", "unknown comparison IO mode"),
        ("--max-work-units", "0", "max-work-units must be positive"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_baozi-asset-consumer"))
            .args([".", "unused.obj", "--comparison", "extract", flag, argument])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["schema"], "baozi-assimp-observation/v1");
        assert_eq!(value["stage"], "extract");
        assert_eq!(value["failure_stage"], "setup");
        assert!(value["diagnostic"].as_str().unwrap().contains(expected));
        assert!(value["observation"].is_null());
    }
}

#[test]
fn stl_ply_and_points_have_full_analytic_detached_payloads() {
    use baozi_asset_consumer::comparison::{IoMode, Options, Stage, failure, measure_file};
    let corpus = Corpus::new();
    for name in ["stl-repeated-1.stl", "ply-triangle-1.ply"] {
        let result = measure_file(
            &corpus.0,
            name,
            Options {
                stage: Stage::Pipeline,
                ..Options::default()
            },
        )
        .unwrap();
        let output = result.output.unwrap();
        assert_eq!(output.draws.len(), 1);
        assert_eq!(
            output.draws[0].positions,
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        );
        assert!(output.draws[0].normals.is_none());
        assert!(output.draws[0].uv0.is_none());
        assert_eq!(output.placements.len(), 1);
        assert_eq!(output.placements[0].draw, 0);
    }
    let expected: Vec<_> = (0..1024).map(|x| [f64::from(x), 0.0, 0.0]).collect();
    for io_mode in [IoMode::Memory, IoMode::File] {
        let options = Options {
            stage: Stage::Prepare,
            io_mode,
            ..Options::default()
        };
        let error = measure_file(&corpus.0, "ply-points-1024.ply", options).unwrap_err();
        let rejected = failure(error.as_ref(), options);
        assert_eq!(rejected["status"], "unsupported");
        assert_eq!(rejected["failure_stage"], "prepare");
        assert!(rejected["stage_ns"].is_null());
        assert!(rejected["output"].is_null());

        let result = measure_file(
            &corpus.0,
            "ply-points-1024.ply",
            Options {
                stage: Stage::Pipeline,
                ..options
            },
        )
        .unwrap();
        assert_eq!(result.summary["status"], "success");
        assert_eq!(result.summary["scalar_bytes"], 4);
        let output = result.output.unwrap();
        assert_eq!(output.draws.len(), 1);
        assert_eq!(output.draws[0].topology, baozi::scene::TopologyKind::Points);
        assert_eq!(output.draws[0].positions, expected);
        assert!(output.draws[0].normals.is_none());
        assert!(output.draws[0].uv0.is_none());
    }
}
