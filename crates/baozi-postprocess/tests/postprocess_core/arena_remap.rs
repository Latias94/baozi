use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AuthoredTransform, GltfAnimationPointer, Image, ImageData, ImageId, LogicalMesh, Mat4,
    Material, MaterialId, MaterialVariant, MeshId, MetadataMap, MetadataValue, Node, NodeId,
    PbrMetallicRoughness, Primitive, Quat, Scene, Texture, TextureBinding, TextureRole,
    TopologyKind, Vec3,
    vrm::{VrmAvatar, VrmData, VrmFirstPerson, VrmSpecVersion},
};
use baozi_postprocess::{
    CancellationToken, OptimizeGraph, PassContext, Pipeline, PostProcessErrorKind,
    PostProcessFlags, PostProcessPass, PreTransformVertices, RemoveRedundantMaterials,
};

fn pin(metadata: &mut MetadataMap) {
    metadata.insert("baozi:pin".into(), MetadataValue::Bool(true));
}

fn translated_node(x: f32) -> Node {
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    node
}

#[test]
fn optimize_graph_keeps_and_rebases_the_legacy_first_person_bone() {
    let mut scene = Scene::new();
    let empty = scene.add_root_node(Node::new());
    let bone = scene.add_root_node(Node::new());
    let mut first_person = VrmFirstPerson::new(Vec::new());
    first_person.first_person_bone = Some(bone);
    let mut avatar = VrmAvatar::new("0.0");
    avatar.first_person = Some(first_person);
    let mut vrm = VrmData::new(VrmSpecVersion::V0);
    vrm.avatar = Some(avatar);
    scene.vrm = Some(Box::new(vrm));

    let mut context = PassContext::default().with_arena_remap(&scene);
    OptimizeGraph::default()
        .run(&mut scene, &mut context)
        .unwrap();
    assert_eq!(scene.nodes.len(), 1);
    assert_eq!(context.arena_remap().unwrap().node(empty), Some(None));
    assert_eq!(
        scene
            .vrm
            .as_ref()
            .unwrap()
            .referenced_nodes()
            .collect::<Vec<_>>(),
        [NodeId(0)]
    );
    scene.validate().unwrap();
}

#[test]
fn optimize_graph_keeps_collision_filter_endpoints_and_remaps_pairs() {
    let mut scene = Scene::new();
    let dropped = scene.add_root_node(Node::new());
    let parent = scene.add_root_node(translated_node(2.0));
    let a = scene.add_child_node(parent, translated_node(3.0)).unwrap();
    let b = scene.add_root_node(translated_node(7.0));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle(0.0)]));
    let instance = scene.add_mesh_instance(a, mesh).unwrap();
    scene.collision_filter_pairs.push([b, a]);
    let before = scene.compute_world_transforms_f64();
    let mut ctx = PassContext::default().with_arena_remap(&scene);
    PreTransformVertices.run(&mut scene, &mut ctx).unwrap();
    assert_eq!(scene[instance].node, a);
    OptimizeGraph::default().run(&mut scene, &mut ctx).unwrap();
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.node(dropped), Some(None));
    let [new_a, new_b] = [a, b].map(|node| remap.node(node).unwrap().unwrap());
    assert_eq!(scene.collision_filter_pairs, [[new_b, new_a]]);
    assert_eq!(scene[instance].node, new_a);
    let after = scene.compute_world_transforms_f64();
    assert_eq!(after[new_a.index()], before[a.index()]);
    assert_eq!(after[new_b.index()], before[b.index()]);
    scene.validate().unwrap();
}

fn triangle(x: f32) -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        vec![[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]].into(),
    )
}

fn image(uri: &str) -> Image {
    Image::new(ImageData::External {
        uri: uri.into(),
        media_type: None,
    })
}

