#![cfg(all(feature = "parallel", not(target_family = "wasm")))]

use std::{sync::Mutex, thread};

use baozi_core::{
    AttributeDomain, Image, ImageData, LogicalMesh, Material, Positions, Primitive, Scene,
    SceneSpace, TangentBasis, TexcoordChannel, TexcoordValues, Texture, TextureBinding,
    TextureRole, TopologyKind, Vec2,
};
use baozi_postprocess::{
    BakeTextureTransforms, CancellationToken, ConvertSpace, GenerateBakedTextureTangents,
    GenerateNormals, GenerateTangents, OptimizeVertexCache, OptimizeVertexFetch, PassContext,
    Pipeline, PostProcessErrorKind, PostProcessFlags, PostProcessPass, PostProcessProgress,
    Severity, SimplifyMesh, UnifyAndJoinVertices,
};
use rayon::{ThreadPool, ThreadPoolBuilder};

fn pool(threads: usize) -> ThreadPool {
    ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap()
}

fn grid(offset: u32, slope: f64) -> Primitive {
    const CELLS: u32 = 40;
    let mut positions = Vec::new();
    let mut uv = Vec::new();
    for y in 0..=CELLS {
        for x in 0..=CELLS {
            positions.push([f64::from(x + offset), f64::from(y), f64::from(x) * slope]);
            uv.push([x as f32 / CELLS as f32, y as f32 / CELLS as f32]);
        }
    }
    let mut indices = Vec::new();
    for y in (0..CELLS).rev() {
        for x in (0..CELLS).rev() {
            let a = y * (CELLS + 1) + x;
            let b = a + 1;
            let c = a + CELLS + 1;
            let d = c + 1;
            indices.extend([a, b, d, a, d, c]);
        }
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F64(positions));
    primitive.indices = Some(indices);
    primitive.smoothing_groups = Some(vec![7; primitive.face_count()]);
    for uv in [uv.iter().map(|&[u, v]| [v, u]).collect(), uv] {
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(uv),
        ));
    }
    primitive
}

fn scene_with(meshes: Vec<LogicalMesh>) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.meshes = meshes;
    scene
}

fn panel_scene(mesh_count: u32) -> Scene {
    let mut scene = scene_with(Vec::new());
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "normal.png".into(),
        media_type: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut material = Material::default();
    let mut normal = TextureBinding::new(TextureRole::Normal, texture);
    normal.uv_set = 1;
    normal.transform.rotation = 0.25;
    normal.transform.offset = Vec2::new(0.2, 0.0);
    material.bindings.push(normal);
    let material = scene.add_material(material);
    for mesh in 0..mesh_count {
        let offset = 100 * mesh;
        let mut left = grid(offset, -0.0);
        let mut right = grid(offset + 40, 0.25);
        left.material = Some(material);
        right.material = Some(material);
        if mesh_count == 1 {
            right.smoothing_groups.as_mut().unwrap().fill(8);
        }
        scene.meshes.push(LogicalMesh::new(vec![left, right]));
    }
    scene
}

#[test]
fn parallel_conditioning_matches_serial_after_each_pass() {
    let parallel = pool(4);
    for mesh_count in [1, 3] {
        let mut expected = panel_scene(mesh_count);
        let mut actual = expected.clone();
        let simplify = SimplifyMesh::default().with_target_ratio(0.8);
        let convert = ConvertSpace::unity();
        let normals = GenerateNormals::default();
        let mut passes: Vec<&dyn PostProcessPass> =
            vec![&convert, &OptimizeVertexFetch, &simplify, &normals];
        let explicit = GenerateTangents::default();
        if mesh_count == 1 {
            passes.push(&explicit);
        } else {
            passes.extend([
                &BakeTextureTransforms as &dyn PostProcessPass,
                &GenerateBakedTextureTangents,
            ]);
        }
        passes.extend([
            &UnifyAndJoinVertices as &dyn PostProcessPass,
            &OptimizeVertexCache,
        ]);
        for pass in passes {
            let run = |scene: &mut Scene, mut context: PassContext<'_>| {
                pass.run(scene, &mut context).unwrap();
                context.into_diagnostics()
            };
            let serial_diagnostics = run(&mut expected, PassContext::default());
            let parallel_diagnostics = run(
                &mut actual,
                PassContext::default().with_thread_pool(&parallel),
            );
            assert_eq!(parallel_diagnostics, serial_diagnostics, "{}", pass.name());
            assert!(actual == expected, "{} changed the output", pass.name());
            // The fixture is finite, so the round-trippable float formatting also checks signed zeros.
            assert!(
                format!("{actual:?}") == format!("{expected:?}"),
                "{} changed the float representation",
                pass.name()
            );
            if pass.name() == "simplify_mesh" {
                assert!(actual.meshes[0].primitives[0].face_count() < 3200);
            }
        }
        actual.validate().unwrap();
        let tangents = actual.meshes[0].primitives[1].tangents.as_ref().unwrap();
        let expected_uv = u32::from(mesh_count > 1);
        assert_eq!(tangents.basis, TangentBasis::MikkTSpace(expected_uv));
    }
}

