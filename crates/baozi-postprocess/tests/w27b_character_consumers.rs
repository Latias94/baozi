//! Delivery pass regressions for character draw, skin, morph, and image streams.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use baozi_core::{
    AttributeDomain, AuthoredTransform, Image, ImageData, InfluenceRows, LogicalMesh, Mat4,
    Material, MaterialId, MeshInstanceId, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node,
    NormalMapHandedness, PixelFormat, Primitive, Quat, Scene, Skin, TexcoordChannel,
    TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind, TypedAttribute, Vec3,
};
use baozi_postprocess::{
    BatchMaterials, FlipNormalGreen, GenerateLightmapUv, PassContext, PostProcessPass,
};

// Captured from the character language recipe in w27b_external_character_oracle.rs.
// The columns hold skeleton_hull / lattice_deform / Catmull-Clark positions,
// transfer_normals, and the bone_heat and transfer arm weights. Rows were rounded and UV seams welded.
#[rustfmt::skip]
const VERTICES: [([f64; 3], [f32; 3], [f32; 2]); 34] = [
    ([0.3858667, -0.432, 0.0], [0.8160124, -0.5780343, 0.0], [0.2577488, 0.2005596]),
    ([0.175, -0.6, 0.1833333], [0.3146992, -0.7598699, 0.5688251], [0.1497256, 0.1857129]),
    ([0.175, -0.6, -0.1833333], [0.3146992, -0.7598699, -0.5688251], [0.1497256, 0.1582701]),
    ([0.0, -0.72, 0.0], [-0.0712236, -0.9974604, 0.0], [0.1197805, 0.1645686]),
    ([0.0111111, -0.4533333, 0.2640741], [-0.0409418, -0.5733751, 0.8182694], [0.1654005, 0.2491052]),
    ([-0.165, -0.6, 0.1833333], [-0.4072255, -0.7311594, 0.5473329], [0.1497256, 0.1785172]),
    ([-0.3618667, -0.432, 0.0], [-0.8410134, -0.5410143, 0.0], [0.2577488, 0.1974179]),
    ([-0.165, -0.6, -0.1833333], [-0.4072255, -0.7311594, -0.5473329], [0.1497256, 0.157293]),
    ([0.0111111, -0.4533333, -0.2640741], [-0.0409418, -0.5733751, -0.8182694], [0.1654005, 0.1824126]),
    ([0.3918519, 0.4533333, 0.0], [0.807283, 0.5901645, 0.0], [0.7499004, 0.6392145]),
    ([0.3008333, 0.6, -0.16], [0.5435717, 0.7026942, -0.4590758], [0.7667814, 0.6812047]),
    ([0.3008333, 0.6, 0.16], [0.5435717, 0.7026942, 0.4590758], [0.7667814, 0.6345749]),
    ([0.06, 0.72, 0.0], [0.0712236, 0.9974604, 0.0], [0.7623251, 0.6345749]),
    ([0.048, 0.432, -0.3422667], [0.032685, 0.4577409, -0.8884847], [0.6345749, 0.6345749]),
    ([-0.1908333, 0.6, -0.16], [-0.4669424, 0.7403044, -0.4836468], [0.7667814, 0.670231]),
    ([-0.2940741, 0.4533333, 0.0], [-0.7746827, 0.6323502, 0.0], [0.7499004, 0.6387989]),
    ([-0.1908333, 0.6, 0.16], [-0.4669424, 0.7403044, 0.4836468], [0.7667814, 0.6345749]),
    ([0.048, 0.432, 0.3422667], [0.032685, 0.4577409, 0.8884847], [0.6345749, 0.6345749]),
    ([0.19, -0.24, -0.3033333], [0.3312856, -0.2899708, -0.8978679], [0.2056982, 0.2256767]),
    ([0.2933333, 0.0, -0.2358333], [0.6155568, 0.0, -0.7880926], [0.3797586, 0.3572543]),
    ([0.025, -0.12, -0.3791667], [-0.0091478, -0.128112, -0.9917175], [0.2815556, 0.2815556]),
    ([0.5016667, 0.12, 0.0], [0.9891589, 0.1468495, 0.0], [0.5916257, 0.4441253]),
    ([0.4133333, 0.24, -0.16], [0.8193644, 0.2993451, -0.4889115], [0.6871069, 0.5740901]),
    ([-0.15, -0.24, -0.3033333], [-0.3673798, -0.2858343, -0.8850598], [0.2056982, 0.2256835]),
    ([-0.2333333, 0.0, -0.2358333], [-0.6155568, 0.0, -0.7880926], [0.3797586, 0.3464703]),
    ([-0.4316667, 0.12, 0.0], [-0.9886921, 0.1499596, 0.0], [0.5916257, 0.4244743]),
    ([-0.3333333, 0.24, -0.16], [-0.8045458, 0.310111, -0.5064951], [0.6871069, 0.5460512]),
    ([-0.15, -0.24, 0.3033333], [-0.3673798, -0.2858343, 0.8850598], [0.2056982, 0.2815556]),
    ([-0.2333333, 0.0, 0.2358333], [-0.6155568, 0.0, 0.7880926], [0.3797586, 0.3132276]),
    ([0.025, -0.12, 0.3791667], [-0.0091478, -0.128112, 0.9917175], [0.2815556, 0.2815556]),
    ([-0.3333333, 0.24, 0.16], [-0.8045458, 0.310111, 0.5064951], [0.6871069, 0.4948598]),
    ([0.19, -0.24, 0.3033333], [0.3312856, -0.2899708, 0.8978679], [0.2056982, 0.2815556]),
    ([0.2933333, 0.0, 0.2358333], [0.6155568, 0.0, 0.7880926], [0.3797586, 0.3296365]),
    ([0.4133333, 0.24, 0.16], [0.8193644, 0.2993451, 0.4889115], [0.6871069, 0.5175671]),
];

