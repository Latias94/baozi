use baozi_core::{
    AttributeDomain, AuthoredTransform, Image, ImageData, InfluenceRows, LogicalMesh, Mat4,
    Material, MaterialVariant, MeshId, MetadataMap, MetadataValue, MorphDelta, MorphTargetDeltas,
    Node, Primitive, Scene, TangentAttribute, TangentBasis, TexcoordChannel, TexcoordValues,
    Texture, TextureBinding, TextureRole, TopologyKind, TypedAttribute, Vec2,
};
use baozi_postprocess::{
    CancellationToken, PackUvs, PassContext, Pipeline, PostProcessErrorKind,
    PostProcessFlags as Flags, PostProcessPass, UvPackDestination, UvPackLimits, UvPackScope,
    UvTexelDensity,
};

#[test]
fn default_appends_a_channel_and_preserves_the_source() {
    let mut triangle = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    triangle.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    });
    let original = triangle.texcoords[0].clone();
    let mut scene = Scene::new();
    scene.meshes.push(LogicalMesh::new(vec![triangle]));
    PackUvs::default()
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    let channels = &scene.meshes[0].primitives[0].texcoords;
    assert_eq!(channels.len(), 2);
    assert_eq!(channels[0], original);
    assert_ne!(channels[1], original);
}

fn rectangle(x: f32, y: f32, u: f32, v: f32) -> Primitive {
    let mut draw = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [x, 0.0, 0.0], [x, y, 0.0], [0.0, y, 0.0]].into(),
    );
    draw.indices = Some(vec![0, 1, 2, 0, 2, 3]);
    draw.texcoords.push(TexcoordChannel {
        name: Some("authored".into()),
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![[0.0, 0.0], [u, 0.0], [u, v], [0.0, v]]),
    });
    draw
}

fn stage_scene(draws: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(draws));
    scene
}

fn uv(draw: &Primitive, set: usize, corner: usize) -> [f64; 2] {
    let channel = &draw.texcoords[set];
    let row = if channel.domain == AttributeDomain::Vertex {
        draw.vertex_index(corner)
    } else {
        corner
    };
    match &channel.values {
        TexcoordValues::Vec2(values) => values[row].map(f64::from),
        TexcoordValues::Vec3(values) => [values[row][0], values[row][1]].map(f64::from),
        _ => panic!("unexpected encoding"),
    }
}

fn bounds(draw: &Primitive, set: usize, corners: impl IntoIterator<Item = usize>) -> [[f64; 2]; 2] {
    let mut lower = [f64::INFINITY; 2];
    let mut upper = [f64::NEG_INFINITY; 2];
    for [u, v] in corners.into_iter().map(|corner| uv(draw, set, corner)) {
        lower = [lower[0].min(u), lower[1].min(v)];
        upper = [upper[0].max(u), upper[1].max(v)];
    }
    [lower, upper]
}

fn area([[u0, v0], [u1, v1]]: [[f64; 2]; 2]) -> f64 {
    (u1 - u0) * (v1 - v0)
}

fn assert_separated(a: [[f64; 2]; 2], b: [[f64; 2]; 2], resolution: u32, padding: u32) {
    let r = f64::from(resolution);
    let p = f64::from(padding);
    for [lower, upper] in [a, b] {
        for axis in 0..2 {
            assert!(
                lower[axis] * r >= p && upper[axis] * r <= r - p,
                "{lower:?} {upper:?}"
            );
        }
    }
    let [[ax0, ay0], [ax1, ay1]] = a;
    let [[bx0, by0], [bx1, by1]] = b;
    assert!(
        (bx0 - ax1).max(ax0 - bx1).max(by0 - ay1).max(ay0 - by1) * r >= 2.0 * p,
        "{a:?} {b:?}"
    );
}

fn replace() -> PackUvs {
    PackUvs::default().with_destination(UvPackDestination::Replace(0))
}

