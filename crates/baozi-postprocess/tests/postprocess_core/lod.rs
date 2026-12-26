//! Public API tests for cumulative mesh LOD chains.

use std::collections::BTreeMap;

use baozi_core::{
    AttributeDomain, Image, ImageData, InfluenceRows, LogicalMesh, Mat4, Material,
    MorphTargetDeltas, MorphTargetInfo, Node, Positions, Primitive, Scene, Skin, TexcoordChannel,
    TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind,
    vrm::{VrmAvatar, VrmData, VrmExpression, VrmExpressions, VrmMorphTargetBind, VrmSpecVersion},
};
use baozi_postprocess::{
    CancellationToken, LodLevelSpec, PassContext, PostProcessErrorKind, build_lod_chain,
};

fn grid(cells: u32, x_offset: f32) -> Primitive {
    let stride = cells + 1;
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for y in 0..stride {
        for x in 0..stride {
            positions.push([x_offset + x as f32, y as f32, 0.0]);
            if x < cells && y < cells {
                let a = y * stride + x;
                indices.extend([a, a + 1, a + stride + 1, a, a + stride + 1, a + stride]);
            }
        }
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(indices);
    primitive
}

fn scene_with(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(primitives));
    scene
}

fn level(target_ratio: f32, max_error: Option<f32>, lock_borders: bool) -> LodLevelSpec {
    LodLevelSpec::new(target_ratio)
        .with_max_error(max_error)
        .with_lock_borders(lock_borders)
}

#[test]
fn level_targets_are_relative_to_the_original_scene() {
    let scene = scene_with(vec![grid(8, 0.0)]);
    let original = scene.clone();
    let mut context = PassContext::default();
    let chain = build_lod_chain(
        &scene,
        &[
            level(0.75, None, false),
            level(0.5, None, false),
            level(0.25, None, false),
        ],
        &mut context,
    )
    .unwrap();

    assert_eq!(scene, original);
    assert_eq!(chain.len(), 4);
    assert_eq!(chain[0].scene, original);
    assert_eq!(chain[0].geometric_error, 0.0);
    assert!(
        context.diagnostics().is_empty(),
        "{:?}",
        context.diagnostics()
    );
    for (entry, target) in chain.iter().zip([128, 96, 64, 32]) {
        let faces = entry.scene.meshes[0].primitives[0].face_count();
        assert!(
            (target - 1..=target).contains(&faces),
            "{faces} faces for target {target}"
        );
        assert_eq!(entry.achieved_ratio, faces as f32 / 128.0);
        entry.scene.validate().unwrap();
    }
}

#[test]
fn achieved_ratio_counts_unchanged_surface_primitives_and_excludes_lines() {
    let mut strip = Primitive::new(
        TopologyKind::TriangleStrip,
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ]
        .into(),
    );
    let mut lines = Primitive::new(TopologyKind::Lines, strip.positions.clone());
    strip.morph_deltas.push(MorphTargetDeltas::default());
    lines.morph_deltas.push(MorphTargetDeltas::default());
    let mut scene = scene_with(vec![grid(8, 0.0)]);
    let mut morph_mesh = LogicalMesh::new(vec![strip, lines]);
    morph_mesh.morph_targets.push(MorphTargetInfo::default());
    morph_mesh.default_morph_weights.push(0.0);
    let other = scene.add_mesh(morph_mesh);
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, other).unwrap();
    let mut expression = VrmExpression::default();
    expression
        .morph_target_binds
        .push(VrmMorphTargetBind::new(node, 0, 1.0));
    let mut expressions = VrmExpressions::default();
    expressions.preset.insert("happy".into(), expression);
    let mut avatar = VrmAvatar::new("1.0");
    avatar.expressions = Some(expressions);
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar);
    scene.vrm = Some(Box::new(vrm));
    let chain = build_lod_chain(
        &scene,
        &[level(0.5, None, true)],
        &mut PassContext::default(),
    )
    .unwrap();

    let output = &chain[1];
    assert_eq!(output.scene[other], scene[other]);
    assert_eq!(output.scene.vrm, scene.vrm);
    assert_eq!(output.scene.meshes[0].primitives[0].face_count(), 64);
    assert_eq!(output.achieved_ratio, 66.0 / 130.0);
}