#[test]
fn material_compaction_rewrites_animated_ids_and_preserves_independent_materials() {
    let mut scene = Scene::new();
    let material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    let removed = scene.add_material(material.clone());
    let unanimated = scene.add_material(material.clone());
    let animated = scene.add_material(material);
    let mut primitive = triangle(0.0);
    primitive.material = Some(unanimated);
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene.add_mesh_instance(node, mesh).unwrap();
    let empty = scene.add_root_node(Node::new());
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer("/materials/2/pbrMetallicRoughness/roughnessFactor".into()),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.25, 0.75]),
        )],
    ));

    let mut context = PassContext::default().with_arena_remap(&scene);
    RemoveRedundantMaterials::default()
        .run(&mut scene, &mut context)
        .unwrap();
    OptimizeGraph::default()
        .run(&mut scene, &mut context)
        .unwrap();

    assert_eq!(scene.materials.len(), 2);
    assert_eq!(scene[mesh].primitives[0].material, Some(MaterialId(0)));
    assert_eq!(
        scene[clip].channels[0].target,
        AnimationTarget::Pointer("/materials/1/pbrMetallicRoughness/roughnessFactor".into())
    );
    let remap = context.arena_remap().unwrap();
    assert_eq!(remap.material(removed), Some(None));
    assert_eq!(remap.material(animated), Some(Some(MaterialId(1))));
    let original =
        GltfAnimationPointer::parse("/materials/2/pbrMetallicRoughness/roughnessFactor").unwrap();
    let rewritten = remap.animation_pointer(original).flatten().unwrap();
    assert_eq!(
        rewritten.to_string(),
        "/materials/1/pbrMetallicRoughness/roughnessFactor"
    );
    assert_eq!(remap.node(empty), Some(None));
    assert!(context.diagnostics().is_empty());
    scene.validate().unwrap();
}

#[test]
fn graph_keeps_the_authored_path_to_a_pinned_socket() {
    let mut scene = Scene::new();
    let discarded = scene.add_root_node(Node::new());
    let parent = scene.add_root_node(translated_node(4.0));
    let mut socket = translated_node(5.0);
    pin(&mut socket.metadata);
    let original_socket = scene.add_child_node(parent, socket).unwrap();
    let old_world = scene.compute_world_transforms()[original_socket];

    let mut ctx = PassContext::default().with_arena_remap(&scene);
    OptimizeGraph::default().run(&mut scene, &mut ctx).unwrap();

    assert_eq!(scene.roots, [NodeId(0)]);
    assert_eq!(scene.nodes.len(), 2);
    assert_eq!(scene[NodeId(1)].parent, Some(NodeId(0)));
    assert_eq!(scene[NodeId(1)].transform, translated_node(5.0).transform);
    assert_eq!(scene.compute_world_transforms()[NodeId(1)], old_world);
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.node(discarded), Some(None));
    assert_eq!(remap.node(parent), Some(Some(NodeId(0))));
    assert_eq!(remap.node(original_socket), Some(Some(NodeId(1))));
    scene.validate().unwrap();
}

#[test]
fn pretransform_keeps_pinned_placements_and_bakes_false_and_nonboolean_pins() {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle(0.0)]));
    let mut socket = translated_node(2.0);
    pin(&mut socket.metadata);
    let socket = scene.add_root_node(socket);
    let descendant = scene.add_child_node(socket, translated_node(4.0)).unwrap();
    let original_mesh = scene[mesh].clone();
    let mut preserved = Vec::new();
    for node in [socket, descendant] {
        preserved.push((node, scene.add_mesh_instance(node, mesh).unwrap()));
    }
    let mut baked = Vec::new();
    for pin in [
        MetadataValue::Bool(false),
        MetadataValue::String("true".into()),
    ] {
        let mut node = translated_node(8.0);
        node.metadata.insert("baozi:pin".into(), pin);
        let node = scene.add_root_node(node);
        baked.push((node, scene.add_mesh_instance(node, mesh).unwrap()));
    }
    let unused_root = scene.add_root_node(Node::new());
    let baked_root = NodeId(5);
    let before = scene.compute_bounds();

    let mut ctx = PassContext::default().with_arena_remap(&scene);
    PreTransformVertices.run(&mut scene, &mut ctx).unwrap();

    assert_eq!(scene[mesh], original_mesh);
    for (node, instance) in preserved {
        assert_eq!(scene[instance].node, node);
        assert_eq!(scene[instance].mesh, mesh);
        assert_eq!(scene[node].mesh_instances, [instance]);
    }
    let baked_mesh = scene[baked[0].1].mesh;
    assert_ne!(baked_mesh, mesh);
    for &(node, instance) in &baked {
        assert!(scene[node].mesh_instances.is_empty());
        assert_eq!(scene[instance].node, baked_root);
        assert_eq!(scene[instance].mesh, baked_mesh);
    }
    assert_eq!(scene.compute_world_transforms()[baked_root], Mat4::IDENTITY);
    assert_eq!(
        scene[baked_mesh].primitives[0].positions.get_f64(0),
        [8.0, 0.0, 0.0]
    );
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.node(socket), None);
    assert_eq!(remap.mesh(mesh), None);

    OptimizeGraph::default().run(&mut scene, &mut ctx).unwrap();

    assert_eq!(scene[baked[0].1].node, unused_root);
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.node(socket), Some(Some(socket)));
    assert_eq!(remap.node(unused_root), Some(None));
    assert_eq!(remap.node(baked_root), None);
    assert_eq!(remap.mesh(baked_mesh), None);
    assert_eq!(scene.compute_bounds(), before);
    scene.validate().unwrap();
}