fn reject_unchanged(pass: PackUvs, scene: &mut Scene, contains: &str) {
    let before = scene.clone();
    let error = pass.run(scene, &mut PassContext::new()).unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
    assert!(error.to_string().contains(contains), "{error}");
    assert_eq!(*scene, before);
}

#[test]
fn procedural_parts_pack_with_pixel_padding_and_equal_mesh_local_density() {
    let mut scene = stage_scene(vec![
        rectangle(2.0, 1.0, 1.0, 1.0),
        rectangle(1.0, 1.0, 8.0, 8.0),
    ]);
    let steel = scene.add_material(Material::default());
    let mut painted = Material::default();
    painted.name = Some("painted".into());
    let painted = scene.add_material(painted);
    for draw in &mut scene.meshes[0].primitives {
        draw.material = Some(steel);
    }
    let mut part = rectangle(1.0, 1.0, 0.5, 0.5);
    part.material = Some(painted);
    scene.add_mesh(LogicalMesh::new(vec![part]));
    let mut third = rectangle(1.0, 1.0, 2.0, 2.0);
    third.material = Some(steel);
    scene.add_mesh(LogicalMesh::new(vec![third]));
    let original = scene.clone();
    let (resolution, padding) = (127, 3);
    let pass = replace()
        .with_target_resolution(resolution)
        .with_padding_px(padding);
    pass.run(&mut scene, &mut PassContext::new()).unwrap();
    scene.validate().unwrap();
    let left = bounds(&scene.meshes[0].primitives[0], 0, 0..6);
    let right = bounds(&scene.meshes[0].primitives[1], 0, 0..6);
    let another_mesh = bounds(&scene.meshes[2].primitives[0], 0, 0..6);
    for (a, b) in [(left, right), (left, another_mesh), (right, another_mesh)] {
        assert_separated(a, b, resolution, padding);
    }
    assert!((area(left) / area(right) - 2.0).abs() < 1e-6);
    assert!((area(right) / area(another_mesh) - 1.0).abs() < 1e-6);
    assert!(area(bounds(&scene.meshes[1].primitives[0], 0, 0..6)) > area(left));
    let mut repeated = original.clone();
    pass.run(&mut repeated, &mut PassContext::new()).unwrap();
    assert_eq!(scene, repeated);
    let mut global = original;
    pass.with_scope(UvPackScope::GlobalScene)
        .run(&mut global, &mut PassContext::new())
        .unwrap();
    let painted = bounds(&global.meshes[1].primitives[0], 0, 0..6);
    for draw in &global.meshes[0].primitives {
        assert_separated(bounds(draw, 0, 0..6), painted, resolution, padding);
    }
}

fn textured_scene() -> Scene {
    let mut scene = stage_scene(vec![rectangle(1.0, 1.0, 1.0, 1.0)]);
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "asymmetric.png".into(),
        media_type: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut material = Material::default();
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let material = scene.add_material(material);
    scene.meshes[0].primitives[0].material = Some(material);
    scene
}

fn fallback_metadata(core: Option<u32>, override_uv: u32) -> MetadataMap {
    let mut slot = MetadataMap::from([(
        "KHR_texture_transform".into(),
        MetadataValue::Map(MetadataMap::from([(
            "texCoord".into(),
            MetadataValue::Uint(override_uv.into()),
        )])),
    )]);
    if let Some(core) = core {
        slot.insert("texCoord".into(), MetadataValue::Uint(core.into()));
    }
    MetadataMap::from([(
        "pbrMetallicRoughness".into(),
        MetadataValue::Map(MetadataMap::from([(
            "baseColorTexture".into(),
            MetadataValue::Map(slot),
        )])),
    )])
}