fn strip_with_three_interior_vertices(left_to_middle: f64) -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0, 0.0, 0.0],
            [16.0, 0.0, 0.0],
            [16.0, 16.0, 0.0],
            [0.0, 16.0, 0.0],
            [7.0, 8.0, 0.0],
            [3.0 + left_to_middle, 8.0, 0.0],
            [3.0, 8.0, 0.0],
        ]
        .into(),
    );
    primitive.indices = Some(vec![
        0, 1, 4, 0, 4, 5, 0, 5, 6, 0, 6, 3, 3, 6, 5, 3, 5, 4, 3, 4, 2, 1, 2, 4,
    ]);
    primitive
}

#[test]
fn later_error_limits_account_for_vertices_removed_from_lod0() {
    let scene = scene_with(vec![strip_with_three_interior_vertices(1.0)]);
    let mut context = PassContext::default();
    let capped = build_lod_chain(
        &scene,
        &[level(0.75, None, true), level(0.5, Some(3.25), true)],
        &mut context,
    )
    .unwrap();
    let uncapped = build_lod_chain(
        &scene,
        &[level(0.75, Some(1.25), true), level(0.5, None, true)],
        &mut PassContext::default(),
    )
    .unwrap();

    // Locking the rectangle leaves only the three collinear interior vertices available.
    // The first collapse moves x=3 to x=4. Moving x=4 to x=7 would then move x=3 by four.
    assert_eq!(capped[1], uncapped[1]);
    assert_eq!(capped[1].geometric_error, 1.0);
    assert_eq!(capped[2].geometric_error, 3.0);
    assert_eq!(uncapped[2].geometric_error, 4.0);
    for (chain, surviving_x) in [(&capped, 4.0), (&uncapped, 7.0)] {
        let primitive = &chain[2].scene.meshes[0].primitives[0];
        assert_eq!(primitive.face_count(), 4);
        let positions = primitive.positions.as_f64().unwrap();
        assert_eq!(
            positions.iter().find(|point| point[1] == 8.0).unwrap()[0],
            surviving_x
        );
    }
    assert!(context.diagnostics().is_empty());
}

#[test]
fn reported_error_rounds_up_to_the_public_precision() {
    let step = 1.0 + f64::from(f32::EPSILON) / 4.0;
    let scene = scene_with(vec![strip_with_three_interior_vertices(step)]);
    let chain = build_lod_chain(
        &scene,
        &[level(0.75, None, true)],
        &mut PassContext::default(),
    )
    .unwrap();
    assert_eq!(chain[1].geometric_error, 1.0_f32.next_up());
}

#[test]
fn error_limit_includes_motion_below_a_distance_ulp() {
    let mut primitive = strip_with_three_interior_vertices(1.0);
    let Positions::F64(points) = &mut primitive.positions else {
        panic!("expected double-precision positions");
    };
    points[5][1] = 8.0_f64.next_up();
    let scene = scene_with(vec![primitive]);
    let mut context = PassContext::default();
    let bounded = build_lod_chain(&scene, &[level(0.75, Some(1.0), true)], &mut context).unwrap();
    let unbounded = build_lod_chain(
        &scene,
        &[level(0.75, None, true)],
        &mut PassContext::default(),
    )
    .unwrap();

    assert_eq!(
        bounded.len(),
        1,
        "the shortest edge has length greater than one"
    );
    assert_eq!(context.diagnostics()[0].code, "lod_chain.no_reduction");
    assert_eq!(unbounded[1].geometric_error, 1.0_f32.next_up());
}

type Edge = [[i32; 2]; 2];

fn outline_edges(primitive: &Primitive, includes: impl Fn([i32; 2]) -> bool) -> Vec<Edge> {
    let mut edges = BTreeMap::new();
    let point = |index: u32| {
        let [x, y, _] = primitive.positions.get_f32(index as usize);
        [x as i32, y as i32]
    };
    for triangle in primitive.indices.as_ref().unwrap().as_chunks::<3>().0 {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let mut edge = [point(triangle[a]), point(triangle[b])];
            if edge.into_iter().all(&includes) {
                edge.sort();
                *edges.entry(edge).or_insert(0) += 1;
            }
        }
    }
    edges
        .into_iter()
        .filter_map(|(edge, incidence)| (incidence == 1).then_some(edge))
        .collect()
}

