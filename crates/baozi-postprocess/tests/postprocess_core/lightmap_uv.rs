use baozi_core::{
    AttributeDomain, LogicalMesh, Primitive, Scene, TexcoordChannel, TexcoordValues, TopologyKind,
};
use baozi_postprocess::{
    BatchMaterials, CancellationToken, GenerateLightmapUv, PassContext, PassStage, Pipeline,
    PostProcessBudget, PostProcessErrorKind, PostProcessPass, PostProcessProgress,
};

fn draw(positions: Vec<[f32; 3]>, indices: Option<Vec<u32>>) -> Primitive {
    let uv0 = vec![[-0.0, 0.25]; positions.len()];
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = indices;
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uv0),
    ));
    primitive.texcoords[0].name = Some("authored".into());
    primitive
}

fn quad(offset: f32) -> Primitive {
    let a = [offset, 0.0, 0.0];
    let b = [offset + 2.0, 0.0, 0.0];
    let c = [offset + 2.0, 1.0, 0.0];
    let d = [offset, 1.0, 0.0];
    draw(vec![a, b, c, [offset, -0.0, 0.0], c, d], None)
}

fn scene(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(primitives));
    scene
}

fn uv_rows(primitive: &Primitive, set: usize) -> &[[f32; 2]] {
    let TexcoordValues::Vec2(rows) = &primitive.texcoords[set].values else {
        panic!("expected two-component UVs");
    };
    rows
}

