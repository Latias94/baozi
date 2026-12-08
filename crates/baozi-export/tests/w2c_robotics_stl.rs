#![cfg(any(feature = "format-urdf", feature = "format-mjcf"))]

use std::collections::HashMap;

use baozi_core::{
    AuthoredTransform64, CollisionRole, LogicalMesh, Material, MaterialId, Node,
    PbrMetallicRoughness, PhysicsMaterial, Primitive, Scene, SceneSpace, TopologyKind,
};
use baozi_export::{ExportMode, ExportedAssets, Exporter};

const OUTPUTS: &[&str] = &[
    #[cfg(feature = "format-urdf")]
    "model.urdf",
    #[cfg(feature = "format-mjcf")]
    "model.mjcf",
];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const TETRAHEDRON: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];

fn paint(scene: &mut Scene, base_color: [f32; 4]) -> MaterialId {
    scene.add_material(Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color,
        ..PbrMetallicRoughness::default()
    }))
}

fn fragment(patches: &[(f32, &[[usize; 3]])], material: Option<MaterialId>) -> Primitive {
    // Separate draw primitives and faces each carry their own vertex data.
    let mut positions = Vec::new();
    for &(x, triangles) in patches {
        let vertices = [
            [x, 0.0, 0.0],
            [x + 1.0, 0.0, 0.0],
            [x, 1.0, 0.0],
            [x, 0.0, 1.0],
        ];
        for triangle in triangles {
            positions.extend(triangle.map(|index| vertices[index]));
        }
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.material = material;
    primitive
}

fn attach(scene: &mut Scene, primitives: Vec<Primitive>, role: CollisionRole) {
    let root = if let Some(&root) = scene.roots.first() {
        root
    } else {
        let mut node = Node::new();
        node.name = Some("base".into());
        scene.add_root_node(node)
    };
    let mesh = scene.add_mesh(LogicalMesh::new(primitives));
    let instance = scene.add_mesh_instance(root, mesh).unwrap();
    scene[instance].collision_role = role;
}

fn scene_in_meters() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    scene
}

#[test]
fn decal_overlays_are_omitted_from_robotics_sidecars() {
    let mut scene = scene_in_meters();
    attach(
        &mut scene,
        vec![fragment(&[(0.0, &TETRAHEDRON)], None)],
        CollisionRole::SOLID_DEFAULT,
    );
    for filename in OUTPUTS {
        let exporter = Exporter::default();
        let (expected, _) = exporter.export_to_memory(filename, &scene).unwrap();
        let mut scene = scene.clone();
        attach(
            &mut scene,
            vec![fragment(&[(0.0, &TETRAHEDRON[..1])], None)],
            CollisionRole::DECAL_OVERLAY,
        );
        let (actual, report) = exporter.export_to_memory(filename, &scene).unwrap();
        assert_eq!(actual, expected);
        assert!(report.has_losses());
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "robotics.decal_overlay_omitted");
    }
}

fn assert_tetrahedron(bytes: &[u8]) {
    assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 4);
    assert_eq!(bytes.len(), 84 + 4 * 50);
    let mut edges = HashMap::new();
    for facet in bytes[84..].as_chunks::<50>().0 {
        let coordinates = facet[12..48].as_chunks::<4>().0;
        let vertices: [[u32; 3]; 3] = std::array::from_fn(|vertex| {
            std::array::from_fn(|axis| {
                let value = f32::from_le_bytes(coordinates[vertex * 3 + axis]);
                if value == 0.0 { 0 } else { value.to_bits() }
            })
        });
        let [a, b, c] = vertices;
        for (from, to) in [(a, b), (b, c), (c, a)] {
            assert_ne!(from, to);
            let forward = from < to;
            let key = if forward { [from, to] } else { [to, from] };
            edges.entry(key).or_insert([0, 0])[usize::from(forward)] += 1;
        }
    }
    assert_eq!(edges.len(), 6);
    assert!(edges.values().all(|incidences| *incidences == [1, 1]));
}

fn assert_shells(assets: &ExportedAssets, count: usize) -> &str {
    assert_eq!(assets.sidecars.len(), count, "{}", assets.primary_name);
    let xml = std::str::from_utf8(&assets.primary).unwrap();
    for (name, bytes) in &assets.sidecars {
        assert_eq!(xml.matches(&format!("=\"{name}\"")).count(), 1);
        assert_tetrahedron(bytes);
    }
    xml
}