#[test]
fn lod_reduces_draws_with_shared_position_tables_and_keeps_referenced_seams() {
    const DRAW_CELLS: u32 = 8;
    for gap in [0, 1] {
        let cells = 2 * DRAW_CELLS + gap;
        let source = grid(cells, -(DRAW_CELLS as f32));
        let indices = source.indices.as_deref().unwrap();
        let draws = [0, DRAW_CELLS + gap].map(|first_cell| {
            let start = (6 * first_cell) as usize;
            let end = (6 * (first_cell + DRAW_CELLS)) as usize;
            let mut draw = Primitive::new(TopologyKind::Triangles, source.positions.clone());
            draw.indices = Some(
                indices
                    .chunks_exact((6 * cells) as usize)
                    .flat_map(|row| row[start..end].iter().copied())
                    .collect(),
            );
            draw
        });
        let scene = scene_with(draws.into());

        let chain = build_lod_chain(
            &scene,
            &[level(0.5, None, false)],
            &mut PassContext::default(),
        )
        .unwrap();

        assert_eq!(chain.len(), 2, "gap {gap}");
        assert_eq!(chain[0].scene, scene);
        chain[1].scene.validate().unwrap();
        for (original, output) in scene.meshes[0]
            .primitives
            .iter()
            .zip(&chain[1].scene.meshes[0].primitives)
        {
            assert!(output.face_count() < original.face_count(), "gap {gap}");
            if gap == 0 {
                let seam = outline_edges(original, |[x, _]| x == 0);
                assert_eq!(seam.len(), cells as usize);
                assert_eq!(outline_edges(output, |[x, _]| x == 0), seam);
            }
        }
    }
}

#[test]
fn textured_material_draws_keep_their_matching_seam_and_skin_rows() {
    let mut primitives = vec![grid(8, -8.0), grid(8, 0.0)];
    let mut scene = Scene::new();
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "albedo.png".into(),
        media_type: Some("image/png".into()),
    }));
    let texture = scene.add_texture(Texture::new(image));
    let materials = [0.0, 1.0].map(|red| {
        let mut material = Material::default();
        material.emissive = [red, 0.0, 0.0];
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        scene.add_material(material)
    });
    let uv_for = |position: [f32; 3], draw: usize| {
        [position[0] / 8.0 + (1 - draw) as f32, position[1] / 8.0]
    };
    let skin_rows = [([0, 1], [0.75, 0.25]), ([0, 1], [0.25, 0.75])];
    for (draw, primitive) in primitives.iter_mut().enumerate() {
        primitive.material = Some(materials[draw]);
        let positions = primitive.positions.as_f32().unwrap();
        let uvs = positions
            .iter()
            .map(|&position| uv_for(position, draw))
            .collect();
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(uvs),
        ));
        let vertices = positions.len();
        let (joints, weights) = skin_rows[draw];
        primitive.influences = Some(InfluenceRows::new(
            (0..=vertices as u32).map(|count| 2 * count).collect(),
            joints.repeat(vertices),
            weights.repeat(vertices),
        ));
    }
    let root = scene.add_root_node(Node::new());
    let joints = (0..2)
        .map(|_| scene.add_child_node(root, Node::new()).unwrap())
        .collect();
    let skin = scene.add_skin(Skin::new(joints, vec![Mat4::IDENTITY; 2]));
    let mesh = scene.add_mesh(LogicalMesh::new(primitives));
    let instance = scene.add_mesh_instance(root, mesh).unwrap();
    scene[instance].skin = Some(skin);
    let seam: Vec<_> = (0..8).map(|y| [[0, y], [0, y + 1]]).collect();

    // The first level keeps the complete outline. The second can move its outer edges,
    // but both material draws must still agree on every segment of the UV seam.
    let chain = build_lod_chain(
        &scene,
        &[level(0.75, Some(2.0), true), level(0.5, Some(4.0), false)],
        &mut PassContext::default(),
    )
    .unwrap();
    assert_eq!(chain.len(), 3);
    let mut previous_faces = [128; 2];
    for (index, (entry, limit)) in chain[1..].iter().zip([2.0, 4.0]).enumerate() {
        assert!(entry.geometric_error > 0.0 && entry.geometric_error <= limit);
        assert_eq!(&entry.scene.materials, &scene.materials);
        assert_eq!(&entry.scene.textures, &scene.textures);
        assert_eq!(&entry.scene.images, &scene.images);
        assert_eq!(&entry.scene.skins, &scene.skins);
        assert_eq!(entry.scene[instance].skin, Some(skin));
        entry.scene.validate().unwrap();
        for (draw, output) in entry.scene[mesh].primitives.iter().enumerate() {
            assert_eq!(output.material, Some(materials[draw]));
            assert!(output.face_count() < previous_faces[draw]);
            previous_faces[draw] = output.face_count();
            assert_eq!(outline_edges(output, |[x, _]| x == 0), seam);
            if index == 0 {
                assert_eq!(
                    outline_edges(output, |_| true),
                    outline_edges(&scene[mesh].primitives[draw], |_| true)
                );
            }
            let TexcoordValues::Vec2(values) = &output.texcoords[0].values else {
                panic!("expected two-component UVs");
            };
            assert_eq!(output.texcoords[0].domain, AttributeDomain::Vertex);
            let rows = output.influences.as_ref().unwrap();
            for (vertex, &position) in output.positions.as_f32().unwrap().iter().enumerate() {
                assert_eq!(values[vertex], uv_for(position, draw));
                let (joints, weights) = skin_rows[draw];
                assert_eq!(rows.row(vertex), Some((&joints[..], &weights[..])));
            }
            let surviving = output.positions.as_f32().unwrap();
            let original = scene[mesh].primitives[draw].positions.as_f32().unwrap();
            for &[x, y, _] in original {
                assert!(surviving.iter().any(|&[surviving_x, surviving_y, _]| {
                    f64::from(x - surviving_x).hypot(f64::from(y - surviving_y))
                        <= f64::from(entry.geometric_error)
                }));
            }
        }
    }
}