fn uv_bytes(rows: &[[f32; 2]]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn bounds(rows: &[[f32; 2]]) -> [[f64; 2]; 2] {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for row in rows {
        for axis in 0..2 {
            min[axis] = min[axis].min(f64::from(row[axis]));
            max[axis] = max[axis].max(f64::from(row[axis]));
        }
    }
    [min, max]
}

fn assert_atlas(charts: &[&[[f32; 2]]], resolution: u32, gutter: u32) {
    let resolution = f64::from(resolution);
    let gutter = f64::from(gutter);
    let bounds: Vec<_> = charts.iter().map(|rows| bounds(rows)).collect();
    for (id, &[min, max]) in bounds.iter().enumerate() {
        for axis in 0..2 {
            assert!(min[axis] > 0.0 && max[axis] < 1.0);
            assert!(min[axis] * resolution >= gutter);
            assert!((1.0 - max[axis]) * resolution >= gutter);
        }
        for &[other_min, other_max] in &bounds[..id] {
            let gap = (0..2)
                .map(|axis| (min[axis] - other_max[axis]).max(other_min[axis] - max[axis]))
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(gap > 0.0 && gap * resolution >= 2.0 * gutter);
        }
    }
    for rows in charts {
        for triangle in rows.as_chunks::<3>().0 {
            let [[ax, ay], [bx, by], [cx, cy]] = [triangle[0], triangle[1], triangle[2]];
            assert!((bx - ax) * (cy - ay) - (by - ay) * (cx - ax) > 0.0);
        }
    }
}

#[test]
fn batched_parts_have_disjoint_charts_and_keep_exact_uv0() {
    let mut source = scene(vec![quad(0.0), quad(4.0)]);
    BatchMaterials::default()
        .run(&mut source, &mut PassContext::new())
        .unwrap();
    let [batched] = source.meshes[0].primitives.as_slice() else {
        panic!("expected one batched primitive");
    };
    assert_eq!(batched.corner_count(), 12);
    let mut tilted = draw(
        vec![[0.0, 0.0, 4.0], [3.0, 0.0, 8.0], [0.0, 2.0, 4.0]],
        Some(vec![0, 1, 2]),
    );
    tilted.texcoords[0].domain = AttributeDomain::Corner;
    source.meshes[0].primitives.push(tilted);

    let (resolution, gutter) = (127, 3);
    let pass = GenerateLightmapUv::default()
        .with_resolution(resolution)
        .with_gutter_px(gutter);
    let mut output = source.clone();
    Pipeline::new()
        .with_stage(PassStage::Finalize, pass)
        .run(&mut output)
        .unwrap();
    let mut repeated = source.clone();
    pass.run(&mut repeated, &mut PassContext::new()).unwrap();
    let [batched, tilted] = output.meshes[0].primitives.as_slice() else {
        unreachable!()
    };
    let uv = uv_rows(batched, 1);
    let tilt_uv = uv_rows(tilted, 1);
    assert_atlas(&[&uv[..6], &uv[6..], tilt_uv], resolution, gutter);
    for start in [0, 6] {
        assert_eq!(uv[start], uv[start + 3]);
        assert_eq!(uv[start + 2], uv[start + 4]);
    }
    let length = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    assert!((length(tilt_uv[0], tilt_uv[1]) / length(tilt_uv[0], tilt_uv[2]) - 2.5).abs() < 1e-5);

    for (index, primitive) in output.meshes[0].primitives.iter_mut().enumerate() {
        let original = &source.meshes[0].primitives[index];
        let again = &repeated.meshes[0].primitives[index];
        assert_eq!(primitive.texcoords[1].domain, AttributeDomain::Corner);
        assert_eq!(uv_rows(primitive, 1).len(), primitive.corner_count());
        assert_eq!(uv_bytes(uv_rows(primitive, 1)), uv_bytes(uv_rows(again, 1)));
        assert_eq!(
            uv_bytes(uv_rows(primitive, 0)),
            uv_bytes(uv_rows(original, 0))
        );
        primitive.texcoords.pop();
    }
    assert_eq!(output, source);
}

#[test]
fn cuts_crease_and_caps_normal_drift_from_the_chart_plane() {
    let mut positions = vec![[0.0_f32, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let mut indices = Vec::new();
    for (i, degrees) in [0.0_f32, 40.0, 80.0, 120.0].into_iter().enumerate() {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let first = 2 * i;
        let [x, _, z] = positions[first];
        positions.extend([[x + cos, 0.0, z + sin], [x + cos, 1.0, z + sin]]);
        let a = first as u32;
        indices.extend([a, a + 2, a + 3, a, a + 3, a + 1]);
    }
    positions.push([0.0, 0.0, -1.0]);
    indices.extend([0, 1, 10]);
    let mut scene = scene(vec![draw(positions, Some(indices))]);
    GenerateLightmapUv::default()
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    let uv = uv_rows(&scene.meshes[0].primitives[0], 1);
    assert_eq!(uv[1], uv[6]);
    assert_eq!(uv[13], uv[18]);
    assert_atlas(&[&uv[..12], &uv[12..24], &uv[24..]], 256, 2);
}

#[test]
fn splits_overlapping_projections_even_when_the_normals_are_compatible() {
    let path = [
        [1.0, 0.0],
        [0.0, 1.0],
        [-1.0, 0.0],
        [0.0, -1.0],
        [1.0, 0.0],
        [0.0, 1.0],
    ];
    let mut positions = Vec::new();
    for (step, segment) in path.windows(2).enumerate() {
        let [[ax, ay], [bx, by]] = [segment[0], segment[1]];
        let (z0, z1) = (step as f32 * 0.1, (step + 1) as f32 * 0.1);
        let (a, b) = ([ax, ay, z0], [2.0 * ax, 2.0 * ay, z0]);
        let (c, d) = ([2.0 * bx, 2.0 * by, z1], [bx, by, z1]);
        positions.extend([a, b, c, a, c, d]);
    }
    let mut scene = scene(vec![draw(positions, None)]);
    GenerateLightmapUv::default()
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    let uv = uv_rows(&scene.meshes[0].primitives[0], 1);
    // The first and last sections occupy the same footprint at different heights.
    assert_atlas(&[&uv[..3], &uv[24..27]], 256, 2);
}

#[test]
fn isolated_boolean_slivers_keep_positive_uv_area() {
    let needle = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f64, 0.0, 1.0],
            [0.0001, 0.0, 1.0],
            [0.00005, 1e-12, 1.0],
        ]
        .into(),
    );
    // A nearly collinear triangle from a boolean-cut corner can run diagonally
    // across its projected bounds, even when neither extent is small.
    let diagonal = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.12559314575050762_f64, -0.33399999999999996, 0.29675],
            [
                0.13354287184321015,
                -0.33789842743270654,
                0.2943134828545584,
            ],
            [0.13374999999999998, -0.33799999999999997, 0.29425],
        ]
        .into(),
    );
    let mut scene = scene(vec![quad(0.0), diagonal, needle]);
    let original = scene.clone();
    let resolution = 127;
    GenerateLightmapUv::default()
        .with_resolution(resolution)
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    scene.validate().unwrap();
    let primitives = &scene.meshes[0].primitives;
    assert_atlas(
        &primitives
            .iter()
            .map(|draw| uv_rows(draw, 1))
            .collect::<Vec<_>>(),
        resolution,
        2,
    );
    for (before, after) in original.meshes[0].primitives.iter().zip(primitives) {
        assert_eq!(before.positions, after.positions);
        assert_eq!(before.indices, after.indices);
    }
}