#[test]
fn texture_bindings_and_gltf_fallbacks_protect_replacement() {
    let mut scene = textured_scene();
    scene.validate().unwrap();
    reject_unchanged(replace(), &mut scene, "texture binding");
    let original = scene.clone();
    PackUvs::default()
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(scene.materials, original.materials);
    assert_eq!(
        scene.meshes[0].primitives[0].texcoords[0],
        original.meshes[0].primitives[0].texcoords[0]
    );
    assert_eq!(scene.meshes[0].primitives[0].texcoords.len(), 2);
    scene.validate().unwrap();
    let variant = scene.add_material_variant(MaterialVariant::default());
    let draw = &mut scene.meshes[0].primitives[0];
    draw.material_variants
        .push((variant, draw.material.take().unwrap()));
    reject_unchanged(replace(), &mut scene, "variant material texture binding");

    scene.materials[0].bindings[0].uv_set = 1;
    for fallback in [Some(0), None] {
        scene.materials[0].metadata = fallback_metadata(fallback, 1);
        scene.validate().unwrap();
        reject_unchanged(replace(), &mut scene, "glTF fallback");
    }
    scene.materials[0].metadata = fallback_metadata(Some(2), 1);
    reject_unchanged(PackUvs::default(), &mut scene, "glTF fallback");
}

#[test]
fn new_destinations_require_a_common_next_index() {
    let mut scene = stage_scene(vec![rectangle(1.0, 1.0, 1.0, 1.0); 2]);
    reject_unchanged(
        PackUvs::default().with_destination(UvPackDestination::NewSet(0)),
        &mut scene,
        "safe contiguous",
    );
    reject_unchanged(
        PackUvs::default().with_destination(UvPackDestination::NewSet(2)),
        &mut scene,
        "safe contiguous",
    );
    PackUvs::default()
        .with_destination(UvPackDestination::NewSet(1))
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    scene.meshes[0].primitives[0].texcoords.pop();
    reject_unchanged(PackUvs::default(), &mut scene, "safe contiguous");
    let mut scene = textured_scene();
    scene.materials[0].bindings[0].uv_set = 1;
    reject_unchanged(PackUvs::default(), &mut scene, "texture binding");
    scene.materials[0].bindings[0].uv_set = 0;
    scene.meshes[0].primitives[0].tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, 1.0]; 4],
        TangentBasis::MikkTSpace(1),
    ));
    reject_unchanged(PackUvs::default(), &mut scene, "existing tangent basis");
}

#[test]
fn point_contact_promotes_only_the_target_uv_and_preserves_vec3_w_and_deformation() {
    let mut draw = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
        ]
        .into(),
    );
    draw.indices = Some(vec![0, 1, 2, 0, 3, 4]);
    draw.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec3(vec![
            [0.0, 0.0, -0.0],
            [1.0, 0.0, 1.0],
            [0.0, 1.0, -2.0],
            [1.0, 0.0, 3.0],
            [0.0, 1.0, 4.0],
        ]),
    });
    draw.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 5],
    ));
    draw.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3, 4, 5],
        vec![0; 5],
        vec![1.0; 5],
    ));
    draw.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[0.0, 0.0, 1.0]; 5]))),
    );
    let mut scene = stage_scene(vec![draw.clone()]);
    PackUvs::default()
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    let result = &mut scene.meshes[0].primitives[0];
    assert_separated(bounds(result, 1, 0..3), bounds(result, 1, 3..6), 1024, 2);
    let packed = result.texcoords.pop().unwrap();
    assert_eq!(packed.domain, AttributeDomain::Corner);
    let TexcoordValues::Vec3(values) = packed.values else {
        panic!("lost Vec3 width");
    };
    assert_eq!(
        values
            .iter()
            .map(|row| row[2].to_bits())
            .collect::<Vec<_>>(),
        [-0.0_f32, 1.0, -2.0, -0.0, 3.0, 4.0].map(f32::to_bits)
    );
    assert_eq!(*result, draw);
}