#[test]
fn appearance_keeps_distinct_pinned_materials_and_unused_pinned_images() {
    let mut scene = Scene::new();
    let discarded_image = scene.add_image(image("discard.png"));
    let base_image = scene.add_image(image("base.png"));
    let texture = scene.add_texture(Texture::new(base_image));
    let mut external = image("external.png");
    pin(&mut external.metadata);
    let external_image = scene.add_image(external.clone());

    let mut base = Material::default();
    base.bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let discarded_material = scene.add_material(Material::default());
    let unpinned = scene.add_material(base.clone());
    let duplicate = scene.add_material(base.clone());
    pin(&mut base.metadata);
    let first_pin = scene.add_material(base.clone());
    let second_pin = scene.add_material(base.clone());
    let variant = scene.add_material_variant(MaterialVariant::new("duplicate"));
    let mut primitive = triangle(0.0);
    primitive.material = Some(unpinned);
    primitive.material_variants.push((variant, duplicate));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));

    let mut ctx = PassContext::default().with_arena_remap(&scene);
    RemoveRedundantMaterials::default()
        .run(&mut scene, &mut ctx)
        .unwrap();

    assert_eq!(scene.materials.len(), 3);
    assert_eq!(scene.materials[1..], [base.clone(), base]);
    assert_eq!(scene.images, [image("base.png"), external]);
    assert_eq!(scene[texture].image, ImageId(0));
    assert_eq!(scene[mesh].primitives[0].material, Some(MaterialId(0)));
    assert_eq!(
        scene[mesh].primitives[0].material_variants,
        [(variant, MaterialId(0))]
    );
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.material(discarded_material), Some(None));
    assert_eq!(remap.material(unpinned), Some(Some(MaterialId(0))));
    assert_eq!(remap.material(duplicate), Some(Some(MaterialId(0))));
    assert_eq!(remap.material(first_pin), Some(Some(MaterialId(1))));
    assert_eq!(remap.material(second_pin), Some(Some(MaterialId(2))));
    assert_eq!(remap.image(discarded_image), Some(None));
    assert_eq!(remap.image(base_image), Some(Some(ImageId(0))));
    assert_eq!(remap.image(external_image), Some(Some(ImageId(1))));
    scene.validate().unwrap();
}

#[test]
fn mesh_aliases_follow_the_surviving_destination_across_pipeline_runs() {
    let mut scene = Scene::new();
    let empty = scene.add_root_node(Node::new());
    let owner = scene.add_root_node(Node::new());
    let absorbed = scene.add_mesh(LogicalMesh::new(vec![triangle(4.0)]));
    let unplaced = scene.add_mesh(LogicalMesh::new(vec![triangle(8.0)]));
    let leader = scene.add_mesh(LogicalMesh::new(vec![triangle(0.0)]));
    let tail = scene.add_mesh(LogicalMesh::new(vec![triangle(12.0)]));
    for mesh in [leader, absorbed, tail] {
        scene.add_mesh_instance(owner, mesh).unwrap();
    }

    let pipeline =
        Pipeline::from_flags(PostProcessFlags::OPTIMIZE_GRAPH | PostProcessFlags::OPTIMIZE_MESHES);
    let mut untracked = scene.clone();
    let mut default_ctx = PassContext::default();
    pipeline.run_with(&mut untracked, &mut default_ctx).unwrap();
    assert!(default_ctx.arena_remap().is_none());

    let mut ctx = PassContext::default().with_arena_remap(&scene);
    pipeline.run_with(&mut scene, &mut ctx).unwrap();
    assert_eq!(scene, untracked);

    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.node(empty), Some(None));
    assert_eq!(remap.node(owner), Some(Some(NodeId(0))));
    assert_eq!(remap.mesh(leader), Some(Some(MeshId(1))));
    assert_eq!(remap.mesh(absorbed), Some(Some(MeshId(1))));
    assert_eq!(remap.mesh(tail), Some(Some(MeshId(1))));
    assert_eq!(remap.mesh(unplaced), Some(Some(MeshId(0))));
    scene.add_mesh_instance(NodeId(0), MeshId(0)).unwrap();

    pipeline.run_with(&mut scene, &mut ctx).unwrap();

    let remap = ctx.take_arena_remap().unwrap();
    assert!(ctx.arena_remap().is_none());
    for original in [absorbed, unplaced, leader, tail] {
        assert_eq!(remap.mesh(original), Some(Some(MeshId(0))));
    }
    assert_eq!(remap.node(empty), Some(None));
    assert_eq!(remap.node(owner), Some(Some(NodeId(0))));
    let positions = &scene[MeshId(0)].primitives[0].positions;
    assert_eq!(
        [0, 3, 6, 9].map(|row| positions.get_f64(row)[0]),
        [0.0, 4.0, 12.0, 8.0]
    );
    scene.validate().unwrap();
}