#[test]
fn sliver_on_shared_edge_keeps_the_remaining_chart() {
    let a = [0.0_f64, 0.0, 0.0];
    let b = [1.0, 0.0, 0.0];
    let c = [1.0, 1.0, 0.0];
    let d = [0.0, 1.0, 0.0];
    let e = [0.5, -1e-12, 0.0];
    let primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![a, b, c, a, c, d, b, a, e].into(),
    );
    let mut scene = scene(vec![primitive]);
    GenerateLightmapUv::default()
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    let uv = uv_rows(&scene.meshes[0].primitives[0], 1);
    assert_eq!(uv[0], uv[3]);
    assert_eq!(uv[2], uv[4]);
    assert_atlas(&[&uv[..6], &uv[6..]], 256, 2);
    scene.validate().unwrap();
}

#[test]
fn watertight_boolean_corner_keeps_nonincident_uv_edges_apart() {
    // The first and last spokes bound the narrow notch in a Boolean-cut corner.
    // They end at different distances from the center, so rounding can make
    // the last spoke cross the first even while every triangle keeps its area.
    let ring = [
        [-0.0001292532581320955, -0.00004995548317266023],
        [-0.00007354599389613968, 0.00016053227256679697],
        [0.000004523176328102229, 0.00014456314422973298],
        [0.000010297827021331482, 0.000022999172230171552],
        [0.000014090884154067033, 0.000005447189704108816],
        [0.0000015307805891214387, -0.000051296371156819774],
        [-0.00011780162149127735, -0.000045539213345220036],
    ]
    .map(|[x, y]| [x, y, 0.0_f64]);
    let center = [0.0; 3];
    let apex = [0.0, 0.0, -0.001];
    let mut positions = Vec::new();
    for [a, b] in ring.array_windows() {
        positions.extend([center, *b, *a]);
    }
    let rim: Vec<_> = ring.into_iter().chain([center, ring[0]]).collect();
    for [a, b] in rim.array_windows() {
        positions.extend([apex, *a, *b]);
    }
    let corner = Primitive::new(TopologyKind::Triangles, positions.into());
    // Neighboring charts reduce the packed scale and move the corner away from zero.
    let size = 0.1463_f64;
    let mut primitives = [0.5, 0.6, 0.7]
        .map(|z| {
            Primitive::new(
                TopologyKind::Triangles,
                vec![[0.0, 0.0, z], [0.8 * size, 0.0, z], [0.0, size, z]].into(),
            )
        })
        .to_vec();
    primitives.push(corner);
    let source = scene(primitives);
    let mut output = source.clone();
    let pass = GenerateLightmapUv::default().with_resolution(2048);
    pass.run(&mut output, &mut PassContext::new()).unwrap();
    output.validate().unwrap();

    let triangles: Vec<_> = output.meshes[0]
        .primitives
        .iter()
        .flat_map(|draw| uv_rows(draw, 1).as_chunks::<3>().0)
        .map(|triangle| {
            triangle.map(|[u, v]| {
                assert_eq!(f64::from(1.0 - v), 1.0 - f64::from(v));
                [f64::from(u), f64::from(v)]
            })
        })
        .collect();
    let area = |[ax, ay]: [f64; 2], [bx, by]: [f64; 2], [cx, cy]: [f64; 2]| {
        (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
    };
    let separates = |a: &[[f64; 2]; 3], b: &[[f64; 2]; 3]| {
        (0..3).any(|edge| {
            b.iter()
                .all(|&point| area(a[edge], a[(edge + 1) % 3], point) <= 0.0)
        })
    };
    for (i, a) in triangles.iter().enumerate() {
        assert!(area(a[0], a[1], a[2]) > 0.0);
        assert!(a.iter().flatten().all(|&uv| 0.0 < uv && uv < 1.0));
        for b in &triangles[..i] {
            assert!(separates(a, b) || separates(b, a), "{a:?} overlaps {b:?}");
        }
    }
    let mut repeated = source;
    pass.run(&mut repeated, &mut PassContext::new()).unwrap();
    assert_eq!(output, repeated);
}

#[test]
fn preserves_existing_channel_and_overwrites_only_when_requested() {
    let mut primitive = quad(0.0);
    let mut authored = primitive.texcoords[0].clone();
    authored.name = Some("existing lightmap".into());
    primitive.texcoords.push(authored.clone());
    let mut scene = scene(vec![primitive.clone()]);
    let pass = GenerateLightmapUv::default();
    pass.run(&mut scene, &mut PassContext::new()).unwrap();
    assert_eq!(scene.meshes[0].primitives[0], primitive);

    pass.with_overwrite_existing(true)
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    let output = &scene.meshes[0].primitives[0];
    assert_eq!(output.texcoords.len(), 2);
    assert_eq!(output.texcoords[0], primitive.texcoords[0]);
    assert_eq!(output.texcoords[1].name, authored.name);
    assert_eq!(output.texcoords[1].domain, AttributeDomain::Corner);
    assert_atlas(&[uv_rows(output, 1)], 256, 2);

    pass.with_uv_set(2)
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    scene.validate().unwrap();
    assert_eq!(scene.meshes[0].primitives[0].texcoords.len(), 3);

    let before = scene.clone();
    let error = pass
        .with_uv_set(0)
        .with_overwrite_existing(true)
        .run(&mut scene, &mut PassContext::new())
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
    assert_eq!(scene, before);
}

#[test]
fn works_without_authored_uvs_and_with_zero_gutter() {
    let mut primitive = quad(0.0);
    primitive.texcoords.clear();
    let mut point = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]].into());
    point.indices = Some(vec![0]);
    let mut scene = scene(vec![primitive, point.clone()]);
    GenerateLightmapUv::default()
        .with_resolution(1)
        .with_gutter_px(0)
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    scene.validate().unwrap();
    let primitives = &scene.meshes[0].primitives;
    assert_eq!(primitives[1], point);
    assert_atlas(&[uv_rows(&primitives[0], 1)], 1, 0);
}