#[test]
fn corner_domain_requires_both_endpoints_to_match_and_face_domain_is_degenerate() {
    let mut draw = rectangle(1.0, 1.0, 1.0, 1.0);
    draw.texcoords[0].domain = AttributeDomain::Corner;
    draw.texcoords[0].values = TexcoordValues::Vec3(vec![
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 2.0],
        [1.0, 1.0, 3.0],
        [0.0, 0.0, 4.0],
        [2.0, 1.0, 5.0],
        [0.0, 1.0, 6.0],
    ]);
    let mut scene = stage_scene(vec![draw]);
    replace().run(&mut scene, &mut PassContext::new()).unwrap();
    let draw = &mut scene.meshes[0].primitives[0];
    assert_eq!(draw.texcoords[0].domain, AttributeDomain::Corner);
    let TexcoordValues::Vec3(values) = &draw.texcoords[0].values else {
        panic!("lost Vec3 width");
    };
    assert_eq!(
        values.iter().map(|row| row[2]).collect::<Vec<_>>(),
        [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
    );
    assert_separated(bounds(draw, 0, 0..3), bounds(draw, 0, 3..6), 1024, 2);
    draw.texcoords[0].domain = AttributeDomain::Face;
    draw.texcoords[0].values = TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 1.0]]);
    reject_unchanged(replace(), &mut scene, "constant Face-domain");
}

#[test]
fn nonmanifold_edges_and_unindexed_coincidence_do_not_weld() {
    let mut draw = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
        ]
        .into(),
    );
    draw.indices = Some(vec![0, 1, 2, 1, 0, 3, 0, 1, 4]);
    draw.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
            [0.0, 1.0],
            [0.0, 1.0],
        ]),
    });
    let mut scene = stage_scene(vec![draw]);
    replace().run(&mut scene, &mut PassContext::new()).unwrap();
    let draw = &scene.meshes[0].primitives[0];
    for a in 0..3 {
        for b in 0..a {
            assert_separated(
                bounds(draw, 0, 3 * a..3 * a + 3),
                bounds(draw, 0, 3 * b..3 * b + 3),
                1024,
                2,
            );
        }
    }
    let mut draw = Primitive::new(
        TopologyKind::Triangles,
        [[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
            .repeat(2)
            .into(),
    );
    draw.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2([[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]].repeat(2)),
    });
    let mut scene = stage_scene(vec![draw]);
    replace().run(&mut scene, &mut PassContext::new()).unwrap();
    let draw = &scene.meshes[0].primitives[0];
    assert_eq!(draw.texcoords[0].domain, AttributeDomain::Vertex);
    assert_separated(bounds(draw, 0, 0..3), bounds(draw, 0, 3..6), 1024, 2);
}

