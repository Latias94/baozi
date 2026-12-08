use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use baozi::formats::gltf::GltfStrictPreset;
use baozi::scene::{NodeId, Primitive, TopologyKind};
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

fn statue_primitives(scene: &Scene) -> [&Primitive; 2] {
    let primitives: Vec<_> = scene
        .mesh_instances_iter()
        .filter(|(_, instance)| is_within(scene, Some(instance.node), "Neural scan"))
        .flat_map(|(_, instance)| &scene[instance.mesh].primitives)
        .collect();
    let primitives: [&Primitive; 2] = primitives
        .try_into()
        .expect("expected two Neural scan primitives");
    assert!(
        primitives
            .iter()
            .all(|primitive| primitive.topology == TopologyKind::Triangles)
    );
    primitives
}

pub(super) fn statue_triangle_counts(scene: &Scene) -> [usize; 2] {
    statue_primitives(scene).map(Primitive::face_count)
}

type VertexKey = [u64; 3];
type EdgeIncidence = BTreeMap<[VertexKey; 2], Vec<(usize, bool)>>;

fn geometric_edges(primitive: &Primitive) -> (EdgeIncidence, Vec<f64>) {
    // Export may split one geometric vertex at normal seams. Recover adjacency by position.
    let position = |index| primitive.positions.get_f64(index);
    let mut edges: EdgeIncidence = BTreeMap::new();
    let mut volumes = Vec::new();
    for face in 0..primitive.face_count() {
        let points = [0, 1, 2].map(|corner| position(primitive.vertex_index(face * 3 + corner)));
        let [a, b, c] = points.map(|point| point.map(|n| (n + 0.0).to_bits()));
        for (from, to) in [(a, b), (b, c), (c, a)] {
            assert_ne!(from, to, "collapsed edge on face {face}");
            edges
                .entry([from.min(to), from.max(to)])
                .or_default()
                .push((face, from < to));
        }
        let [[ax, ay, az], [bx, by, bz], [cx, cy, cz]] = points;
        volumes
            .push(ax * (by * cz - bz * cy) + ay * (bz * cx - bx * cz) + az * (bx * cy - by * cx));
    }
    (edges, volumes)
}

pub(super) fn verify_statue_topology(source: &Scene, scene: &Scene) {
    let [shell, patch] = statue_primitives(scene);
    let (edges, volumes) = geometric_edges(shell);
    let mut neighbors = vec![Vec::new(); volumes.len()];
    for (edge, faces) in edges {
        let &[(face, forward), (other, reverse)] = faces.as_slice() else {
            panic!(
                "closed shell edge {edge:?} has {} incident faces",
                faces.len()
            );
        };
        assert_ne!(forward, reverse, "inconsistent winding at {edge:?}");
        neighbors[face].push(other);
        neighbors[other].push(face);
    }
    let mut visited = vec![false; volumes.len()];
    let mut components = 0;
    for start in 0..volumes.len() {
        if visited[start] {
            continue;
        }
        components += 1;
        let mut volume = 0.0;
        let mut pending = vec![start];
        while let Some(face) = pending.pop() {
            if !std::mem::replace(&mut visited[face], true) {
                volume += volumes[face] / 6.0;
                pending.extend(&neighbors[face]);
            }
        }
        assert!(
            volume > 0.0,
            "closed component {components} has signed volume {volume}"
        );
    }
    assert_eq!(
        components, 2,
        "expected the main shell and the separate tetrahedron"
    );

    let [_, source_patch] = statue_primitives(source);
    let expected = shared_patch_edge(source_patch);
    let actual = shared_patch_edge(patch);
    for (expected, actual) in expected
        .into_iter()
        .flatten()
        .zip(actual.into_iter().flatten())
    {
        close(actual, expected);
    }
}

