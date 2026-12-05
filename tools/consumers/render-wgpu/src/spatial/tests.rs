use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationExtrapolation, AnimationInterpolation,
    AnimationTarget, AnimationValues, AuthoredTransform, Camera, InfluenceRows, Light, LogicalMesh,
    Material, Node, PbrMetallicRoughness, Primitive, SceneSpace, Skin, TopologyKind,
};
use baozi::{Mat4 as SceneMat4, Quat, Vec3 as SceneVec3};
use baozi_asset_consumer::{evaluate, prepare_for_render};

use super::*;

#[test]
fn explicit_ortho_maps_wgpu_positions_to_the_same_panel_pixel_centers() {
    use baozi::eval::preview::{PreviewView, VisualBounds};

    let origin = [2.0_f64.powi(44), -2.0_f64.powi(42), 2.0_f64.powi(43)];
    let bounds = VisualBounds {
        min: origin.map(|coordinate| coordinate - 4.0),
        max: origin.map(|coordinate| coordinate + 4.0),
    };
    let frustum = VisualOrthoFrustum::fit(Some(bounds), PreviewView::Front, 80, 46).unwrap();
    let camera = ExplicitOrthoCamera::from_visual_frustum(frustum).unwrap();
    let point = [-origin[0] - 2.0, origin[1] + 1.0, -origin[2] - 3.0];
    let local = Vec3::from_array(camera.recenter(point).unwrap());
    assert_eq!(local, Vec3::new(-2.0, 1.0, -3.0));
    let clip = camera.frame.view_projection.project_point3(local);
    assert_eq!(clip.x, 2.0 / frustum.half_width_m);
    assert_eq!(clip.y, 1.0 / frustum.half_height_m);
    assert!((clip.z - (-3.0 - frustum.near_m) / (frustum.far_m - frustum.near_m)).abs() < 1e-7);
    assert_eq!(camera.frame.forward, Vec3::Z);
    assert!(!camera.frame.reflected);

    for view in [
        PreviewView::Front,
        PreviewView::Right,
        PreviewView::Top,
        PreviewView::Iso,
    ] {
        let frustum = VisualOrthoFrustum::fit(Some(bounds), view, 80, 46).unwrap();
        let camera = ExplicitOrthoCamera::from_visual_frustum(frustum).unwrap();
        let [px, py] = [53.5, 9.5];
        let ndc_x = 2.0 * px / 80.0 - 1.0;
        let ndc_y = 1.0 - 2.0 * py / 46.0;
        let depth_m = frustum.near_m + (frustum.far_m - frustum.near_m) * 0.75;
        let canonical: [f32; 3] = std::array::from_fn(|axis| {
            ndc_x * frustum.half_width_m * frustum.right[axis]
                + ndc_y * frustum.half_height_m * frustum.up[axis]
                - depth_m * frustum.toward[axis]
        });
        let local = Vec3::new(-canonical[0], canonical[1], -canonical[2]);
        let clip = camera.frame.view_projection.project_point3(local);
        assert!(((clip.x + 1.0) * 40.0 - px).abs() < 1e-5, "{view:?}");
        assert!(((1.0 - clip.y) * 23.0 - py).abs() < 1e-5, "{view:?}");
        assert!((clip.z - 0.75).abs() < 1e-6, "{view:?}");
    }
}

#[test]
fn hidden_geometry_neither_narrows_vertices_nor_changes_fit() {
    let (mut scene, _, _) = draw_scene();
    let baseline = fit(&scene);
    let parent = scene.add_root_node(Node::new());
    scene[parent].visible = false;
    scene[parent].transform = transform([1e10, 0., 0.], [1e30, 1., 1.]);
    let child = scene.add_child_node(parent, Node::new()).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        vec![[1e10_f64, 0., 0.], [1e10 + 1., 0., 0.], [1e10, 1., 0.]].into(),
    )]));
    scene.add_mesh_instance(child, mesh).unwrap();
    assert_eq!(fit(&scene).view_projection, baseline.view_projection);

    scene[parent].visible = true;
    assert!(
        evaluate(&scene, None, 0.0)
            .unwrap_err()
            .to_string()
            .contains("position")
    );
}