#[test]
fn strips_fans_and_concave_polygons_pack_without_topology_edits() {
    for (topology, vertices) in [
        (TopologyKind::TriangleStrip, vec![0, 1, 3, 2]),
        (TopologyKind::TriangleFan, vec![0, 1, 2, 3]),
    ] {
        let mut draw = rectangle(1.0, 1.0, 1.0, 1.0);
        draw.topology = topology;
        draw.indices = Some(vertices.clone());
        let mut line = Primitive::new(
            TopologyKind::Lines,
            vec![[0.0_f32; 3], [1.0, 0.0, 0.0]].into(),
        );
        line.material = None;
        let mut scene = stage_scene(vec![draw, line.clone()]);
        replace()
            .with_limits(UvPackLimits::default().with_max_islands(1))
            .run(&mut scene, &mut PassContext::new())
            .unwrap();
        assert_eq!(scene.meshes[0].primitives[0].topology, topology);
        assert_eq!(scene.meshes[0].primitives[0].indices, Some(vertices));
        assert_eq!(scene.meshes[0].primitives[1], line);
        scene.validate().unwrap();
    }
    let points = [
        [0.0, 0.0],
        [3.0, 0.0],
        [3.0, 3.0],
        [2.0, 3.0],
        [2.0, 1.0],
        [1.0, 1.0],
        [1.0, 3.0],
        [0.0, 3.0],
    ];
    let mut polygon = Primitive::new(
        TopologyKind::Polygons,
        points.map(|[x, y]| [x, y, 0.0_f32]).to_vec().into(),
    );
    polygon.polygon_face_sizes = Some(vec![8]);
    polygon.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Corner,
        values: TexcoordValues::Vec2(points.map(|[x, y]| [x * 3.0, y]).to_vec()),
    });
    let mut scene = stage_scene(vec![polygon, rectangle(1.0, 1.0, 1.0, 1.0)]);
    replace().run(&mut scene, &mut PassContext::new()).unwrap();
    let draws = &scene.meshes[0].primitives;
    let polygon_area = (0..8)
        .map(|i| {
            let [x, y] = uv(&draws[0], 0, i);
            let [u, v] = uv(&draws[0], 0, (i + 1) % 8);
            x * v - y * u
        })
        .sum::<f64>()
        .abs()
        * 0.5;
    assert!((polygon_area / area(bounds(&draws[1], 0, 0..6)) - 7.0).abs() < 1e-5);
    assert_eq!(draws[0].polygon_face_sizes.as_deref(), Some([8].as_slice()));
    scene.validate().unwrap();
}

#[test]
fn intra_island_fold_and_zero_area_fail_atomically() {
    let mut draw = rectangle(1.0, 1.0, 1.0, 1.0);
    let TexcoordValues::Vec2(values) = &mut draw.texcoords[0].values else {
        unreachable!()
    };
    values[3] = values[1];
    let mut scene = stage_scene(vec![rectangle(1.0, 1.0, 1.0, 1.0), draw]);
    reject_unchanged(replace(), &mut scene, "overlapping triangles");
    scene.meshes[0].primitives[1].texcoords[0].values =
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0]]);
    reject_unchanged(replace(), &mut scene, "zero UV area");
}

#[test]
fn f32_quantization_can_reject_a_layout_without_installing_partial_output() {
    let mut scene = stage_scene(vec![
        rectangle(1.0, 1.0, 1.0, 1.0),
        rectangle(1.0, 1.0, f32::MIN_POSITIVE, f32::MIN_POSITIVE),
    ]);
    reject_unchanged(
        replace().with_texel_density(UvTexelDensity::PreserveRelative),
        &mut scene,
        "lost triangle area or orientation at f32 precision",
    );
}

#[test]
fn nonmonotonic_bssf_search_keeps_a_feasible_layout_at_both_resolutions() {
    for resolution in [12, 13] {
        let mut scene = stage_scene(vec![
            rectangle(10.0, 6.0, 10.0, 6.0),
            rectangle(3.0, 12.0, 3.0, 12.0),
            rectangle(2.0, 12.0, 2.0, 12.0),
        ]);
        replace()
            .with_target_resolution(resolution)
            .with_padding_px(0)
            .with_texel_density(UvTexelDensity::PreserveRelative)
            .run(&mut scene, &mut PassContext::new())
            .unwrap();
        let draws = &scene.meshes[0].primitives;
        let rects = draws
            .iter()
            .map(|draw| bounds(draw, 0, 0..6))
            .collect::<Vec<_>>();
        for i in 0..3 {
            for j in 0..i {
                assert_separated(rects[i], rects[j], resolution, 0);
            }
        }
        let pixel_scale = (area(rects[0]) / 60.0).sqrt() * f64::from(resolution);
        assert!(
            pixel_scale > 0.99,
            "lost the feasible scale at R={resolution}: {pixel_scale}"
        );
        assert!((area(rects[0]) / area(rects[1]) - 60.0 / 36.0).abs() < 1e-6);
    }
}