const INDICES: [u32; 192] = [
    0, 1, 2, 1, 3, 2, 4, 5, 1, 5, 3, 1, 6, 7, 5, 7, 3, 5, 8, 2, 7, 2, 3, 7, 9, 10, 11, 10, 12, 11,
    13, 14, 12, 13, 12, 10, 15, 16, 14, 16, 12, 14, 17, 11, 12, 17, 12, 16, 0, 2, 18, 0, 18, 19, 8,
    20, 18, 8, 18, 2, 13, 19, 20, 19, 18, 20, 0, 19, 21, 19, 22, 21, 13, 10, 22, 13, 22, 19, 9, 21,
    22, 9, 22, 10, 8, 7, 23, 8, 23, 20, 6, 24, 23, 6, 23, 7, 13, 20, 24, 20, 23, 24, 6, 25, 24, 25,
    26, 24, 15, 14, 26, 15, 26, 25, 13, 24, 26, 13, 26, 14, 6, 5, 27, 6, 27, 28, 4, 29, 27, 4, 27,
    5, 17, 28, 29, 28, 27, 29, 6, 28, 25, 28, 30, 25, 17, 16, 30, 17, 30, 28, 15, 25, 30, 15, 30,
    16, 4, 1, 31, 4, 31, 29, 0, 32, 31, 0, 31, 1, 17, 29, 32, 29, 31, 32, 0, 21, 32, 21, 33, 32, 9,
    11, 33, 9, 33, 21, 17, 32, 33, 17, 33, 11,
];

const OPENGL_PIXELS: [u8; 8] = [128, 19, 205, 255, 92, 193, 245, 201];
const DIRECTX_PIXELS: [u8; 8] = [128, 236, 205, 255, 92, 62, 245, 201];

fn coated_material(scene: &mut Scene) -> MaterialId {
    let mut image = Image::new(ImageData::Pixels {
        width: 2,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: OPENGL_PIXELS.into(),
    });
    image.normal_handedness = NormalMapHandedness::OpenGl;
    let image = scene.add_image(image);
    let texture = scene.add_texture(Texture::new(image));
    let mut material = Material::default();
    material
        .bindings
        .push(TextureBinding::new(TextureRole::Normal, texture));
    scene.add_material(material)
}

fn character_draw(
    column: usize,
    scale: f64,
    depth: f64,
    height: f64,
    material: MaterialId,
) -> Primitive {
    let positions = VERTICES
        .iter()
        .map(|&([x, y, z], _, _)| [x * scale, y * scale + height, z * scale + depth]);
    let mut draw = Primitive::new(
        TopologyKind::Triangles,
        positions.collect::<Vec<_>>().into(),
    );
    draw.indices = Some(INDICES.to_vec());
    draw.material = Some(material);
    draw.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        VERTICES.iter().map(|&(_, normal, _)| normal).collect(),
    ));
    let (joints, weights): (Vec<_>, Vec<_>) = VERTICES
        .iter()
        .map(|&(_, _, arm_weights)| {
            let arm = arm_weights[column];
            if arm > 0.5 {
                ([1, 0], [arm, 1.0 - arm])
            } else {
                ([0, 1], [1.0 - arm, arm])
            }
        })
        .unzip();
    draw.influences = Some(InfluenceRows::new(
        (0..=VERTICES.len() as u32).map(|i| 2 * i).collect(),
        joints.into_iter().flatten().collect(),
        weights.into_iter().flatten().collect(),
    ));
    draw.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(
            VERTICES
                .iter()
                .map(|&([x, y, _], _, _)| [0.5 + x as f32 / 2.0, 0.5 + y as f32 / 2.0])
                .collect(),
        ),
    ));
    draw
}