#[test]
fn returns_a_partial_level_then_stops_when_borders_prevent_further_reduction() {
    let scene = scene_with(vec![strip_with_three_interior_vertices(1.0)]);
    let mut context = PassContext::default();
    let chain = build_lod_chain(
        &scene,
        &[
            level(0.125, None, true),
            level(0.0625, None, true),
            level(0.03125, None, false),
        ],
        &mut context,
    )
    .unwrap();

    assert_eq!(chain.len(), 2);
    assert_eq!(chain[1].scene.meshes[0].primitives[0].face_count(), 2);
    assert_eq!(chain[1].achieved_ratio, 0.25);
    let diagnostics = context.diagnostics();
    assert_eq!(diagnostics.len(), 2);
    assert_eq!(diagnostics[0].code, "lod_chain.target_unreached");
    assert!(diagnostics[0].message.contains("LOD1 has 2 triangles"));
    assert!(diagnostics[0].message.contains("targets: 1"));
    assert_eq!(diagnostics[1].code, "lod_chain.no_reduction");
    assert!(
        diagnostics[1]
            .message
            .contains("LOD2 stopped at 2 triangles")
    );
}

#[test]
fn tighter_error_caps_end_the_chain_at_the_last_compatible_level() {
    let scene = scene_with(vec![strip_with_three_interior_vertices(1.0)]);
    let mut context = PassContext::default();
    let chain = build_lod_chain(
        &scene,
        &[level(0.75, None, true), level(0.5, Some(0.5), true)],
        &mut context,
    )
    .unwrap();

    assert_eq!(chain.len(), 2);
    assert_eq!(chain[1].geometric_error, 1.0);
    assert_eq!(context.diagnostics()[0].code, "lod_chain.error_limit");
}

#[test]
fn cancelled_chains_return_an_error() {
    let scene = scene_with(vec![grid(8, 0.0)]);
    let original = scene.clone();
    let token = CancellationToken::new();
    token.cancel();
    let error = build_lod_chain(
        &scene,
        &[level(0.5, None, false)],
        &mut PassContext::default().with_cancellation(token),
    )
    .unwrap_err();

    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, original);
}

#[test]
fn validates_all_level_specs_before_reducing_and_allows_lod0_alone() {
    let scene = scene_with(vec![grid(8, 0.0)]);
    let mut context = PassContext::default();
    for invalid in [level(0.5, None, true), level(0.25, Some(f32::NAN), true)] {
        let error =
            build_lod_chain(&scene, &[level(0.5, None, true), invalid], &mut context).unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
        assert!(error.to_string().contains("LOD2"));
    }
    let chain = build_lod_chain(&scene, &[], &mut context).unwrap();
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].scene, scene);
    assert_eq!(chain[0].achieved_ratio, 1.0);
    assert!(context.diagnostics().is_empty());
}