#[test]
fn conversion_keeps_the_serial_prefix_and_partial_failing_primitive() {
    let mut meshes = vec![grid(1, 0.0); 4];
    let mut overflowing: Vec<_> = (0..meshes[1].positions.len())
        .map(|index| meshes[1].positions.get_f64(index).map(|value| value as f32))
        .collect();
    overflowing[1][0] = f32::MAX;
    meshes[1].positions = Positions::F32(overflowing);
    let Positions::F64(later) = &mut meshes[3].positions else {
        unreachable!()
    };
    later[1][0] = f64::MAX;
    let source = scene_with(vec![LogicalMesh::new(meshes)]);
    let convert = |mut context: PassContext<'_>| {
        let mut scene = source.clone();
        let error = ConvertSpace::unreal()
            .run(&mut scene, &mut context)
            .unwrap_err();
        assert_eq!(error.to_string(), "converted position exceeds f32 range");
        scene
    };
    let parallel = pool(4);
    let actual = convert(PassContext::default().with_thread_pool(&parallel));
    assert!(actual == convert(PassContext::default()));
    assert_eq!(actual.space, source.space);
    let before = &source.meshes[0].primitives;
    let after = &actual.meshes[0].primitives;
    assert_ne!(after[0].positions, before[0].positions);
    assert_ne!(after[1].indices, before[1].indices);
    assert_ne!(
        after[1].positions.get_f64(0),
        before[1].positions.get_f64(0)
    );
    assert_eq!(
        after[1].positions.get_f64(1),
        before[1].positions.get_f64(1)
    );
    assert!(after[2..] == before[2..]);
}

#[test]
fn warnings_use_serial_order_and_the_callers_remaining_limit() {
    let point = || Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.0; 3]]));
    let mut degenerate = grid(0, 0.0);
    degenerate.indices.as_mut().unwrap()[..3].fill(0);
    let mut invalid = grid(1, 0.0);
    invalid.indices.as_mut().unwrap().pop();
    let source = scene_with(vec![
        LogicalMesh::new(vec![point(), degenerate.clone(), point()]),
        LogicalMesh::new(vec![degenerate.clone(), point()]),
        LogicalMesh::new(vec![point(), invalid, point()]),
        LogicalMesh::new(vec![degenerate]),
    ]);
    let expected_order = [
        "earlier pass",
        "mesh 0 primitive 0",
        "mesh 0 primitive 1",
        "mesh 0 primitive 2",
        "mesh 1 primitive 0",
        "mesh 1 primitive 1",
        "mesh 2 primitive 0",
    ];
    let parallel = pool(4);
    for limit in [0, 4, 20] {
        let run = |context: PassContext<'_>| {
            let mut scene = source.clone();
            let mut context = context.with_max_diagnostics(limit);
            context.warn("earlier_pass", "earlier pass");
            let error = SimplifyMesh::default()
                .run(&mut scene, &mut context)
                .unwrap_err();
            (
                error.to_string(),
                context.diagnostics_truncated(),
                context.into_report(),
            )
        };
        let actual = run(PassContext::default().with_thread_pool(&parallel));
        assert_eq!(actual, run(PassContext::default()));
        assert!(actual.0.starts_with("invalid Triangles topology"));
        assert_eq!(actual.1, limit < expected_order.len());
        assert_eq!(
            actual.2.dropped_diagnostics(),
            expected_order.len().saturating_sub(limit)
        );
        assert_eq!(
            actual.2.max_dropped_severity(),
            (limit < expected_order.len()).then_some(Severity::Warning)
        );
        assert_eq!(
            actual.2.diagnostics().len(),
            expected_order.len().min(limit)
        );
        for (diagnostic, prefix) in actual.2.diagnostics().iter().zip(expected_order) {
            assert!(diagnostic.message.starts_with(prefix), "{diagnostic}");
        }
    }
}

#[test]
fn progress_stays_on_the_pipeline_thread_and_can_cancel_the_next_pass() {
    let parallel = pool(4);
    let callers_thread = thread::current().id();
    let token = CancellationToken::new();
    let events = Mutex::new(Vec::new());
    let progress = |event: PostProcessProgress<'_>| {
        assert_eq!(thread::current().id(), callers_thread);
        events
            .lock()
            .unwrap()
            .push((event.pass.to_owned(), event.fraction));
        if event.pass == "generate_tangents" {
            token.cancel();
        }
    };
    let mut context = PassContext::default()
        .with_thread_pool(&parallel)
        .with_cancellation(token.clone())
        .with_progress(&progress);
    let mut scene = panel_scene(3);
    let flags = PostProcessFlags::GENERATE_NORMALS | PostProcessFlags::GENERATE_TANGENTS;
    let error = Pipeline::from_flags(flags)
        .run_with(&mut scene, &mut context)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(
        events.into_inner().unwrap(),
        [
            ("generate_normals".into(), 0.0),
            ("generate_tangents".into(), 0.5)
        ]
    );
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        assert!(primitive.normals.is_some());
        assert!(primitive.tangents.is_none());
    }
}