fn morphed(mut draw: Primitive, amount: f32) -> Primitive {
    let positions = (0..draw.positions.len())
        .map(|i| [amount * i as f32, 0.0, 0.0])
        .collect();
    draw.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(positions)))
            .with_normals(Some(MorphDelta::Sparse {
                indices: vec![2, 18, 33],
                values: vec![[0.0, amount, 0.0], [amount, 0.0, 0.0], [0.0, 0.0, -amount]],
            })),
    );
    draw
}

fn character() -> (Scene, [MeshInstanceId; 2], MeshInstanceId) {
    let mut scene = Scene::new();
    let material = coated_material(&mut scene);
    let translation = |y, z| AuthoredTransform::Trs {
        translation: Vec3::new(0.0, y, z),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let mut spine = Node::new();
    spine.name = Some("spine".into());
    spine.transform = translation(-0.5, -0.82);
    let spine = scene.add_root_node(spine);
    let mut arm = Node::new();
    arm.name = Some("arm".into());
    arm.transform = translation(0.5, 0.0);
    let arm = scene.add_child_node(spine, arm).unwrap();
    let skin = scene.add_skin(Skin::new(
        vec![spine, arm],
        vec![
            translation(0.5, 0.82).to_matrix(),
            translation(0.0, 0.82).to_matrix(),
        ],
    ));
    let skinned = [
        ("lining", 0, 0.85, -0.82, 0.18),
        ("tunic", 1, 1.0, 0.0, 0.62),
    ]
    .map(|(name, column, scale, depth, weight)| {
        let mut mesh = LogicalMesh::new(vec![
            morphed(character_draw(column, scale, depth, 0.0, material), 0.001),
            morphed(character_draw(column, scale, depth, 1.75, material), -0.002),
        ]);
        mesh.name = Some(name.into());
        mesh.morph_targets
            .push(MorphTargetInfo::default().with_name(Some("wrinkle".into())));
        mesh.default_morph_weights = vec![0.25];
        let mesh = scene.add_mesh(mesh);
        let node = scene.add_root_node(Node::new());
        let id = scene.add_mesh_instance(node, mesh).unwrap();
        scene[id].skin = Some(skin);
        scene[id].morph_weights = Some(vec![weight]);
        id
    });
    let mut mirrored = character_draw(1, 1.0, 0.0, 0.0, material);
    mirrored.influences = None;
    // Retain signed zero in a custom normal to catch a bitwise change.
    mirrored.normals.as_mut().unwrap().values[0][2] = -0.0;
    let mirrored = scene.add_mesh(LogicalMesh::new(vec![mirrored]));
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(2.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    let node = scene.add_root_node(node);
    let mirrored = scene.add_mesh_instance(node, mirrored).unwrap();
    scene.validate().unwrap();
    (scene, skinned, mirrored)
}

fn run(pass: impl PostProcessPass, scene: &mut Scene) {
    let mut context = PassContext::new();
    pass.run(scene, &mut context).unwrap();
    assert!(
        context.diagnostics().is_empty(),
        "{:?}",
        context.diagnostics()
    );
    scene.validate().unwrap();
}

#[derive(Debug, PartialEq)]
struct VertexRow {
    point: [f64; 3],
    normal: [u32; 3],
    joints: [u32; 2],
    weights: [u32; 2],
    morph_position: [f32; 3],
    morph_normal: [f32; 3],
}

fn delta_at(delta: &MorphDelta, vertex: usize) -> [f32; 3] {
    match delta {
        MorphDelta::Dense(values) => values[vertex],
        MorphDelta::Sparse { indices, values } => indices
            .binary_search(&(vertex as u32))
            .map_or([0.0; 3], |i| values[i]),
        _ => panic!("unexpected morph payload {delta:?}"),
    }
}

fn rows(draw: &Primitive) -> impl Iterator<Item = VertexRow> + '_ {
    let normals = draw.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Vertex);
    let influences = draw.influences.as_ref().unwrap();
    let [morph] = draw.morph_deltas.as_slice() else {
        panic!("expected wrinkle payload")
    };
    (0..draw.positions.len()).map(move |i| {
        let (joints, weights) = influences.row(i).unwrap();
        assert_eq!(weights.iter().sum::<f32>(), 1.0);
        VertexRow {
            point: draw.positions.get_f64(i),
            normal: normals.values[i].map(f32::to_bits),
            joints: joints.try_into().unwrap(),
            weights: <[f32; 2]>::try_from(weights).unwrap().map(f32::to_bits),
            morph_position: delta_at(morph.positions.as_ref().unwrap(), i),
            morph_normal: delta_at(morph.normals.as_ref().unwrap(), i),
        }
    })
}

