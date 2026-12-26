use crate::common;
#[path = "../readback/textures.rs"]
mod textures;

use baozi::scene::{
    AlphaMode, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, BlendMode, ColorChannel,
    ColorInterpretation, InfluenceRows, Light, LightId, LocalAxes, LogicalMesh, Material,
    MaterialId, MeshId, MeshInstance, MeshInstanceId, Node, NodeId, PbrMetallicRoughness,
    Positions, Primitive, Scene, SceneSpace, ShadingModel, Skin, TopologyKind, TypedAttribute,
};
use baozi_render_wgpu::{CameraInput, RenderSettings, RenderedFrame};

#[test]
fn unlit_linear_factors_and_f32_mask_threshold_reach_readback() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    scene.materials[0]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color[3] = 0.5;
    scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    let visible = common::renderer()
        .render(&scene, None, 0.0, settings)
        .unwrap();
    center(&visible, [0.25, 0.5, 0.75, 1.0], 0.0001);
    assert_eq!(visible.pixel(0, 0).unwrap(), [0.0; 4]);
    assert!(visible.draws[0].visible_pixels > 400);

    scene.materials[0].alpha_mode = AlphaMode::Mask {
        cutoff: 0.5_f32.next_up(),
    };
    let discard = common::renderer()
        .render(&scene, None, 0.0, settings)
        .unwrap();
    assert!(discard.draw_ids.iter().all(|&id| id == 0));
    assert_eq!(discard.draws[0].index_count, 6);
}

#[test]
fn authored_camera_and_directional_light_match_analytic_dielectric() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    scene.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    factors(&mut scene.materials[0], [0.5, 0.5, 0.5, 1.0]);
    directional(&mut scene, LocalAxes::default());
    let frame = common::renderer()
        .render(&scene, None, 0.0, settings)
        .unwrap();
    // N = V = L. GGX uses roughness 1, F0 = 0.04 and no ambient: ((1-F0)*0.5+F0/4)/pi.
    center(
        &frame,
        [0.155_971_84, 0.155_971_84, 0.155_971_84, 1.0],
        0.0005,
    );
    scene.lights[0].intensity = 0.0;
    let dark = common::renderer()
        .render(&scene, None, 0.0, settings)
        .unwrap();
    assert_eq!(dark.draw_ids, frame.draw_ids);
    center(&dark, [0.0, 0.0, 0.0, 1.0], 0.0);
}

#[test]
fn hidden_subtrees_contribute_no_draws_or_lights_and_keep_the_camera() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    scene.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    directional(&mut scene, LocalAxes::default());
    let renderer = common::renderer();
    let baseline = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert!(baseline.draws[0].visible_pixels > 0);

    let CameraInput::Node(camera) = settings.camera else {
        unreachable!()
    };
    scene[camera].visible = false;
    let mut parent = Node::new();
    parent.visible = false;
    let parent = scene.add_root_node(parent);
    let mut child = Node::new();
    child.transform = AuthoredTransform::Trs {
        translation: [0.0, 0.0, 0.5].into(),
        rotation: baozi::Quat::IDENTITY,
        scale: baozi::Vec3::ONE,
    };
    child.lights.push(LightId(0));
    let child = scene.add_child_node(parent, child).unwrap();
    let instance = scene.add_mesh_instance(child, MeshId(0)).unwrap();
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);

    let frame = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert_eq!(frame.draws.len(), 1);
    assert_eq!(frame.draws[0].instance, MeshInstanceId(0));
    assert_eq!(frame.draw_ids, baseline.draw_ids);
    assert_eq!(frame.linear_rgba, baseline.linear_rgba);

    scene[NodeId(0)].visible = false;
    let frame = renderer
        .render(
            &scene,
            None,
            0.0,
            RenderSettings {
                camera: CameraInput::Fit,
                ..settings
            },
        )
        .unwrap();
    assert!(frame.draws.is_empty());
    assert!(frame.draw_ids.iter().all(|&id| id == 0));
    assert!(frame.linear_rgba.iter().all(|&pixel| pixel == [0.0; 4]));
    assert!(frame.camera.view_projection.is_finite());
    assert!(frame.camera.eye.is_finite());
}