#[test]
fn cancellation_before_commit_leaves_all_meshes_untouched() {
    let mut output = scene(vec![quad(0.0), quad(4.0)]);
    output.add_mesh(LogicalMesh::new(vec![quad(8.0)]));
    let original = output.clone();
    for cancel_at in [0.0, 0.99] {
        let token = CancellationToken::new();
        let cancel = |progress: PostProcessProgress<'_>| {
            if progress.fraction >= cancel_at {
                assert_eq!(progress.pass, "generate_lightmap_uv");
                token.cancel();
            }
        };
        if cancel_at == 0.0 {
            token.cancel();
        }
        let mut context = PassContext::new()
            .with_cancellation(token.clone())
            .with_progress(&cancel);
        let error = GenerateLightmapUv::default()
            .run(&mut output, &mut context)
            .unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
        assert_eq!(output, original);
    }
}

#[test]
fn geometry_atlas_and_accumulated_output_limits_are_atomic() {
    let pass = GenerateLightmapUv::default();
    let first = quad(0.0);
    let mut broken = quad(4.0);
    broken.indices = Some(vec![0, 1, 6]);
    let mut output = scene(vec![first.clone()]);
    output.add_mesh(LogicalMesh::new(vec![broken]));
    let original = output.clone();
    let error = pass.run(&mut output, &mut PassContext::new()).unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
    assert_eq!(output, original);

    let mut output = scene(vec![first.clone()]);
    let mut crowded = LogicalMesh::new(vec![first.clone(), quad(4.0)]);
    crowded.name = Some("overfull casting".into());
    output.add_mesh(crowded);
    let original = output.clone();
    let error = pass
        .with_resolution(5)
        .run(&mut output, &mut PassContext::new())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::LimitExceeded(_)
    ));
    let message = error.to_string();
    assert!(message.contains("mesh 1"), "{message}");
    assert!(message.contains("overfull casting"), "{message}");
    assert!(message.contains("primitive 1"), "{message}");
    assert_eq!(output, original);

    let run_with_memory = |scene: &mut Scene, bytes| {
        let budget = PostProcessBudget::default().with_max_memory_bytes(bytes);
        pass.run(scene, &mut PassContext::new().with_budget(budget))
    };
    let mut single = scene(vec![first.clone()]);
    let original = single.clone();
    let error = run_with_memory(&mut single, 1).unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::LimitExceeded(_)
    ));
    assert_eq!(single, original);
    let positions = (0..64)
        .flat_map(|i| {
            let (x, y) = (i as f32, i as f32 + 1.0);
            let (a, b, c, d) = ([x, 0.0, 0.0], [y, 0.0, 0.0], [y, 1.0, 0.0], [x, 1.0, 0.0]);
            [a, b, c, a, c, d]
        })
        .collect();
    let strip = draw(positions, None);
    let budget = 96 * 1024;
    run_with_memory(&mut scene(vec![strip.clone()]), budget).unwrap();
    let mut many = Scene::new();
    for _ in 0..48 {
        many.add_mesh(LogicalMesh::new(vec![strip.clone()]));
    }
    assert!(many.meshes.len() * strip.corner_count() * size_of::<[f32; 2]>() > budget);
    let original = many.clone();
    let error = run_with_memory(&mut many, budget).unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::LimitExceeded(_)
    ));
    assert_eq!(many, original);
}