#[test]
fn a_scaled_visual_root_pivot_moves_geometry_without_creating_an_empty_link() {
    let mut scene = scene_in_meters();
    let mut pivot = Node::new();
    pivot.name = Some("grouping_frame".into());
    pivot.transform_pivot = true;
    pivot.set_transform_f64(AuthoredTransform64::Trs {
        translation: [0.027, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [2.0, 1.0, 1.0],
    });
    let pivot = scene.add_root_node(pivot);
    let mut child = Node::new();
    child.name = Some("shape".into());
    let child = scene.add_child_node(pivot, child).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![fragment(
        &[(0.0, &TETRAHEDRON)],
        None,
    )]));
    scene.add_mesh_instance(child, mesh).unwrap();

    for &path in OUTPUTS {
        let (assets, _) = Exporter::default().export_to_memory(path, &scene).unwrap();
        let xml = assert_shells(&assets, 2);
        assert!(!xml.contains("grouping_frame"), "{xml}");
        let urdf = path.ends_with(".urdf");
        let tag = if urdf { "<link " } else { "<body " };
        assert_eq!(xml.matches(tag).count(), 1, "{xml}");
        if !urdf {
            assert!(xml.contains("pos=\"0.027 0 0\""), "{xml}");
        }
        let bytes = &assets.sidecars[0].1;
        let mut xs = bytes[84..].as_chunks::<50>().0.iter().flat_map(|facet| {
            [12, 24, 36]
                .map(|offset| f32::from_le_bytes(facet[offset..offset + 4].try_into().unwrap()))
        });
        let first = xs.next().unwrap();
        let (min, max) = xs.fold((first, first), |(min, max), x| (min.min(x), max.max(x)));
        assert_eq!((min, max), if urdf { (0.027, 2.027) } else { (0.0, 2.0) });
    }
}