#[test]
fn material_deduplication_composes_with_later_pruning() {
    let mut scene = Scene::new();
    let canonical = scene.add_material(Material::default());
    let alias = scene.add_material(Material::default());
    let mut different_mat = Material::default();
    different_mat.name = Some("different".into());
    let different = scene.add_material(different_mat);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle(0.0)]));
    scene[mesh].primitives[0].material = Some(alias);

    let mut ctx = PassContext::default().with_arena_remap(&scene);
    RemoveRedundantMaterials::default()
        .with_prune_unused(false)
        .run(&mut scene, &mut ctx)
        .unwrap();
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.material(canonical), Some(Some(MaterialId(0))));
    assert_eq!(remap.material(alias), Some(Some(MaterialId(0))));
    assert_eq!(remap.material(different), Some(Some(MaterialId(1))));
    scene[mesh].primitives[0].material = Some(MaterialId(1));

    RemoveRedundantMaterials::default()
        .run(&mut scene, &mut ctx)
        .unwrap();

    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.material(canonical), Some(None));
    assert_eq!(remap.material(alias), Some(None));
    assert_eq!(remap.material(different), Some(Some(MaterialId(0))));
    assert_eq!(scene[MaterialId(0)].name.as_deref(), Some("different"));
    scene.validate().unwrap();
}

#[test]
fn cancellation_keeps_only_completed_compactions() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let material = scene.add_material(Material::default());
    let token = CancellationToken::new();
    let progress = |event: baozi_postprocess::PostProcessProgress<'_>| {
        if event.pass == "optimize_graph" {
            token.cancel();
        }
    };
    let mut ctx = PassContext::default()
        .with_arena_remap(&scene)
        .with_cancellation(token.clone())
        .with_progress(&progress);
    let error = Pipeline::from_flags(
        PostProcessFlags::REMOVE_REDUNDANT_MATERIALS | PostProcessFlags::OPTIMIZE_GRAPH,
    )
    .run_with(&mut scene, &mut ctx)
    .unwrap_err();

    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert!(scene.materials.is_empty());
    assert_eq!(scene.roots, [node]);
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.material(material), Some(None));
    assert_eq!(remap.node(node), None);
    scene.validate().unwrap();
}

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
#[test]
fn parallel_geometry_workers_preserve_the_caller_remap() {
    let mut serial = Scene::new();
    let node = serial.add_root_node(Node::new());
    let material = serial.add_material(Material::default());
    // Each indexed draw has enough rows to exercise pooled vertex fetch.
    let mut draw = Primitive::new(
        TopologyKind::Triangles,
        (0..4500)
            .map(|i| [i as f32, 0.0, 0.0])
            .collect::<Vec<_>>()
            .into(),
    );
    draw.indices = Some((0..4500).rev().collect());
    serial.add_mesh(LogicalMesh::new(vec![draw.clone(), draw]));
    let mut parallel = serial.clone();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build()
        .unwrap();
    let mut serial_ctx = PassContext::default().with_arena_remap(&serial);
    let mut parallel_ctx = PassContext::default()
        .with_arena_remap(&parallel)
        .with_thread_pool(&pool);
    let pipeline = Pipeline::from_flags(
        PostProcessFlags::REMOVE_REDUNDANT_MATERIALS
            | PostProcessFlags::OPTIMIZE_GRAPH
            | PostProcessFlags::OPTIMIZE_VERTEX_FETCH,
    );

    pipeline.run_with(&mut serial, &mut serial_ctx).unwrap();
    pipeline.run_with(&mut parallel, &mut parallel_ctx).unwrap();

    let remap = parallel_ctx.arena_remap().unwrap();
    assert_eq!(remap.node(node), Some(None));
    assert_eq!(remap.material(material), Some(None));
    assert_eq!(
        parallel.meshes[0].primitives[0].positions.get_f64(0)[0],
        4499.0
    );
    assert_eq!(parallel, serial);
    assert_eq!(Some(remap), serial_ctx.arena_remap());
}