#[test]
fn a_hidden_joint_still_drives_visible_skinning() {
    let (mut scene, mesh_node, _) = draw_scene();
    let joint = scene.add_root_node(Node::new());
    scene[joint].visible = false;
    scene[joint].transform = transform([2., 0., 0.], [1.; 3]);
    let skin = scene.add_skin(Skin::new(vec![joint], vec![SceneMat4::IDENTITY]));
    let instance = scene[mesh_node].mesh_instances[0];
    let mesh = scene[instance].mesh;
    scene[instance].skin = Some(skin);
    scene[mesh].primitives[0].influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.; 3],
    ));
    let evaluated = evaluate(&scene, None, 0.0).unwrap();
    assert!(!evaluated.visible[joint.index()]);
    assert_eq!(evaluated.draws.len(), 1);
    assert_eq!(evaluated.draws[0].positions[0], [2., 0., 0.]);
}

#[test]
fn sampled_pointers_override_appearance_with_inherited_light_visibility() {
    let (mut scene, _, material) = draw_scene();
    let light_parent = scene.add_root_node(Node::new());
    scene[light_parent].visible = false;
    let light_node = scene.add_child_node(light_parent, Node::new()).unwrap();
    let light = scene.add_light(Light::new(LightKind::Directional, [1.; 3], 1.));
    scene[light_node].lights.push(light);
    let camera_node = scene.add_root_node(Node::new());
    scene[camera_node].visible = false;
    scene[camera_node].transform = transform([0., 0., 2.], [1.; 3]);
    let camera = scene.add_camera(Camera::new(CameraProjection::Orthographic {
        xmag: 1.,
        ymag: 1.,
        znear: 0.1,
        zfar: 10.,
    }));
    scene[camera_node].cameras.push(camera);
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![
            track(
                format!("/nodes/{light_parent}/extensions/KHR_node_visibility/visible"),
                AnimationValues::Bool(vec![false, true]),
            ),
            track(
                format!("/extensions/KHR_lights_punctual/lights/{light}/intensity"),
                AnimationValues::Scalar(vec![1., 4.]),
            ),
            track(
                format!("/cameras/{camera}/orthographic/xmag"),
                AnimationValues::Scalar(vec![1., -2.]),
            ),
            track(
                format!("/materials/{material}/pbrMetallicRoughness/baseColorFactor"),
                AnimationValues::Vec4(vec![[1.; 4], [0.25, 0.5, 0.75, 1.]]),
            ),
        ],
    ));

    for (time, visible) in [(0.0, false), (1.0, true)] {
        let evaluated = evaluate(&scene, Some(0), time).unwrap();
        let appearance = Appearance::sampled(&scene, &evaluated.pointers);
        let camera = CameraFrame::new(
            &scene,
            &evaluated,
            &appearance,
            CameraInput::Node(camera_node),
            1.,
        )
        .unwrap();
        assert!(camera.view_projection.is_finite());
        assert_eq!(camera.eye, Vec3::new(0., 0., 2.));
        assert_eq!(camera.reflected, visible);
        assert_eq!(
            camera.view_projection.x_axis.x,
            if visible { -0.5 } else { 1. }
        );
        assert!(!evaluated.visible[camera_node.index()]);
        assert_eq!(evaluated.visible[light_node.index()], visible);
        let uniforms = FrameUniform::new(&scene, &evaluated, &camera, &appearance, None).unwrap();
        let intensity = if visible { 4. } else { 2. };
        assert_eq!(
            uniforms.lights[0].irradiance,
            [intensity, intensity, intensity, 0.]
        );
        let pbr = appearance
            .material(&scene, material)
            .pbr_metallic_roughness
            .unwrap();
        assert_eq!(
            pbr.base_color,
            if visible {
                [0.25, 0.5, 0.75, 1.]
            } else {
                [1.; 4]
            }
        );
    }
    assert!(!scene[light_parent].visible);
    assert_eq!(
        scene[material].pbr_metallic_roughness.unwrap().base_color,
        [1.; 4]
    );
}