#[test]
fn visibility_keys_clear_and_reveal_inherited_draws_at_the_exact_key() {
    let mut scene = quad();
    let mut root = Node::new();
    root.visible = false;
    let parent = scene.add_root_node(root);
    scene.roots.retain(|&node| node != NodeId(0));
    scene[parent].children.push(NodeId(0));
    scene[NodeId(0)].parent = Some(parent);
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer(format!(
                "/nodes/{}/extensions/KHR_node_visibility/visible",
                parent.0
            )),
            AnimationInterpolation::Step,
            vec![0.0, 1.0],
            AnimationValues::Bool(vec![false, true]),
        )],
    ));

    let renderer = common::renderer();
    let settings = RenderSettings::default();
    for time in [0.0, 1.0_f64.next_down()] {
        let hidden = renderer.render(&scene, Some(0), time, settings).unwrap();
        assert!(hidden.draws.is_empty());
        assert!(hidden.draw_ids.iter().all(|&id| id == 0));
        assert!(hidden.linear_rgba.iter().all(|&pixel| pixel == [0.0; 4]));
    }
    let shown = renderer.render(&scene, Some(0), 1.0, settings).unwrap();
    assert_eq!(shown.draws.len(), 1);
    assert!(shown.draws[0].visible_pixels > 0);
}

#[test]
fn depth_and_reflected_node_preserve_front_face_and_background() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    let mut far = scene.meshes[0].primitives[0].clone();
    let Positions::F32(vertices) = &mut far.positions else {
        unreachable!()
    };
    for position in vertices {
        position[2] = -0.5;
    }
    far.material = Some(MaterialId(1));
    let mut hidden = scene.materials[0].clone();
    factors(&mut hidden, [1.0, 0.0, 0.0, 1.0]);
    scene.materials.push(hidden);
    scene.meshes[0].primitives.push(far);
    let parent = NodeId(scene.nodes.len().try_into().unwrap());
    scene.nodes[0].parent = Some(parent);
    scene.roots.retain(|&id| id != NodeId(0));
    scene.roots.push(parent);
    scene.nodes.push({
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: [0.125, 0.0, 0.0].into(),
            rotation: baozi::Quat::IDENTITY,
            scale: [-1.0, 1.0, 1.0].into(),
        };
        node.children = vec![NodeId(0)];
        node
    });

    let frame = common::renderer()
        .render(&scene, None, 0.0, settings)
        .unwrap();
    assert_eq!(frame.draws.len(), 2);
    assert_eq!(frame.draws[1].index_count, 6);
    assert_eq!(frame.draws[1].visible_pixels, 0);
    assert_eq!(frame.draws[0].visible_pixels, 24 * 24);
    assert_eq!(frame.pixel(5, 16).unwrap(), [0.0; 4]);
    assert_eq!(frame.pixel(6, 16).unwrap(), [0.25, 0.5, 0.75, 1.0]);
    assert_eq!(frame.pixel(29, 16).unwrap(), [0.25, 0.5, 0.75, 1.0]);
    assert_eq!(frame.pixel(30, 16).unwrap(), [0.0; 4]);
}

#[test]
fn mixed_rigid_and_skinned_faces_keep_single_sided_coverage() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    let mirror = AuthoredTransform::Trs {
        translation: baozi::Vec3::ZERO,
        rotation: baozi::Quat::IDENTITY,
        scale: [-1.0, 1.0, 1.0].into(),
    };
    scene.nodes[0].transform = mirror;
    let joint = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![joint], vec![baozi::Mat4::IDENTITY]));
    scene.mesh_instances[0].skin = Some(skin);
    let triangle = [[0.25_f32, -0.5, 0.0], [0.75, -0.5, 0.0], [0.25, 0.5, 0.0]];
    let mut primitive = Primitive::new(TopologyKind::Triangles, triangle.repeat(2).into());
    primitive.indices = Some(vec![0, 1, 2, 3, 4, 5]);
    primitive.material = Some(MaterialId(0));
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 0, 0, 0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    scene.meshes[0].primitives[0] = primitive;

    let renderer = common::renderer();
    for placement in [AuthoredTransform::IDENTITY, mirror] {
        scene.mesh_instances[0].instance_transforms = Some(vec![placement]);
        let frame = renderer.render(&scene, None, 0.0, settings).unwrap();
        assert_eq!(frame.draws.len(), 1);
        assert_eq!(frame.draws[0].index_count, 6);
        for column in [9, 22] {
            assert_eq!(frame.draw_ids[(16 * frame.width + column) as usize], 1);
        }
    }
}

