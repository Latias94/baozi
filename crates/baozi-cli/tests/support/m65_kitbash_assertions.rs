use std::fs;
use std::path::Path;
use std::process::Command;

use baozi::formats::gltf::GltfStrictPreset;
use baozi::scene::{NodeId, TopologyKind};
use baozi::{ImportMode, Importer, Scene};
use serde_json::Value;

use super::{Kitbash, WORLD_ERROR, neural_mesh};

#[track_caller]
pub(super) fn verify_cleanup(reports: &Value) {
    let reports = reports.as_array().expect("cleanup reports");
    assert_eq!(reports.len(), 1, "{reports:?}");
    let report = &reports[0];
    assert_eq!(report["logical_ref"], "neural_statue.glb");
    assert_eq!(report["def_name"], "cleaned");
    assert_eq!(
        report["adapter_tag"],
        baozi::model_cleanup::CLEANUP_ADAPTER_TAG
    );
    let steps = report["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 5);
    let [remove, weld, repair, simplify, normals] = steps.as_slice() else {
        unreachable!()
    };
    assert_eq!(remove["step_name"], "remove_degenerates");
    assert_eq!(remove["status"], "applied");
    let total = neural_mesh::SHELL_TRIANGLES + neural_mesh::PATCH_TRIANGLES;
    assert_eq!(remove["triangles_before"], total + 1);
    assert_eq!(remove["triangles_after"], total);
    assert_eq!(weld["step_name"], "weld_vertices");
    assert_eq!(repair["step_name"], "fix_infacing_normals");
    assert_eq!(repair["status"], "partial");
    for code in [
        "fix_normals.skipped_non_manifold",
        "fix_normals.skipped_open_shell",
    ] {
        assert!(
            repair["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| {
                    diagnostic["code"] == code
                        && diagnostic["severity"] == "warning"
                        && diagnostic["source_mesh"] == 0
                }),
            "{repair}"
        );
    }
    assert_eq!(simplify["step_name"], "simplify");
    assert_eq!(simplify["status"], "partial");
    assert_eq!(simplify["triangles_before"], total);
    let after = simplify["triangles_after"].as_u64().unwrap() as usize;
    assert!(after > neural_mesh::PATCH_TRIANGLES);
    assert!(
        after - neural_mesh::PATCH_TRIANGLES <= neural_mesh::SHELL_TRIANGLES * 3 / 4,
        "closed shells should materially shrink while primitive 1 is skipped: {simplify}"
    );
    assert!(
        simplify["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| {
                diagnostic["code"] == "simplify_mesh.non_manifold"
                    && diagnostic["severity"] == "warning"
                    && diagnostic["source_mesh"] == 0
                    && diagnostic["source_primitive"] == 1
            }),
        "{simplify}"
    );
    assert_eq!(normals["step_name"], "recompute_normals");
}

#[track_caller]
pub(super) fn pngs(kit: &Kitbash, directory: &str) {
    let entries = fs::read_dir(kit.root.join(directory))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".png"))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(entries, ["normals.png".into(), "shaded.png".into()].into());
    let normals = kit.read(&format!("{directory}/normals.png"));
    let shaded = kit.read(&format!("{directory}/shaded.png"));
    for data in [&normals, &shaded] {
        assert!(data.starts_with(b"\x89PNG\r\n\x1a\n") && data.len() > 1024);
    }
    assert_ne!(normals, shaded);
}

#[track_caller]
pub(super) fn strict_glb(kit: &Kitbash, filename: &str) -> Scene {
    let path = kit.root.join(filename);
    Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(GltfStrictPreset::KhronosValidator)
        .read_file(&path)
        .unwrap_or_else(|error| panic!("strict readback of {filename}: {error}"))
        .scene
}

pub(super) fn glb_document(bytes: &[u8]) -> Value {
    assert_eq!(&bytes[..4], b"glTF");
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    serde_json::from_slice(&bytes[20..20 + size]).unwrap()
}