#[cfg(all(
    feature = "format-urdf",
    feature = "format-mjcf",
    feature = "fs",
    not(target_family = "wasm")
))]
#[test]
fn same_stem_file_exports_keep_distinct_portable_sidecars() {
    use std::{collections::HashSet, fs};

    let dir = tempfile::tempdir().unwrap();
    let mut scene = scene_in_meters();
    attach(
        &mut scene,
        vec![fragment(&[(0.0, &TETRAHEDRON)], None)],
        CollisionRole::Visual,
    );
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let mut all_names = HashSet::new();
    let mut original_payloads = Vec::new();
    for ((name, prefix), x) in OUTPUTS.iter().zip(["urdf_", "mjcf_"]).zip([0.0, 3.0]) {
        scene.meshes[0].primitives[0] = fragment(&[(x, &TETRAHEDRON)], None);
        let primary = dir.path().join(name);
        let report = exporter.export_to_file(&primary, &scene).unwrap();
        let xml = fs::read_to_string(primary).unwrap();
        assert_eq!(report.written_sidecars.len(), 2);
        for filename in report.written_sidecars {
            assert!(all_names.insert(filename.to_ascii_lowercase()));
            assert!(filename.starts_with(prefix));
            assert!(baozi_export::util::is_portable_sidecar(&filename));
            assert!(!filename.contains(['/', '\\']));
            assert_eq!(xml.matches(&format!("=\"{filename}\"")).count(), 1);
            let path = dir.path().join(filename);
            let bytes = fs::read(&path).unwrap();
            assert_tetrahedron(&bytes);
            original_payloads.push((path, bytes));
        }
    }
    for (path, bytes) in original_payloads {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn split_material_solid_keeps_a_watertight_visual_and_fallback_collider() {
    let mut scene = scene_in_meters();
    let red = paint(&mut scene, RED);
    let blue = paint(&mut scene, BLUE);
    attach(
        &mut scene,
        vec![
            fragment(&[(0.0, &TETRAHEDRON[..1])], Some(red)),
            fragment(&[(0.0, &TETRAHEDRON[1..])], Some(blue)),
        ],
        CollisionRole::Visual,
    );

    let exporter = Exporter::default();
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    for name in OUTPUTS {
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        let xml = assert_shells(&assets, 2);
        assert!(xml.contains("rgba=\"0 0 1 1\""));
        assert!(!xml.contains("rgba=\"1 0 0 1\""));
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "robotics.mesh_materials");
        assert_eq!(
            strict.export_to_memory(name, &scene).unwrap_err().code(),
            "robotics.mesh_materials"
        );
    }

    // Material IDs may differ without losing the color or contact settings written to XML.
    let same_blue = paint(&mut scene, BLUE);
    scene.meshes[0].primitives[0].material = Some(same_blue);
    for name in OUTPUTS {
        let (assets, report) = strict.export_to_memory(name, &scene).unwrap();
        assert!(assert_shells(&assets, 2).contains("rgba=\"0 0 1 1\""));
        assert!(report.diagnostics.is_empty());
    }
}

#[test]
fn closed_visual_primitives_keep_their_colors_and_closed_proxies_stay_separate() {
    let mut scene = scene_in_meters();
    let red = paint(&mut scene, RED);
    let blue = paint(&mut scene, BLUE);
    attach(
        &mut scene,
        vec![
            fragment(&[(0.0, &TETRAHEDRON)], Some(red)),
            fragment(&[(1.0, &TETRAHEDRON)], Some(blue)),
        ],
        CollisionRole::Visual,
    );
    attach(
        &mut scene,
        vec![
            fragment(&[(0.0, &TETRAHEDRON)], None),
            fragment(&[(0.5, &TETRAHEDRON)], None),
        ],
        CollisionRole::Collision,
    );

    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    for name in OUTPUTS {
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        let xml = assert_shells(&assets, 4);
        assert!(xml.contains("rgba=\"1 0 0 1\""));
        assert!(xml.contains("rgba=\"0 0 1 1\""));
        assert!(report.diagnostics.is_empty());
    }
}

#[test]
fn split_fragments_of_disconnected_solids_form_separate_shells() {
    let mut scene = scene_in_meters();
    attach(
        &mut scene,
        vec![
            fragment(&[(0.0, &TETRAHEDRON[..1]), (3.0, &TETRAHEDRON[..1])], None),
            fragment(&[(0.0, &TETRAHEDRON[1..]), (3.0, &TETRAHEDRON[1..])], None),
        ],
        CollisionRole::Visual,
    );

    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    for name in OUTPUTS {
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        assert_shells(&assets, 4);
        assert!(report.diagnostics.is_empty());
    }
}

#[test]
fn split_collider_preserves_the_dominant_contact_material_and_reports_the_loss() {
    let mut scene = scene_in_meters();
    let red = paint(&mut scene, RED);
    let blue = paint(&mut scene, BLUE);
    for (material, sliding, density) in [(red, 0.25, 500.0), (blue, 0.75, 900.0)] {
        let mut physics = PhysicsMaterial::default();
        physics.dynamic_friction = Some(sliding);
        physics.density_kg_m3 = Some(density);
        scene[material].physics = Some(physics);
    }
    attach(
        &mut scene,
        vec![
            fragment(&[(0.0, &TETRAHEDRON[..1])], Some(red)),
            fragment(&[(0.0, &TETRAHEDRON[1..])], Some(blue)),
        ],
        CollisionRole::Collision,
    );

    for name in OUTPUTS {
        let (assets, report) = Exporter::default().export_to_memory(name, &scene).unwrap();
        let xml = assert_shells(&assets, 1);
        if name.ends_with(".urdf") {
            assert!(
                xml.contains("<drake:mu_dynamic value=\"0.75\"/>") && xml.contains("<mu>0.75</mu>")
            );
        } else {
            assert!(
                xml.contains("friction=\"0.75 0.005 0.0001\"") && xml.contains("density=\"900\"")
            );
        }
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "robotics.mesh_materials");
    }
}

#[cfg(feature = "format-mjcf")]
#[test]
fn mjcf_checks_convexity_of_the_reassembled_fallback() {
    let mut scene = scene_in_meters();
    let exterior = fragment(&[(0.0, &TETRAHEDRON[..3])], None);
    let mut dent = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [1.0_f32, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.125, 0.125, 0.125],
        ]
        .into(),
    );
    dent.indices = Some(vec![0, 1, 3, 1, 2, 3, 2, 0, 3]);
    attach(&mut scene, vec![exterior, dent], CollisionRole::Visual);

    let strict = Exporter::default().with_mode(ExportMode::Strict);
    assert_eq!(
        strict
            .export_to_memory("model.mjcf", &scene)
            .unwrap_err()
            .code(),
        "mjcf.concave_fallback"
    );
    attach(
        &mut scene,
        vec![
            fragment(&[(0.0, &TETRAHEDRON)], None),
            fragment(&[(0.5, &TETRAHEDRON)], None),
        ],
        CollisionRole::Collision,
    );
    let (assets, report) = strict.export_to_memory("model.mjcf", &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(assets.sidecars.len(), 3);
    for (_, bytes) in &assets.sidecars[1..] {
        assert_tetrahedron(bytes);
    }
}