#[test]
fn converted_orthographic_pointer_keys_match_static_projection() {
    for (right, up, xmag, ymag) in [
        (Axis::PosX, Axis::NegY, 2.0_f32, -1.0_f32),
        (Axis::NegX, Axis::PosY, -2.0, 1.0),
    ] {
        let (mut scene, _, _) = draw_scene();
        let mut camera = Camera::new(CameraProjection::Orthographic {
            xmag: xmag.abs(),
            ymag: ymag.abs(),
            znear: 0.1,
            zfar: 10.0,
        });
        camera.local_axes.right = right;
        camera.local_axes.up = up;
        let camera = scene.add_camera(camera);
        let mut node = Node::new();
        node.transform = transform([0., 0., 2.], [1.; 3]);
        node.cameras.push(camera);
        let node = scene.add_root_node(node);
        let mut clip = AnimationClip::new(
            1.0,
            vec![
                track(
                    format!("/cameras/{camera}/orthographic/xmag"),
                    AnimationValues::Scalar(vec![xmag, -2.0 * xmag]),
                ),
                track(
                    format!("/cameras/{camera}/orthographic/ymag"),
                    AnimationValues::Scalar(vec![ymag, 2.0 * ymag]),
                ),
            ],
        );
        for channel in &mut clip.channels {
            channel.extrapolation = AnimationExtrapolation::SourceDefault;
        }
        scene.add_animation(clip);
        prepare_for_render(&mut scene).unwrap();
        assert_eq!(scene.space, SceneSpace::WGPU);

        let frame_at = |clip, time| {
            let evaluated = evaluate(&scene, clip, time).unwrap();
            let appearance = Appearance::sampled(&scene, &evaluated.pointers);
            CameraFrame::new(&scene, &evaluated, &appearance, CameraInput::Node(node), 1.).unwrap()
        };
        let base = frame_at(None, 0.0);
        for time in [0.0, 2.0] {
            let frame = frame_at(Some(0), time);
            assert_eq!(frame.view_projection, base.view_projection);
            assert_eq!(frame.reflected, base.reflected);
        }

        let end = frame_at(Some(0), 1.0);
        assert_eq!(
            end.view_projection.x_axis.x,
            -0.5 * base.view_projection.x_axis.x
        );
        assert_eq!(
            end.view_projection.y_axis.y,
            0.5 * base.view_projection.y_axis.y
        );
        assert_ne!(end.reflected, base.reflected);
    }
}

fn draw_scene() -> (Scene, NodeId, baozi::scene::MaterialId) {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut material = Material::default();
    material.pbr_metallic_roughness = Some(PbrMetallicRoughness::default());
    let material = scene.add_material(material);
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0_f32, 0., 0.], [1., 0., 0.], [0., 1., 0.]].into(),
    );
    primitive.material = Some(material);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    (scene, node, material)
}

fn transform(translation: [f32; 3], scale: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: translation.into(),
        rotation: Quat::IDENTITY,
        scale: SceneVec3::from(scale),
    }
}

fn fit(scene: &Scene) -> CameraFrame {
    let evaluated = evaluate(scene, None, 0.0).unwrap();
    assert_eq!(evaluated.draws.len(), 1);
    CameraFrame::new(
        scene,
        &evaluated,
        &Appearance::default(),
        CameraInput::Fit,
        1.,
    )
    .unwrap()
}

fn track(path: String, values: AnimationValues) -> AnimationChannel {
    AnimationChannel::new(
        AnimationTarget::Pointer(path),
        AnimationInterpolation::Step,
        vec![0.0, 1.0],
        values,
    )
}