fn shared_patch_edge(patch: &Primitive) -> [[f64; 3]; 2] {
    let (edges, _) = geometric_edges(patch);
    let non_manifold: Vec<_> = edges.iter().filter(|(_, faces)| faces.len() > 2).collect();
    let [(edge, faces)] = non_manifold.as_slice() else {
        panic!(
            "expected one non-manifold edge, found {}",
            non_manifold.len()
        );
    };
    assert_eq!(
        faces.len(),
        3,
        "three faces must still meet at the shared edge"
    );
    // Compare the endpoints in patch-relative coordinates because the statue is fit to bounds.
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for index in 0..patch.positions.len() {
        for (axis, value) in patch.positions.get_f64(index).into_iter().enumerate() {
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
    }
    let mut endpoints = edge.map(|point| {
        std::array::from_fn(|axis| {
            (f64::from_bits(point[axis]) - min[axis]) / (max[axis] - min[axis])
        })
    });
    endpoints.sort_by(|first, second| first[0].total_cmp(&second[0]));
    endpoints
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
    let step = 360.0 / lug_count as f64;
    let centers: Vec<[f64; 3]> = if !names.is_empty() {
        assert_eq!(names.len(), lug_count, "placed lugs: {names:?}");
        (0..lug_count)
            .map(|i| {
                let (min, max) = bounds(scene, &format!("lug_{i}"));
                std::array::from_fn(|axis| (min[axis] + max[axis]) / 2.0)
            })
            .collect()
    } else {
        batched_trim_lug_centers(scene, lug_count)
    };
    let mut angles = Vec::new();
    for (i, [x, y, z]) in centers.into_iter().enumerate() {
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

fn batched_trim_lug_centers(scene: &Scene, expected_lugs: usize) -> Vec<[f64; 3]> {
    let trim = scene
        .materials_iter()
        .find_map(|(id, mat)| (mat.name.as_deref() == Some("trim")).then_some(id))
        .expect("trim material present");
    let transforms = scene.compute_world_transforms();
    let mut points = Vec::new();
    let mut adj: Vec<Vec<usize>> = Vec::new();
    let mut trim_draws = 0usize;
    for placement in scene.placements(&transforms) {
        for primitive in &scene[placement.mesh].primitives {
            if primitive.material != Some(trim) {
                continue;
            }
            trim_draws += 1;
            let base = points.len();
            for i in 0..primitive.positions.len() {
                points.push(
                    placement
                        .transform
                        .transform_point3_f64(primitive.positions.get_f64(i)),
                );
                adj.push(Vec::new());
            }
            let triangles: Vec<usize> = match &primitive.indices {
                Some(indices) => indices.iter().map(|&idx| base + idx as usize).collect(),
                None => (base..points.len()).collect(),
            };
            for &[a, b, c] in triangles.as_chunks::<3>().0 {
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    adj[u].push(v);
                    adj[v].push(u);
                }
            }
        }
    }
    assert_eq!(trim_draws, 1, "trim lugs should batch into 1 draw call");
    // Weld identical quantized positions so split-normal corners stay in one component.
    let mut key_map: BTreeMap<[i64; 3], usize> = BTreeMap::new();
    for (idx, p) in points.iter().enumerate() {
        let key = p.map(|v| (v * 1e5).round() as i64);
        if let Some(&first) = key_map.get(&key) {
            adj[first].push(idx);
            adj[idx].push(first);
        } else {
            key_map.insert(key, idx);
        }
    }
    let mut visited = vec![false; points.len()];
    let mut centers = Vec::new();
    for start in 0..points.len() {
        if visited[start] {
            continue;
        }
        let mut stack = vec![start];
        visited[start] = true;
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        while let Some(v) = stack.pop() {
            let p = points[v];
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
            for &next in &adj[v] {
                if !visited[next] {
                    visited[next] = true;
                    stack.push(next);
                }
            }
        }
        centers.push(std::array::from_fn(|axis| (min[axis] + max[axis]) / 2.0));
    }
    assert_eq!(
        centers.len(),
        expected_lugs,
        "batched trim lug components: {centers:?}"
    );
    centers.sort_by(|a, b| {
        let ta = a[2].atan2(a[0]).rem_euclid(std::f64::consts::TAU);
        let tb = b[2].atan2(b[0]).rem_euclid(std::f64::consts::TAU);
        ta.total_cmp(&tb)
    });
    centers
}
