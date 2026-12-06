use std::collections::BTreeMap;

use baozi::Scene;
use baozi::export::Exporter;
use baozi::scene::{
    LogicalMesh, Material, Node, PbrMetallicRoughness, Primitive, SceneSpace, TopologyKind,
};

pub(super) const SHELL_GRID: i32 = 6;
pub(super) const SHELL_TRIANGLES: usize = 12 * SHELL_GRID as usize * SHELL_GRID as usize + 4;
pub(super) const PATCH_TRIANGLES: usize = 5;

pub(super) fn messy_glb() -> Vec<u8> {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut shell = closed_shells();
    let mut patch = defective_patches();
    // Keep these primitives distinct through delivery's compatible-primitive merging.
    shell.material = Some(scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness::default(),
    )));
    patch.material = Some(scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness {
            base_color: [0.5, 0.5, 0.5, 1.0],
            ..Default::default()
        },
    )));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![shell, patch]));
    let mut node = Node::new();
    node.name = Some("Neural scan".into());
    let root = scene.add_root_node(node);
    scene.add_mesh_instance(root, mesh).unwrap();
    Exporter::default()
        .export_to_memory("neural_statue.glb", &scene)
        .unwrap()
        .0
        .primary
}

fn closed_shells() -> Primitive {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let mut vertices = BTreeMap::new();
    // Project a shared cube lattice onto an elongated, slightly asymmetric surface.
    for axis in 0..3 {
        for plane in [0, SHELL_GRID] {
            for u in 0..SHELL_GRID {
                for v in 0..SHELL_GRID {
                    let corners = [[u, v], [u + 1, v], [u + 1, v + 1], [u, v + 1]];
                    let [a, b, c, d] = corners.map(|[u, v]| {
                        let mut key = [0; 3];
                        key[axis] = plane;
                        key[(axis + 1) % 3] = u;
                        key[(axis + 2) % 3] = v;
                        *vertices.entry(key).or_insert_with(|| {
                            let index = positions.len() as u32;
                            let direction = key.map(|n| (2 * n - SHELL_GRID) as f32);
                            let length = direction.iter().map(|n| n * n).sum::<f32>().sqrt();
                            let [x, y, z] = direction.map(|n| n / length);
                            positions.push([0.73 * x + 0.12 * y * y, 2.0 * y + 2.0, 0.58 * z]);
                            index
                        })
                    });
                    if plane == 0 {
                        indices.extend([a, c, b, a, d, c]);
                    } else {
                        indices.extend([a, b, c, a, c, d]);
                    }
                }
            }
        }
    }
    // The tetrahedron is disjoint from the main shell and has reversed winding.
    let offset = positions.len() as u32;
    positions.extend([
        [-1.33, 1.3, 0.0],
        [-0.95, 1.3, 0.0],
        [-1.14, 1.65, 0.0],
        [-1.14, 1.4, 0.30],
    ]);
    indices.extend([0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2].map(|i| i + offset));

    // This distant zero-area face also exercises bounds cleanup.
    let offset = positions.len() as u32;
    positions.extend([[100.0, 0.0, 0.0], [101.0, 0.0, 0.0], [102.0, 0.0, 0.0]]);
    indices.extend([offset, offset + 1, offset + 2]);
    triangles(positions, indices)
}

fn defective_patches() -> Primitive {
    triangles(
        vec![
            [-0.42, 1.80, 0.60],
            [-0.22, 1.80, 0.60],
            [-0.32, 2.00, 0.60],
            [-0.32, 1.65, 0.66],
            [-0.32, 1.78, 0.75], // Three triangles share the 0–1 edge.
            [0.45, 0.80, 0.5],
            [0.67, 0.80, 0.5],
            [0.67, 1.10, 0.54],
            [0.45, 1.10, 0.54],
        ],
        vec![0, 1, 2, 1, 0, 3, 0, 1, 4, 5, 6, 7, 5, 7, 8],
    )
}

fn triangles(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> Primitive {
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(indices);
    primitive
}

/// A small standalone tetrahedron with an adjustable extent for asset pinning tests.
pub(super) fn spare_glb(width: f32) -> Vec<u8> {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangles(
        vec![
            [0.0, 0.0, 0.0],
            [width, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
        vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3],
    )]));
    let root = scene.add_root_node(Node::new());
    scene.add_mesh_instance(root, mesh).unwrap();
    Exporter::default()
        .export_to_memory("spare.glb", &scene)
        .unwrap()
        .0
        .primary
}