#[test]
fn per_material_groups_duplicates_and_transitive_variant_links() {
    let mut scene = stage_scene(vec![rectangle(1.0, 1.0, 1.0, 1.0); 4]);
    let mut same = Material::default();
    same.source_index = Some(3);
    let a = scene.add_material(same.clone());
    same.source_index = Some(7);
    let duplicate = scene.add_material(same);
    let mut b = Material::default();
    b.name = Some("Alternate".into());
    let b = scene.add_material(b);
    let mut c = Material::default();
    c.name = Some("Third".into());
    let c = scene.add_material(c);
    let variant = scene.add_material_variant(MaterialVariant::default());
    let draws = &mut scene.meshes[0].primitives;
    for (draw, material) in draws.iter_mut().zip([a, duplicate, b, c]) {
        draw.material = Some(material);
    }
    draws[1].material_variants.push((variant, b));
    draws[2].material_variants.push((variant, c));
    replace().run(&mut scene, &mut PassContext::new()).unwrap();
    let draws = &scene.meshes[0].primitives;
    for (i, a) in draws.iter().enumerate() {
        for b in &draws[..i] {
            assert_separated(bounds(a, 0, 0..6), bounds(b, 0, 0..6), 1024, 2);
        }
    }
}

#[test]
fn pipeline_packs_after_uv_baking_and_keeps_tangents_aligned_to_uv0() {
    let mut scene = textured_scene();
    scene.materials[0].bindings[0].transform.offset = Vec2::new(0.25, 0.0);
    let texture = scene.materials[0].bindings[0].texture;
    scene.materials[0]
        .bindings
        .push(TextureBinding::new(TextureRole::Normal, texture));
    let draw = &mut scene.meshes[0].primitives[0];
    draw.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 4],
    ));
    draw.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, 1.0]; 4],
        TangentBasis::MikkTSpace(0),
    ));
    let before = draw.tangents.clone();
    Pipeline::new()
        .with_flags(Flags::BAKE_TEXTURE_TRANSFORMS | Flags::GENERATE_TANGENTS)
        .insert_before(
            Flags::GENERATE_TANGENTS,
            PackUvs::default().with_source_set(1),
        )
        .run(&mut scene)
        .unwrap();
    let draw = &scene.meshes[0].primitives[0];
    assert_eq!(draw.tangents, before);
    assert_eq!(draw.texcoords.len(), 3);
    assert_eq!(uv(draw, 0, 0), [0.0, 0.0]);
    assert_eq!(uv(draw, 1, 0), [0.25, 0.0]);
    assert_ne!(uv(draw, 2, 0), uv(draw, 1, 0));
    scene.validate().unwrap();

    let mut scene = stage_scene(vec![rectangle(1.0, 1.0, 1.0, 1.0)]);
    Pipeline::new()
        .with_flags(Flags::GENERATE_NORMALS | Flags::GENERATE_TANGENTS)
        .insert_before(Flags::GENERATE_TANGENTS, PackUvs::default())
        .run(&mut scene)
        .unwrap();
    let tangents = scene.meshes[0].primitives[0].tangents.as_ref().unwrap();
    assert_eq!(tangents.basis, TangentBasis::MikkTSpace(0));
    assert!(
        tangents
            .values
            .iter()
            .all(|[x, y, z, w]| (*x - 1.0).abs() < 1e-6
                && y.abs() < 1e-6
                && z.abs() < 1e-6
                && w.abs() == 1.0)
    );
}

