use baozi::eval::meshlets::{MeshletConfig, build_meshlets};
use baozi::postprocess::{Pipeline, PostProcessFlags};
use baozi::scene::{Scene, TopologyKind, Vec3};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct MeshletStatsDto {
    pub meshlet_count: usize,
    pub total_triangles: usize,
    pub total_vertices: usize,
    pub avg_triangles_per_meshlet: f32,
    pub avg_vertices_per_meshlet: f32,
    pub max_vertices: usize,
    pub max_triangles: usize,
}

pub struct MeshletGeometryPayload {
    pub stats: MeshletStatsDto,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Vec<f32>,
}

/// Builds GPU-oriented meshlets for visible surface placements in glTF world space
/// and returns flat unindexed buffers with per-meshlet distinct cluster colors.
pub fn build_scene_meshlets(
    scene: &Scene,
    max_vertices: usize,
    max_triangles: usize,
    cone_weight: f32,
    preview_visibility: &[(usize, bool)],
) -> Result<MeshletGeometryPayload, String> {
    let mut working = scene.clone();
    Pipeline::from_flags(PostProcessFlags::TRIANGULATE)
        .for_gltf()
        .run(&mut working)
        .map_err(|err| format!("failed to prepare meshlets: {err}"))?;

    let config = MeshletConfig::default()
        .with_max_vertices(max_vertices.clamp(3, 256))
        .with_max_triangles(max_triangles.clamp(1, 256))
        .with_cone_weight(cone_weight.clamp(0.0, 1.0));

    let worlds = working.compute_world_transforms();
    let overrides: BTreeMap<_, _> = preview_visibility.iter().copied().collect();
    let visible = working.compute_effective_visibility_with(|node| {
        overrides
            .get(&node.index())
            .copied()
            .unwrap_or(working[node].visible)
    });
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut colors = Vec::new();
    let mut meshlet_count = 0usize;
    let mut total_triangles = 0usize;
    let mut total_meshlet_vertices = 0usize;

    for placement in working.placements_with_unplaced(&worlds) {
        if placement.node.is_some_and(|node| !visible[node.index()]) {
            continue;
        }
        let world = placement.transform;
        let flip_winding = world.determinant3x3_f64() < 0.0;
        let mesh = &working[placement.mesh];
        for primitive in &mesh.primitives {
            if !matches!(
                primitive.topology,
                TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan
            ) || primitive.face_count() == 0
            {
                continue;
            }
            let built = build_meshlets(primitive, config)
                .map_err(|err| format!("meshlet build failed: {err}"))?;
            for m in &built.meshlets {
                let cluster_color = meshlet_cluster_color(meshlet_count);
                meshlet_count += 1;
                total_meshlet_vertices += m.vertex_count as usize;
                let v_off = m.vertex_offset as usize;
                let t_off = m.triangle_offset as usize;
                let t_end = t_off + m.triangle_count as usize;
                for tri in &built.triangles[t_off..t_end] {
                    let (i0, i1, i2) = if flip_winding {
                        (tri[0], tri[2], tri[1])
                    } else {
                        (tri[0], tri[1], tri[2])
                    };
                    let p0 = transform_pos(
                        world,
                        primitive
                            .positions
                            .get_f32(built.vertices[v_off + i0 as usize] as usize),
                    );
                    let p1 = transform_pos(
                        world,
                        primitive
                            .positions
                            .get_f32(built.vertices[v_off + i1 as usize] as usize),
                    );
                    let p2 = transform_pos(
                        world,
                        primitive
                            .positions
                            .get_f32(built.vertices[v_off + i2 as usize] as usize),
                    );
                    let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
                    let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
                    let mut n = [
                        e1[1] * e2[2] - e1[2] * e2[1],
                        e1[2] * e2[0] - e1[0] * e2[2],
                        e1[0] * e2[1] - e1[1] * e2[0],
                    ];
                    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    if len > 1e-8 {
                        n = [n[0] / len, n[1] / len, n[2] / len];
                    } else {
                        n = [0.0, 1.0, 0.0];
                    }
                    for p in [p0, p1, p2] {
                        positions.extend_from_slice(&p);
                        normals.extend_from_slice(&n);
                        colors.extend_from_slice(&cluster_color);
                    }
                    total_triangles += 1;
                }
            }
        }
    }

    let avg_triangles_per_meshlet = if meshlet_count > 0 {
        total_triangles as f32 / meshlet_count as f32
    } else {
        0.0
    };
    let avg_vertices_per_meshlet = if meshlet_count > 0 {
        total_meshlet_vertices as f32 / meshlet_count as f32
    } else {
        0.0
    };

    Ok(MeshletGeometryPayload {
        stats: MeshletStatsDto {
            meshlet_count,
            total_triangles,
            total_vertices: total_meshlet_vertices,
            avg_triangles_per_meshlet,
            avg_vertices_per_meshlet,
            max_vertices: config.max_vertices,
            max_triangles: config.max_triangles,
        },
        positions,
        normals,
        colors,
    })
}

fn transform_pos(world: baozi::Mat4, p: [f32; 3]) -> [f32; 3] {
    world
        .transform_point3(Vec3::new(p[0], p[1], p[2]))
        .to_array()
}

/// Golden-angle HSV palette for visually crisp adjacent meshlet separation.
fn meshlet_cluster_color(index: usize) -> [f32; 3] {
    let hue = ((index as f32) * 0.618_033_95) % 1.0;
    let sat = 0.62 + ((index % 3) as f32) * 0.08;
    let val = 0.86 - ((index % 2) as f32) * 0.08;
    hsv_to_rgb(hue, sat, val)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let i = (h * 6.0).floor() as i32;
    let f = h * 6.0 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match i.rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}
use std::collections::BTreeMap;