#[track_caller]
pub(super) fn verify_exports(kit: &Kitbash, receipt: &Value, glb: &str, usdz: &str) -> Scene {
    let exports = receipt["data"]["exports"].as_array().unwrap();
    let export = |path| {
        let name = Path::new(path).file_name().unwrap().to_str().unwrap();
        exports
            .iter()
            .find(|export| export["filename"] == name)
            .unwrap()
    };
    assert!(export(glb)["loss_occurred"].is_boolean());
    assert_eq!(export(usdz)["loss_occurred"], true);
    assert!(
        !receipt["new_findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| { finding["code"] == "gltf.emissive_range" })
    );

    let doc = glb_document(&kit.read(glb));
    assert!(
        doc["bufferViews"]
            .as_array()
            .unwrap()
            .iter()
            .any(|view| { view["extensions"]["EXT_meshopt_compression"].is_object() })
    );
    let materials = doc["materials"].as_array().unwrap();
    let material = materials
        .iter()
        .find(|material| material["name"] == "trim")
        .unwrap_or_else(|| panic!("missing trim material: {materials:?}"));
    assert_eq!(material["emissiveFactor"][2], 1.0);
    assert_eq!(
        material["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"],
        4.0
    );
    match Command::new("usdchecker").arg(kit.root.join(usdz)).output() {
        Ok(result) => assert!(
            result.status.success(),
            "usdchecker: {}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => panic!("run usdchecker: {error}"),
    }
    let package = kit.read(usdz);
    assert_eq!(&package[..4], b"PK\x03\x04");
    assert_eq!(
        &package[8..10],
        &[0, 0],
        "the USD stage is stored without ZIP compression"
    );
    let usd = Importer::default()
        .read_file(kit.root.join(usdz))
        .unwrap()
        .scene;
    let gltf = strict_glb(kit, glb);
    assert_geometry_close(&gltf, &usd);
    gltf
}

fn is_within(scene: &Scene, mut current: Option<NodeId>, name: &str) -> bool {
    while let Some(id) = current {
        let node = &scene[id];
        if node.name.as_deref() == Some(name) {
            return true;
        }
        current = node.parent;
    }
    false
}

pub(super) fn statue_triangle_counts(scene: &Scene) -> [usize; 2] {
    let counts: Vec<_> = scene
        .mesh_instances_iter()
        .filter(|(_, instance)| is_within(scene, Some(instance.node), "Neural scan"))
        .flat_map(|(_, instance)| &scene[instance.mesh].primitives)
        .map(|primitive| {
            assert_eq!(primitive.topology, TopologyKind::Triangles);
            primitive.face_count()
        })
        .collect();
    counts
        .try_into()
        .expect("expected two Neural scan primitives")
}

fn world_vertices(scene: &Scene, within: Option<&str>) -> Vec<[f64; 3]> {
    scene
        .placements(&scene.compute_world_transforms())
        .filter(|placement| within.is_none_or(|name| is_within(scene, placement.node, name)))
        .flat_map(|placement| {
            scene[placement.mesh]
                .primitives
                .iter()
                .flat_map(move |primitive| {
                    (0..primitive.positions.len()).map(move |i| {
                        placement
                            .transform
                            .transform_point3_f64(primitive.positions.get_f64(i))
                    })
                })
        })
        .collect()
}

#[track_caller]
pub(super) fn assert_geometry_close(first: &Scene, second: &Scene) {
    let first = world_vertices(first, None);
    let second = world_vertices(second, None);
    assert!(!first.is_empty() && !second.is_empty());
    for (source, destination) in [(&first, &second), (&second, &first)] {
        for point in source {
            assert!(
                destination
                    .iter()
                    .any(|other| (0..3)
                        .all(|axis| { (point[axis] - other[axis]).abs() <= WORLD_ERROR })),
                "No readback point within {WORLD_ERROR} m of {point:?}"
            );
        }
    }
}

pub(super) fn bounds(scene: &Scene, within: &str) -> ([f64; 3], [f64; 3]) {
    let points = world_vertices(scene, Some(within));
    assert!(!points.is_empty(), "no geometry under {within}");
    points.into_iter().fold(
        ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]),
        |(min, max), point| {
            (
                std::array::from_fn(|axis| min[axis].min(point[axis])),
                std::array::from_fn(|axis| max[axis].max(point[axis])),
            )
        },
    )
}

#[track_caller]
pub(super) fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= WORLD_ERROR,
        "{actual} differs from {expected}"
    );
}

pub(super) fn verify_statue(scene: &Scene, lug_count: usize, with_crown: bool) {
    let (min, max) = bounds(scene, "Neural scan");
    close(min[1], 0.26 + 0.001);
    close(max[1] - min[1], 1.5);
    assert!(
        max[0] - min[0] < 1.0,
        "outside expected scan bounds: {min:?} to {max:?}"
    );
    assert!(world_vertices(scene, Some("collider")).is_empty());
    assert_eq!(!world_vertices(scene, Some("crown")).is_empty(), with_crown);
    let names: std::collections::BTreeSet<_> = scene
        .nodes
        .iter()
        .filter_map(|node| node.name.as_deref())
        .filter(|name| name.starts_with("lug_"))
        .collect();
    assert_eq!(names.len(), lug_count, "placed lugs: {names:?}");
    let step = 360.0 / lug_count as f64;
    let mut angles = Vec::new();
    for i in 0..lug_count {
        let (min, max) = bounds(scene, &format!("lug_{i}"));
        let [x, y, z] = std::array::from_fn(|axis| (min[axis] + max[axis]) / 2.0);
        let theta = (step * i as f64).to_radians();
        close(x, 0.71 * theta.cos());
        close(y, 0.301);
        close(z, 0.71 * theta.sin());
        close(x.hypot(z), 0.71);
        angles.push(z.atan2(x).to_degrees());
    }
    for i in 0..lug_count {
        let spacing = (angles[(i + 1) % lug_count] - angles[i]).rem_euclid(360.0);
        assert!(
            (spacing - step).abs() < 0.01,
            "lug {i}: {spacing} vs {step} degrees"
        );
    }
}