#[test]
fn replace_rejects_unknown_frames_and_morph_directions_and_clears_rebuildable_frames() {
    let mut draw = rectangle(1.0, 1.0, 1.0, 1.0);
    draw.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 4],
    ));
    draw.bitangents = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 1.0, 0.0]; 4],
    ));
    let mut scene = stage_scene(vec![draw]);
    for basis in [TangentBasis::Unknown, TangentBasis::SignInW] {
        scene.meshes[0].primitives[0].tangents = Some(TangentAttribute::new(
            AttributeDomain::Vertex,
            vec![[1.0, 0.0, 0.0, 1.0]; 4],
            basis,
        ));
        reject_unchanged(replace(), &mut scene, "unknown tangent");
    }
    scene.meshes[0].primitives[0]
        .tangents
        .as_mut()
        .unwrap()
        .basis = TangentBasis::MikkTSpace(0);
    let delta = || Some(MorphDelta::Dense(vec![[0.0, 0.0, 1.0]; 4]));
    for target in [
        MorphTargetDeltas::default().with_normals(delta()),
        MorphTargetDeltas::default().with_tangents(delta()),
    ] {
        scene.meshes[0].primitives[0].morph_deltas = vec![target];
        reject_unchanged(replace(), &mut scene, "morph normal or tangent");
    }
    scene.meshes[0].primitives[0].morph_deltas.clear();
    replace().run(&mut scene, &mut PassContext::new()).unwrap();
    let draw = &scene.meshes[0].primitives[0];
    assert!(draw.tangents.is_none());
    assert!(draw.bitangents.is_none());
    assert!(draw.normals.is_some());
    Pipeline::new()
        .with_flags(Flags::GENERATE_TANGENTS)
        .run(&mut scene)
        .unwrap();
    assert_eq!(
        scene.meshes[0].primitives[0]
            .tangents
            .as_ref()
            .unwrap()
            .basis,
        TangentBasis::MikkTSpace(0)
    );
}

#[test]
fn density_warning_accounts_for_parent_scale() {
    let mut scene = stage_scene(vec![rectangle(1.0, 1.0, 1.0, 1.0)]);
    let mut parent = Node::new();
    let mut matrix = Mat4::IDENTITY;
    matrix.columns[0][0] = 10.0;
    parent.transform = AuthoredTransform::Matrix(matrix);
    let root = scene.add_root_node(parent);
    let child = scene.add_child_node(root, Node::new()).unwrap();
    scene.add_mesh_instance(child, MeshId(0)).unwrap();
    let mut context = PassContext::new();
    replace().run(&mut scene, &mut context).unwrap();
    assert!(
        context
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.code == "pack_uvs.nonuniform_instance_scale")
    );
}

#[test]
fn invalid_config_limits_infeasibility_and_cancellation_leave_the_scene_untouched() {
    let mut scene = stage_scene(vec![rectangle(1.0, 1.0, 1.0, 1.0); 2]);
    reject_unchanged(
        replace().with_target_resolution(0),
        &mut scene,
        "configuration",
    );
    reject_unchanged(
        replace().with_target_resolution(8).with_padding_px(4),
        &mut scene,
        "configuration",
    );
    let limits = UvPackLimits::default();
    for (limits, field) in [
        (limits.with_max_islands(1), "max_islands"),
        (limits.with_max_comparisons(1), "max_comparisons"),
        (limits.with_max_free_rects(1), "max_free_rects"),
        (limits.with_max_scratch_bytes(1), "max_scratch_bytes"),
    ] {
        reject_unchanged(replace().with_limits(limits), &mut scene, field);
    }
    reject_unchanged(
        replace().with_target_resolution(5).with_padding_px(2),
        &mut scene,
        "bounded search found no feasible layout",
    );
    let before = scene.clone();
    let token = CancellationToken::new();
    let cancel_before_commit = |progress: baozi_postprocess::PostProcessProgress<'_>| {
        if progress.fraction >= 0.99 {
            token.cancel();
        }
    };
    let mut context = PassContext::new()
        .with_cancellation(token.clone())
        .with_progress(&cancel_before_commit);
    let error = PackUvs::default()
        .run(&mut scene, &mut context)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, before);
}