#[test]
fn reorder_skin_palette_reports_splits_and_records_arena_mesh_origins() {
    use baozi_core::{InfluenceRows, Skin};
    use baozi_postprocess::{IntermediateJointPolicy, OptimizeMeshes, ReorderSkinPalette};

    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let child = scene.add_child_node(root, translated_node(1.0)).unwrap();
    let other_root = scene.add_root_node(Node::new());

    // Skin 0: already parent < child [root, child].
    let skin0 = scene.add_skin(Skin::new(
        vec![root, child],
        vec![Mat4::IDENTITY, Mat4::IDENTITY],
    ));
    // Skin 1: reversed [child, root], so slot 0 and slot 1 swap after DFS reorder.
    let skin1 = scene.add_skin(Skin::new(
        vec![child, root],
        vec![Mat4::IDENTITY, Mat4::IDENTITY],
    ));

    let mut prim = triangle(0.0);
    prim.influences = Some(InfluenceRows::new(
        vec![0, 2, 4, 6],
        vec![0, 1, 0, 1, 0, 1],
        vec![0.75, 0.25, 0.75, 0.25, 0.75, 0.25],
    ));
    let mut shared = LogicalMesh::new(vec![prim]);
    shared.source_index = Some(4);
    let shared_mesh = scene.add_mesh(shared);

    let mut unplaced = LogicalMesh::new(vec![triangle(10.0)]);
    unplaced.source_index = Some(9);
    let unplaced_mesh = scene.add_mesh(unplaced);

    let inst0 = scene.add_mesh_instance(root, shared_mesh).unwrap();
    scene[inst0].skin = Some(skin0);
    let inst1 = scene.add_mesh_instance(other_root, shared_mesh).unwrap();
    scene[inst1].skin = Some(skin1);

    let mut ctx = PassContext::default().with_arena_remap(&scene);
    let report = ReorderSkinPalette::default()
        .with_intermediates(IntermediateJointPolicy::Preserve)
        .run_with_report(&mut scene, &mut ctx)
        .unwrap();

    assert_eq!(report.stats.skins_reordered, 1);
    assert_eq!(report.stats.meshes_cloned, 1);
    let cloned_mesh = scene[inst1].mesh;
    assert_eq!(scene[inst0].mesh, shared_mesh);
    assert_ne!(cloned_mesh, shared_mesh);
    // Strict 1:1 glTF ordinal is cleared on both variants.
    assert_eq!(scene[shared_mesh].source_index, None);
    assert_eq!(scene[cloned_mesh].source_index, None);

    // Direct run_with_report split mapping.
    assert_eq!(report.mesh_splits.len(), 1);
    let split = &report.mesh_splits[0];
    assert_eq!(split.original_mesh, shared_mesh);
    assert_eq!(split.origin_source_index, Some(4));
    assert_eq!(split.meshes, vec![shared_mesh, cloned_mesh]);

    // ArenaRemap tracks both variants back to original mesh + glTF ordinal.
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.mesh_origin(shared_mesh), Some(shared_mesh));
    assert_eq!(remap.mesh_origin(cloned_mesh), Some(shared_mesh));
    assert_eq!(remap.mesh_origin_source_index(shared_mesh), Some(4));
    assert_eq!(remap.mesh_origin_source_index(cloned_mesh), Some(4));
    assert_eq!(
        remap.meshes_from(shared_mesh).collect::<Vec<_>>(),
        vec![shared_mesh, cloned_mesh]
    );
    assert_eq!(remap.mesh_origin(unplaced_mesh), Some(unplaced_mesh));
    assert_eq!(remap.mesh_origin_source_index(unplaced_mesh), Some(9));
    assert_eq!(
        remap.meshes_from(unplaced_mesh).collect::<Vec<_>>(),
        vec![unplaced_mesh]
    );
    assert_eq!(remap.mesh_origin(MeshId(99)), None);
    assert_eq!(remap.mesh_origin_source_index(MeshId(99)), None);

    // A follow-up compaction/merge composes cleanly with mesh_origin.
    let extra_a = scene.add_mesh(LogicalMesh::new(vec![triangle(20.0)]));
    let extra_b = scene.add_mesh(LogicalMesh::new(vec![triangle(30.0)]));
    scene.add_mesh_instance(other_root, extra_a).unwrap();
    scene.add_mesh_instance(other_root, extra_b).unwrap();
    OptimizeMeshes::default().run(&mut scene, &mut ctx).unwrap();
    let remap = ctx.arena_remap().unwrap();
    let new_m0 = scene[inst0].mesh;
    let new_m1 = scene[inst1].mesh;
    assert_eq!(remap.mesh_origin(new_m0), Some(shared_mesh));
    assert_eq!(remap.mesh_origin(new_m1), Some(shared_mesh));
    assert_eq!(remap.mesh_origin_source_index(new_m0), Some(4));
    assert_eq!(remap.mesh_origin_source_index(new_m1), Some(4));
    assert_eq!(
        remap.meshes_from(shared_mesh).collect::<Vec<_>>(),
        vec![new_m0, new_m1]
    );
    scene.validate().unwrap();
}