#[test]
fn render_file_matches_the_static_orthographic_camera_at_the_first_key() {
    use baozi::export::{ExportMode, Exporter};

    let mut scene = quad();
    scene.nodes[0].transform = AuthoredTransform::Trs {
        translation: [0.25, 0.0, 0.0].into(),
        rotation: baozi::Quat::IDENTITY,
        scale: baozi::Vec3::ONE,
    };
    let settings = camera(&mut scene);
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer("/cameras/0/orthographic/xmag".into()),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![1.0, -1.0]),
        )],
    ));
    let (glb, _) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("orthographic.glb", &scene)
        .unwrap();
    let renderer = common::renderer();
    let path = std::env::temp_dir().join(format!("baozi-orthographic-{}.glb", std::process::id()));
    std::fs::write(&path, glb).unwrap();
    let baseline = renderer.render_file(&path, None, 0.0, settings);
    let sampled = renderer.render_file(&path, Some(0), 0.0, settings);
    std::fs::remove_file(&path).unwrap();

    let baseline = baseline.unwrap();
    let sampled = sampled.unwrap();
    assert!(baseline.draws[0].visible_pixels > 0);
    assert_eq!(
        sampled.camera.view_projection,
        baseline.camera.view_projection
    );
    assert_eq!(sampled.draw_ids, baseline.draw_ids);
    assert_eq!(sampled.linear_rgba, baseline.linear_rgba);
}

#[test]
fn transparent_indexed_layers_are_composited_back_to_front() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    factors(&mut scene.materials[0], [1.0, 0.0, 0.0, 0.5]);
    scene.materials[0].alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    let mut far = scene.meshes[0].primitives[0].clone();
    let Positions::F32(vertices) = &mut far.positions else {
        unreachable!()
    };
    for position in vertices {
        position[2] = -0.5;
    }
    far.material = Some(MaterialId(1));
    let mut blue = scene.materials[0].clone();
    factors(&mut blue, [0.0, 0.0, 1.0, 0.5]);
    scene.materials.push(blue);
    scene.meshes[0].primitives.push(far);
    let frame = common::renderer()
        .render(&scene, None, 0.0, settings)
        .unwrap();
    center(&frame, [0.5, 0.0, 0.25, 0.75], 0.0001);
    assert_eq!(frame.draw_ids[(16 * frame.width + 16) as usize], 1);
}

#[test]
fn geometry_optimization_preserves_transparent_face_blending() {
    use baozi::Pipeline;
    use baozi::postprocess::PostProcessFlags as Flags;

    let mut scene = quad();
    factors(&mut scene.materials[0], [1.0; 4]);
    scene.materials[0].alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    scene.meshes[0].primitives[0] = interleaved_transparent_faces();
    let expected = [0.5, 0.0, 0.25, 0.75];
    let renderer = common::renderer();
    for (label, pipeline) in [
        ("unoptimized", Pipeline::new()),
        (
            "--optimize",
            Pipeline::from_flags(
                Flags::TRIANGULATE
                    | Flags::REMOVE_REDUNDANT_MATERIALS
                    | Flags::OPTIMIZE_GRAPH
                    | Flags::OPTIMIZE_MESHES
                    | Flags::OPTIMIZE_VERTEX_CACHE
                    | Flags::OPTIMIZE_OVERDRAW
                    | Flags::OPTIMIZE_VERTEX_FETCH,
            ),
        ),
        ("--preset max", Pipeline::max_quality()),
    ] {
        let mut scene = scene.clone();
        pipeline.run(&mut scene).unwrap();
        let settings = camera(&mut scene);
        let frame = renderer.render(&scene, None, 0.0, settings).unwrap();
        assert_eq!(frame.draws.len(), 1, "{label}: expected one shared draw");
        assert_eq!(frame.pixel(16, 16), Some(expected), "{label}");
    }
}

fn interleaved_transparent_faces() -> Primitive {
    let mut positions = vec![
        [-0.75, -0.75, 0.25],
        [-2.5, -1.5, 0.25],
        [-0.75, -1.5, 0.25],
        [-0.75, -0.75, -0.25],
        [0.75, -0.75, -0.25],
        [0.0, 0.75, -0.25],
    ];
    for offset in 0..6 {
        let x = 2.0 + offset as f32 * 2.0;
        positions.extend([[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]]);
    }
    let first_near = positions.len() as u32;
    positions.extend([[0.75, -0.75, 0.25], [0.0, 0.75, 0.25]]);
    let mut colors = vec![[1.0, 0.0, 0.0, 0.5]; positions.len()];
    colors[3..6].fill([0.0, 0.0, 1.0, 0.5]);
    let mut draw = Primitive::new(TopologyKind::Triangles, Positions::F32(positions));
    draw.material = Some(MaterialId(0));
    draw.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::LinearColor,
        colors,
    ));
    draw.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; draw.positions.len()],
    ));
    draw.indices = Some(
        (0..first_near)
            .chain([0, first_near, first_near + 1])
            .collect(),
    );
    draw
}