#[test]
fn batching_merges_morphed_draws_and_keeps_each_row_bound_to_its_vertex() {
    let (original, ids, mirrored) = character();
    let mut scene = original.clone();
    run(BatchMaterials::default(), &mut scene);
    assert_eq!(scene.skins, original.skins);
    assert_eq!(scene.mesh_instances.len(), 3);
    assert_eq!(scene[ids[0]].skin, scene[ids[1]].skin);
    assert!(scene[ids[0]].skin.is_some());
    for id in ids {
        let before = &original[original[id].mesh];
        let after = &scene[scene[id].mesh];
        assert_eq!(after.morph_targets, before.morph_targets);
        assert_eq!(after.default_morph_weights, before.default_morph_weights);
        assert_eq!(scene[id].morph_weights, original[id].morph_weights);
        let [first, second] = before.primitives.as_slice() else {
            panic!("expected two source draws")
        };
        let [batched] = after.primitives.as_slice() else {
            panic!("expected one batched draw")
        };
        assert_eq!(
            rows(batched).collect::<Vec<_>>(),
            rows(first).chain(rows(second)).collect::<Vec<_>>()
        );
        let vertices = first.positions.len() as u32;
        let expected_indices: Vec<_> = INDICES
            .into_iter()
            .chain(INDICES.map(|i| i + vertices))
            .collect();
        assert_eq!(
            batched.indices.as_deref(),
            Some(expected_indices.as_slice())
        );
    }
    assert_eq!(
        scene[scene[mirrored].mesh],
        original[original[mirrored].mesh]
    );
}

fn uv_area([ax, ay]: [f64; 2], [bx, by]: [f64; 2], [cx, cy]: [f64; 2]) -> f64 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

fn outside_edge(a: &[[f64; 2]; 3], b: &[[f64; 2]; 3]) -> bool {
    (0..3).any(|edge| {
        b.iter()
            .all(|&point| uv_area(a[edge], a[(edge + 1) % 3], point) <= 0.0)
    })
}

#[test]
fn lightmap_atlases_have_disjoint_triangle_interiors_and_preserve_character_rows() {
    let (mut scene, _, _) = character();
    run(BatchMaterials::default(), &mut scene);
    let before = scene.clone();
    run(
        GenerateLightmapUv::default().with_resolution(512),
        &mut scene,
    );
    for mesh in &mut scene.meshes {
        let mut triangles = Vec::new();
        for draw in &mut mesh.primitives {
            assert_eq!(draw.texcoords.len(), 2);
            let channel = draw.texcoords.pop().unwrap();
            assert_eq!(channel.domain, AttributeDomain::Corner);
            let TexcoordValues::Vec2(uv) = channel.values else {
                panic!("expected UV1 rows")
            };
            assert_eq!(uv.len(), draw.corner_count());
            assert!(uv.iter().flatten().all(|&v| 0.0 < v && v < 1.0));
            for triangle in uv.as_chunks::<3>().0 {
                let triangle = triangle.map(|p| p.map(f64::from));
                assert!(uv_area(triangle[0], triangle[1], triangle[2]) > 0.0);
                for other in &triangles {
                    assert!(
                        outside_edge(&triangle, other) || outside_edge(other, &triangle),
                        "{:?} UV1 triangles overlap: {triangle:?} vs {other:?}",
                        mesh.name
                    );
                }
                triangles.push(triangle);
            }
        }
        assert!(triangles.len() >= INDICES.len() / 3);
    }
    assert_eq!(scene, before);
    assert_eq!(normal_bits(&scene), normal_bits(&before));
}

fn normal_bits(scene: &Scene) -> Vec<[u32; 3]> {
    scene
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.primitives)
        .flat_map(|draw| {
            draw.normals
                .as_ref()
                .unwrap()
                .values
                .iter()
                .map(|&value| value.map(f32::to_bits))
        })
        .collect()
}

#[test]
fn directx_conversion_flips_green_once_and_leaves_projected_normals_bit_exact() {
    let (mut scene, _, mirrored) = character();
    let matrix: Mat4 = scene.compute_world_transforms()[scene[mirrored].node];
    assert!(matrix.determinant3x3_f64() < 0.0);
    let normals = normal_bits(&scene);
    let pass = FlipNormalGreen::to_handedness(NormalMapHandedness::DirectX);
    run(pass, &mut scene);
    assert_eq!(normal_bits(&scene), normals);
    assert_eq!(
        scene.images[0].normal_handedness,
        NormalMapHandedness::DirectX
    );
    let ImageData::Pixels { bytes, .. } = &scene.images[0].data else {
        panic!("expected decoded normal map")
    };
    assert_eq!(bytes.as_ref(), DIRECTX_PIXELS);
    let converted = scene.clone();
    run(pass, &mut scene);
    assert_eq!(scene, converted);
    assert_eq!(normal_bits(&scene), normals);
}