#[test]
fn pretransform_and_split_by_bone_count_record_mesh_origin_lineage() {
    use baozi_core::{InfluenceRows, Skin};
    use baozi_postprocess::SplitByBoneCount;

    // PreTransformVertices splits a shared mesh with source_index = Some(7).
    let mut scene = Scene::new();
    let mut mesh = LogicalMesh::new(vec![triangle(0.0)]);
    mesh.source_index = Some(7);
    let original = scene.add_mesh(mesh);
    let mut pinned = translated_node(2.0);
    pin(&mut pinned.metadata);
    let pinned_node = scene.add_root_node(pinned);
    let free_node = scene.add_root_node(translated_node(5.0));
    let inst_pinned = scene.add_mesh_instance(pinned_node, original).unwrap();
    let inst_free = scene.add_mesh_instance(free_node, original).unwrap();

    let mut ctx = PassContext::default().with_arena_remap(&scene);
    PreTransformVertices.run(&mut scene, &mut ctx).unwrap();
    let baked = scene[inst_free].mesh;
    assert_ne!(baked, original);
    assert_eq!(scene[original].source_index, None);
    assert_eq!(scene[baked].source_index, None);
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.mesh(original), None);
    assert_eq!(remap.mesh_origin(scene[inst_pinned].mesh), Some(original));
    assert_eq!(remap.mesh_origin(baked), Some(original));
    assert_eq!(remap.mesh_origin_source_index(original), Some(7));
    assert_eq!(remap.mesh_origin_source_index(baked), Some(7));
    assert_eq!(
        remap.meshes_from(original).collect::<Vec<_>>(),
        vec![original, baked]
    );

    // SplitByBoneCount splits one skinned mesh into multiple chunks, preserving origin_source_index.
    let mut skel = Scene::new();
    let j0 = skel.add_root_node(Node::new());
    let j1 = skel.add_child_node(j0, translated_node(1.0)).unwrap();
    let j2 = skel.add_child_node(j1, translated_node(1.0)).unwrap();
    let skin = skel.add_skin(Skin::new(vec![j0, j1, j2], vec![Mat4::IDENTITY; 3]));
    let mut prim = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
        ]
        .into(),
    );
    prim.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3, 4, 5, 6],
        vec![0, 1, 0, 2, 2, 2],
        vec![1.0; 6],
    ));
    let mut skinned_mesh = LogicalMesh::new(vec![prim]);
    skinned_mesh.source_index = Some(11);
    let skinned_id = skel.add_mesh(skinned_mesh);
    let inst = skel.add_mesh_instance(j0, skinned_id).unwrap();
    skel[inst].skin = Some(skin);

    let mut skel_ctx = PassContext::default().with_arena_remap(&skel);
    SplitByBoneCount::default()
        .with_max_bones(2)
        .run(&mut skel, &mut skel_ctx)
        .unwrap();
    assert!(skel.meshes.len() >= 2);
    let skel_remap = skel_ctx.arena_remap().unwrap();
    let derived: Vec<MeshId> = skel_remap.meshes_from(skinned_id).collect();
    assert_eq!(derived.len(), skel.meshes.len());
    for mesh_id in derived {
        assert_eq!(skel_remap.mesh_origin(mesh_id), Some(skinned_id));
        assert_eq!(skel_remap.mesh_origin_source_index(mesh_id), Some(11));
    }
    skel.validate().unwrap();
}