#[test]
fn extreme_f64_scales_normalize_density_without_overflow_or_underflow() {
    let make_tri = |scale: f64| {
        let mut draw = Primitive::new(
            TopologyKind::Triangles,
            baozi_core::Positions::F64(vec![[0.0, 0.0, 0.0], [scale, 0.0, 0.0], [0.0, scale, 0.0]]),
        );
        draw.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        ));
        stage_scene(vec![draw])
    };
    let mut unit_scene = make_tri(1.0);
    replace()
        .run(&mut unit_scene, &mut PassContext::new())
        .unwrap();
    let expected = unit_scene.meshes[0].primitives[0].texcoords[0].clone();
    for scale in [1e200, 1e-200] {
        let mut scene = make_tri(scale);
        replace().run(&mut scene, &mut PassContext::new()).unwrap();
        assert_eq!(
            scene.meshes[0].primitives[0].texcoords[0], expected,
            "scale={scale}"
        );
    }
}

#[test]
fn animated_anisotropy_strength_protects_uv0_and_tangent_frame() {
    use baozi_core::{
        AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
        AnisotropyFactors,
    };

    let mut draw = rectangle(1.0, 1.0, 1.0, 1.0);
    draw.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]),
    ));
    draw.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 4],
    ));
    draw.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, 1.0]; 4],
        TangentBasis::MikkTSpace(0),
    ));
    let mut scene = stage_scene(vec![draw]);
    let mut mat = Material::default();
    mat.anisotropy = Some(AnisotropyFactors {
        strength: 0.0,
        rotation: 0.0,
    });
    let mat_id = scene.add_material(mat);
    scene.meshes[0].primitives[0].material = Some(mat_id);
    let clip = AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer(
                "/materials/0/extensions/KHR_materials_anisotropy/anisotropyStrength".into(),
            ),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 1.0]),
        )],
    );
    scene.animations.push(clip);
    reject_unchanged(replace().with_source_set(1), &mut scene, "anisotropy");
}

#[test]
fn replace_rejects_non_finite_referenced_normals_before_clearing_tangents() {
    let mut draw = rectangle(1.0, 1.0, 1.0, 1.0);
    draw.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![
            [0.0, 0.0, 1.0],
            [f32::NAN, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
        ],
    ));
    draw.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, 1.0]; 4],
        TangentBasis::MikkTSpace(0),
    ));
    let mut scene = stage_scene(vec![draw]);
    let expected_tangents = scene.meshes[0].primitives[0].tangents.clone();
    let expected_texcoords = scene.meshes[0].primitives[0].texcoords.clone();
    let err = replace()
        .run(&mut scene, &mut PassContext::new())
        .unwrap_err()
        .to_string();
    assert!(err.contains("non-finite"), "unexpected error: {err}");
    assert_eq!(scene.meshes[0].primitives[0].tangents, expected_tangents);
    assert_eq!(scene.meshes[0].primitives[0].texcoords, expected_texcoords);
}

#[test]
fn global_scene_ignores_unused_materials_under_tight_comparison_budget() {
    let mut scene = stage_scene(vec![rectangle(1.0, 1.0, 1.0, 1.0)]);
    for _ in 0..100_000 {
        scene.add_material(Material::default());
    }
    let pass = replace()
        .with_scope(UvPackScope::GlobalScene)
        .with_limits(UvPackLimits::default().with_max_comparisons(1_024));
    pass.run(&mut scene, &mut PassContext::new()).unwrap();
}

#[test]
fn per_material_dedup_handles_ten_thousand_identical_materials_within_default_budget() {
    let mut draw = rectangle(1.0, 1.0, 1.0, 1.0);
    let mut scene = stage_scene(vec![]);
    let first = scene.add_material(Material::default());
    draw.material = Some(first);
    for i in 1..10_001u32 {
        let id = scene.add_material(Material::default());
        draw.material_variants
            .push((baozi_core::MaterialVariantId(i), id));
    }
    scene.meshes[0].primitives.push(draw);
    replace()
        .with_scope(UvPackScope::PerMaterial)
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
}