#[test]
fn optimized_mirrored_placement_keeps_single_sided_coverage() {
    let mut scene = quad();
    let mut settings = camera(&mut scene);
    let source = NodeId(2);
    scene.nodes[0].mesh_instances = vec![MeshInstanceId(1)];
    scene.meshes.push(LogicalMesh::default());
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(MeshId(1), NodeId(0));
        instance.skin = None;
        instance.morph_weights = None;
        instance.instance_transforms = None;
        instance.metadata = Default::default();
        instance
    });
    scene.nodes[0].children = vec![source];
    scene.nodes.push({
        let mut node = Node::new();
        node.parent = Some(NodeId(0));
        node.transform = baozi::scene::AuthoredTransform::Trs {
            translation: baozi::Vec3::ZERO,
            rotation: baozi::Quat::IDENTITY,
            scale: baozi::Vec3::new(-1.0, 1.0, 1.0),
        };
        node.mesh_instances = vec![MeshInstanceId(0)];
        node
    });
    scene.mesh_instances[0].node = source;
    let renderer = common::renderer();
    let authored = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert_ne!(authored.draw_ids[(16 * authored.width + 16) as usize], 0);

    baozi::Pipeline::new()
        .with(baozi::postprocess::OptimizeGraph::default())
        .run(&mut scene)
        .unwrap();
    settings.camera = CameraInput::Node(scene.roots[1]);
    let optimized = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert_eq!(scene.nodes.len(), 2);
    assert_eq!(scene.mesh_instances[0].node, NodeId(0));
    assert!(scene.mesh_instances[0].instance_transforms.is_some());
    assert!(
        authored.draw_ids == optimized.draw_ids,
        "optimized mirror changed coverage"
    );
    center(&optimized, authored.pixel(16, 16).unwrap(), 0.0001);
}

fn quad() -> Scene {
    let mut material = Material::default();
    material.shading_model = ShadingModel::Unlit;
    factors(&mut material, [0.25, 0.5, 0.75, 1.0]);
    Scene {
        space: SceneSpace::GLTF,
        roots: vec![NodeId(0)],
        nodes: vec![{
            let mut node = Node::new();
            node.mesh_instances = vec![MeshInstanceId(0)];
            node
        }],
        meshes: vec![LogicalMesh::new(vec![{
            let mut primitive = Primitive::new(
                TopologyKind::Triangles,
                Positions::F32(vec![
                    [-0.75, -0.75, 0.0],
                    [0.75, -0.75, 0.0],
                    [0.75, 0.75, 0.0],
                    [-0.75, 0.75, 0.0],
                ]),
            );
            primitive.normals = Some(TypedAttribute {
                domain: AttributeDomain::Vertex,
                values: vec![[0.0, 0.0, 1.0]; 4],
            });
            primitive.indices = Some(vec![0, 1, 2, 2, 3, 0]);
            primitive.material = Some(MaterialId(0));
            primitive
        }])],
        mesh_instances: vec![{
            let mut instance = MeshInstance::new(MeshId(0), NodeId(0));
            instance.skin = None;
            instance.morph_weights = None;
            instance.instance_transforms = None;
            instance.metadata = Default::default();
            instance
        }],
        materials: vec![material],
        ..Default::default()
    }
}

fn factors(material: &mut Material, base_color: [f32; 4]) {
    material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
        base_color,
        metallic: 0.0,
        roughness: 1.0,
    });
}

fn camera(scene: &mut Scene) -> RenderSettings {
    let node = common::camera(scene, [0.0, 0.0, 2.0], LocalAxes::default(), 1.0);
    RenderSettings {
        width: 32,
        height: 32,
        camera: CameraInput::Node(node),
    }
}

fn directional(scene: &mut Scene, local_axes: LocalAxes) {
    let node = NodeId(scene.nodes.len().try_into().unwrap());
    scene.lights.push({
        let mut light = Light::default();
        light.local_axes = local_axes;
        light.color = [1.0; 3];
        light.intensity = 1.0;
        light
    });
    scene.nodes.push({
        let mut node = Node::new();
        node.lights = vec![LightId(0)];
        node
    });
    scene.roots.push(node);
}

fn center(frame: &RenderedFrame, expected: [f32; 4], tolerance: f32) {
    let (x, y) = (frame.width / 2, frame.height / 2);
    for row in y - 2..y + 2 {
        for col in x - 2..x + 2 {
            common::near(frame.pixel(col, row).unwrap(), expected, tolerance);
        }
    }
}
