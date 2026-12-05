#![forbid(unsafe_code)]

#[allow(dead_code)]
mod common;

use baozi::eval::preview::{
    ComparisonPanelCapture, PreviewLayout, PreviewTexture, PreviewTextures, PreviewView,
    VisualDiffConfig, VisualOrthoFrustum, capture_pose_comparison_with_textures, compare_captures,
};
use baozi::eval::{ClipSelector, EvaluatedPrimitive, SceneEvaluator, ScenePose, resolve_clip};
use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use baozi::scene::{
    AnimationClipId, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, Light, LightKind, MaterialId,
    MeshInstanceId, Node, Primitive, TangentBasis, TextureRole,
};
use baozi::{CancellationToken, Quat, Scene, Vec3};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::{
    CameraInput, ExplicitOrthoCamera, RenderMode, RenderSettings, RenderedFrame,
};
use serde_json::json;

const TIMES: [f64; 6] = [0.0, 0.0625, 0.25, 0.5, 0.75, 1.0];
// One Catmull–Clark level produces four quads per box face.
const HOUSING_INDEX_COUNT: u32 = 6 * 4 * 2 * 3;
// Top-front edge point of the centered 7 × 5.5 × 0.5 box.
const SHARP_EDGE_POINT: [f64; 3] = [0.0, 2.75, 0.25];
const SMOOTH_EDGE_POINT: [f64; 3] = [0.0, 2.0625, 0.1875];
const AMBIENT_INTENSITY: f32 = 0.5;
const OCCLUSION_STRENGTH: f32 = 0.75;

#[test]
fn procedural_showcase_matches_analytic_geometry_without_gpu() {
    let (scene, [_, left, right, arm], clip) = prepared_showcase();
    let smooth = showcase(0.0);
    let housing = primitive(&smooth, instance(&smooth, "housing"));
    // With zero crease weight the edge point averages its ends and two face centers.
    assert!(has_drawn_position(housing, SMOOTH_EDGE_POINT));
    assert!(!has_drawn_position(housing, SHARP_EDGE_POINT));
    reference_frames(&scene, [left, right, arm], clip, &CancellationToken::new());
}

#[test]
fn procedural_motion_and_mirrored_normal_mapping_reach_gpu_readback() {
    let (scene, [housing, left, right, arm], clip) = prepared_showcase();
    let blade_material = primitive(&scene, left).material.unwrap();
    assert_eq!(primitive(&scene, right).material, Some(blade_material));
    let mut flat_normals = scene.clone();
    flat_normals[blade_material]
        .bindings
        .retain(|binding| binding.role != TextureRole::Normal);
    let cancel = CancellationToken::new();
    let (config, cpu_frames) = reference_frames(&scene, [left, right, arm], clip, &cancel);
    let frustum = cpu_frames[0].frustum;
    let settings = RenderSettings {
        width: config.width,
        height: config.height,
        camera: CameraInput::ExplicitOrtho(
            ExplicitOrthoCamera::from_visual_frustum(frustum).unwrap(),
        ),
    };
    let renderer = common::renderer();
    let mut blade_masks: Vec<Vec<bool>> = Vec::new();

    for (time, panel) in TIMES.into_iter().zip(&cpu_frames) {
        let albedo = renderer
            .render_with_mode(
                &scene,
                Some(clip.index()),
                time,
                settings,
                RenderMode::UnlitAlbedo,
            )
            .unwrap();
        let render = |scene: &Scene| {
            renderer
                .render(scene, Some(clip.index()), time, settings)
                .unwrap()
        };
        let shaded = render(&scene);
        let flat = render(&flat_normals);
        assert!(shaded.draw_ids == albedo.draw_ids, "coverage at {time}s");
        assert!(shaded.draw_ids == flat.draw_ids, "flat coverage at {time}s");
        assert_eq!(albedo.draws.len(), 4, "draw count at {time}s");
        let [housing_id, left_id, right_id, arm_id] = [housing, left, right, arm].map(|instance| {
            let index = albedo
                .draws
                .iter()
                .position(|draw| draw.instance == instance)
                .unwrap();
            assert!(
                albedo.draws[index].visible_pixels > 100,
                "{instance:?} at {time}s"
            );
            index as u32 + 1
        });
        assert_eq!(
            albedo.draws[housing_id as usize - 1].index_count,
            HOUSING_INDEX_COUNT
        );
        assert_arm_readback(&albedo, arm_id, &frustum, time);
        // The moving cut corners expose the housing at the projected points.
        let [column, row] = left_blade_pixel(&frustum, time, [0.65, 0.55]);
        for column in [column, mirror_column(albedo.width, column)] {
            assert_eq!(
                albedo.draw_ids[(row * albedo.width + column) as usize],
                housing_id,
                "blade cutout at {time}s, pixel ({column}, {row})"
            );
        }
        let probes = blade_probes(&frustum, time);
        assert_mirrored_shading(&shaded, &flat, [left_id, right_id], probes, time);
        if time == 0.0 {
            let mut wrong_sign = scene.clone();
            let mirrored_mesh = scene[right].mesh;
            assert_ne!(scene[left].mesh, mirrored_mesh);
            for primitive in &mut wrong_sign[mirrored_mesh].primitives {
                for tangent in &mut primitive.tangents.as_mut().unwrap().values {
                    tangent[3] = -tangent[3];
                }
            }
            let corrupted = render(&wrong_sign);
            assert_handedness_control(&shaded, &corrupted, probes[1]);
            assert_material_readback(&scene, blade_material, &albedo, probes, render);
        }

        let blades: Vec<_> = albedo
            .draw_ids
            .iter()
            .map(|id| [left_id, right_id].contains(id))
            .collect();
        if time == 1.0 {
            assert!(
                blades == blade_masks[0],
                "a full signed turn must restore the rest-pose blade coverage"
            );
        } else {
            for previous in &blade_masks {
                let changed = blades
                    .iter()
                    .zip(previous)
                    .filter(|(earlier, current)| earlier != current)
                    .count();
                assert!(
                    changed > 500,
                    "only {changed} pixels changed on the blades at {time}s"
                );
            }
            blade_masks.push(blades);
        }

        eprintln!(
            "{time}s: {} ({:?}, {:?})",
            albedo.adapter.name, albedo.adapter.backend, albedo.adapter.device_type
        );
        let gpu = albedo
            .into_comparison_capture(panel.coverage.clone())
            .unwrap();
        let comparison =
            compare_captures(std::slice::from_ref(panel), &[gpu], &config, &cancel).unwrap();
        let metrics = &comparison.panels[0];
        eprintln!(
            "{time}s: IoU={}, ΔE p99={:?}, depth p99={:?} m",
            metrics.silhouette_iou, metrics.delta_e_p99, metrics.depth_delta_p99_m
        );
        assert!(
            comparison.verdict.is_match(),
            "{time}s: {:?}",
            comparison.failure_reasons
        );
        assert!(metrics.interior_pixels > 100 && metrics.delta_e_p99.is_some());
        assert!(metrics.depth_delta_p99_m.is_some());
    }
}

fn reference_frames(
    scene: &Scene,
    parts: [MeshInstanceId; 3],
    clip: AnimationClipId,
    cancel: &CancellationToken,
) -> (VisualDiffConfig, [ComparisonPanelCapture; TIMES.len()]) {
    let mut textures = PreviewTextures::default();
    for id in PreviewTextures::required_image_ids(scene, None, Some(cancel)).unwrap() {
        let rgba = decode_image_rgba8(&scene[id], DecodeLimits::default(), cancel).unwrap();
        let texture = PreviewTexture::new(rgba.width, rgba.height, rgba.bytes.into_vec()).unwrap();
        textures.images.insert(id, texture);
    }
    let mut config = VisualDiffConfig::default();
    config.width = 256;
    config.height = 208;
    config.layout = PreviewLayout::Single(PreviewView::Front);
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let frames = TIMES.map(|time| {
        evaluator
            .evaluate_clip(scene, clip, time, &mut pose)
            .unwrap();
        assert_animated_vertices(scene, &evaluator, &pose, parts, time);
        let [panel]: [_; 1] =
            capture_pose_comparison_with_textures(scene, &pose, &config, &textures, cancel)
                .unwrap()
                .try_into()
                .unwrap();
        assert_eq!(panel.coverage.missing_texture_faces, 0);
        panel
    });
    let frustum = frames[0].frustum;
    // The housing bounds fix the camera throughout the cycle.
    assert_eq!(frustum.origin_m[0], 0.0);
    for (time, panel) in TIMES.into_iter().zip(&frames) {
        assert_eq!(panel.frustum, frustum);
        for [column, row] in blade_probes(&frustum, time) {
            let [first, second] = [column, mirror_column(config.width, column)].map(|column| {
                let pixel = (row * config.width + column) as usize;
                assert_eq!(panel.surface.surface_mask[pixel], 1);
                panel.surface.rgba[pixel]
            });
            assert!(
                first[2].saturating_sub(first[0]) > 40,
                "missing blue blade at {time}s, pixel ({column}, {row}): {first:?}"
            );
            assert!(
                first
                    .into_iter()
                    .zip(second)
                    .all(|(a, b)| a.abs_diff(b) <= 1),
                "mirrored albedo at {time}s: {first:?} vs {second:?}"
            );
        }
    }
    (config, frames)
}

fn prepared_showcase() -> (Scene, [MeshInstanceId; 4], AnimationClipId) {
    let mut scene = showcase(1.0);
    let parts @ [housing, left, right, arm] =
        ["housing", "left_blade", "right_blade", "arm"].map(|name| instance(&scene, name));
    let clip = resolve_clip(&scene, &ClipSelector::Name("cycle".into()))
        .unwrap()
        .unwrap();
    assert_spin_keys(&scene, clip);
    // Preparing the scene can generate tangents, so check the compiler's output first.
    assert_compiled_tangents(&scene, [left, right]);
    assert_arm_weights(&scene, arm);
    assert!(has_drawn_position(
        primitive(&scene, housing),
        SHARP_EDGE_POINT
    ));

    prepare_for_render(&mut scene).unwrap();
    let housing = primitive(&scene, housing);
    assert_eq!(housing.corner_count(), HOUSING_INDEX_COUNT as usize);
    assert!(has_drawn_position(housing, [0.0, 2.75, -0.25]));
    (scene, parts, clip)
}

fn showcase(crease_weight: f64) -> Scene {
    let budget = ModelBudget::default();
    let recipe = json!({
        "schema_version": 1,
        "defs": {
            "base": {"op": "box", "size": [7, 5.5, 0.5]},
            "refined": {"op": "subdivide", "source": "base", "levels": 1, "creases": [{
                "selector": {"face_tag": {"tag": "cap_top", "match_mode": "any"}},
                "weight": crease_weight, "assertion": {"exact_count": 4}
            }]},
            "housing_group": {"op": "group", "children": [
                {"source": "refined", "name": "housing", "material": "housing"}
            ]},
            "mount": {"op": "define_sockets", "source": "housing_group", "sockets": [
                {"name": "left", "origin": [-1.5, 0, 0.5], "up": [0, 1, 0], "forward": [0, 0, 1]},
                {"name": "right", "origin": [1.5, 0, 0.5], "up": [0, 1, 0], "forward": [0, 0, 1]}
            ]},
            "blade_blank": {"op": "extrude", "height": 0.25, "profile": {"outer": [
                [-0.75, -0.625], [0.375, -0.625], [0.75, -0.25], [0.75, 0.625], [-0.75, 0.625]
            ]}},
            "blade_mount": {"op": "define_sockets", "source": "blade_blank", "sockets": [
                {"name": "pivot", "origin": [0.625, 0, 0], "up": [0, 0, -1], "forward": [0, 1, 0]}
            ]},
            "left_blade": {"op": "transform", "source": "blade_mount", "transform": {"rotate_deg": [90, 0, 0]}},
            "right_blade": {"op": "mirror", "source": "left_blade", "axis": "x"},
            "arm": {"op": "box", "size": [2, 0.5, 0.25]}
        },
        "materials": {
            "housing": {"base_color": [0.16, 0.20, 0.23, 1]},
            "arm": {"base_color": [0.78, 0.31, 0.06, 1]},
            "blade": {
                "metallic": 0.45, "roughness": 0.9,
                "base_color_texture": {"texture": "paint"},
                "metallic_roughness_texture": {"texture": "orm"},
                "occlusion_texture": {"texture": "occlusion"}, "occlusion_strength": OCCLUSION_STRENGTH,
                "normal_texture": {"texture": "ridges", "offset": [0, 0.25]},
                "emissive_texture": {"texture": "glow"}, "emissive": [0.02, 0.02, 0.02],
                "emissive_strength": 1.5
            }
        },
        "textures": {
            "paint": {"kind": "gradient", "width": 16, "height": 2,
                "color_a": [0.24, 0.42, 0.66, 1], "color_b": [0.48, 0.72, 0.9, 1]},
            "orm": {"kind": "metallic_roughness", "width": 1, "height": 1,
                "occlusion": 0.75, "roughness": 0.8, "metallic": 0.25},
            "occlusion": {"kind": "stripes", "width": 1, "height": 16, "axis": "v", "count": 2,
                "color_a": [0.5, 0, 0, 1], "color_b": [0, 1, 0, 1]},
            "glow": {"kind": "gradient", "width": 1, "height": 1,
                "color_a": [1, 0, 0, 1], "color_b": [1, 0, 0, 1]},
            "ridges": {"kind": "normal_map", "width": 2, "height": 16,
                "height_source": {"kind": "sine", "cycles": [0, 1]}}
        },
        "skeletons": {"arm": {"joints": [
            {"name": "base"}, {"name": "tip", "parent": "base", "transform": {"translate": [1, 0, 0]}}
        ]}},
        "roots": [
            {"source": "mount", "children": [
                {"source": "left_blade", "name": "left_blade", "material": "blade", "attach": {
                    "kind": "socket", "parent_socket": {"named": "left"}, "child_socket": {"named": "pivot"}
                }},
                {"source": "right_blade", "name": "right_blade", "material": "blade", "attach": {
                    "kind": "socket", "parent_socket": {"named": "right"}, "child_socket": {"named": "pivot"}
                }}
            ]},
            {"source": "arm", "name": "arm", "material": "arm", "transform": {"translate": [0, -1.75, 0.375]},
                "skin": {"skeleton": "arm", "weights": {"kind": "axis_gradient", "axis": [1, 0, 0],
                    "stops": [{"coord": -1, "joint": "base"}, {"coord": 3, "joint": "tip"}]}}
            }
        ],
        "motions": [
            {"kind": "spin", "clip": "cycle", "target": "left_blade", "axis": [0, 0, 1],
                "start_time": 0, "duration": 1, "start_angle_deg": 0, "angle_deg": 360},
            {"kind": "spin", "clip": "cycle", "target": "right_blade", "axis": [0, 0, 1],
                "start_time": 0, "duration": 1, "start_angle_deg": 0, "angle_deg": -360}
        ],
        "animations": [{"clip": "cycle", "target": "arm/tip", "timestamps": [0, 0.75],
            "values": {"translation": [[1, 0, 0], [1, 1.5, 0]]}}]
    });
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(&recipe).unwrap(), &budget).unwrap();
    let mut scene = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;

    let key = scene.add_light(Light::new(LightKind::Directional, [1.0; 3], 2.0));
    let ambient = scene.add_light(Light::new(LightKind::Ambient, [1.0; 3], AMBIENT_INTENSITY));
    let mut light = Node::new();
    // The direction toward the light is (0, 0.8, 0.6), invariant under the X reflection.
    let rotation = glam::Quat::from_rotation_x(-0.8_f32.atan2(0.6));
    light.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::from_array(rotation.to_array()),
        scale: Vec3::ONE,
    };
    light.lights.extend([key, ambient]);
    scene.add_root_node(light);
    scene
}

fn instance(scene: &Scene, name: &str) -> MeshInstanceId {
    scene
        .mesh_instances_iter()
        .find_map(|(id, instance)| {
            let owner = std::iter::successors(Some(instance.node), |node| scene[*node].parent)
                .find_map(|node| scene[node].name.as_deref());
            (owner == Some(name)).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing mesh instance for {name}"))
}

fn primitive(scene: &Scene, instance: MeshInstanceId) -> &Primitive {
    let [primitive] = scene[scene[instance].mesh].primitives.as_slice() else {
        panic!("expected one primitive for {instance:?}");
    };
    primitive
}

fn has_drawn_position(primitive: &Primitive, position: [f64; 3]) -> bool {
    (0..primitive.corner_count())
        .any(|corner| primitive.positions.get_f64(primitive.vertex_index(corner)) == position)
}

fn assert_spin_keys(scene: &Scene, clip: AnimationClipId) {
    let clip = &scene[clip];
    assert_eq!(clip.duration, 1.0);
    let times: [f64; 9] = std::array::from_fn(|index| index as f64 / 8.0);
    for (name, direction) in [("left_blade", 1.0), ("right_blade", -1.0)] {
        let (node, _) = scene
            .nodes_iter()
            .find(|(_, node)| node.name.as_deref() == Some(name))
            .unwrap();
        let spin = clip
            .channels
            .iter()
            .find(|channel| channel.target == AnimationTarget::NodeRotation(node))
            .unwrap();
        assert_eq!(spin.interpolation, AnimationInterpolation::Slerp);
        assert_eq!(spin.extrapolation, AnimationExtrapolation::Clamp);
        assert_eq!(spin.timestamps, times);
        let AnimationValues::Quat(keys) = &spin.values else {
            panic!("expected quaternion keys for {name}");
        };
        assert_eq!(keys.len(), times.len());
        common::near(keys[0], Quat::IDENTITY.to_array(), 1e-6);
        let (sin, cos) = (direction * std::f32::consts::FRAC_PI_8).sin_cos();
        for pair in keys.windows(2) {
            // Each relative rotation is exactly a signed 45° turn about Z, including the last.
            let from = glam::Quat::from_array(pair[0]);
            let to = glam::Quat::from_array(pair[1]);
            common::near(
                (from.conjugate() * to).to_array(),
                [0.0, 0.0, sin, cos],
                1e-6,
            );
        }
    }
}

fn assert_compiled_tangents(scene: &Scene, blades: [MeshInstanceId; 2]) {
    for (blade, direction) in blades.into_iter().zip([1.0, -1.0]) {
        let primitive = primitive(scene, blade);
        let tangents = primitive
            .tangents
            .as_ref()
            .expect("compiled blade tangents");
        let normals = primitive.normals.as_ref().unwrap();
        assert_eq!(tangents.domain, AttributeDomain::Corner);
        assert_eq!(normals.domain, AttributeDomain::Corner);
        assert_eq!(tangents.basis, TangentBasis::SignInW);
        assert_eq!(tangents.values.len(), primitive.corner_count());
        assert_eq!(normals.values.len(), primitive.corner_count());

        let mut front_corners = 0;
        for (&normal, &[x, y, z, w]) in normals.values.iter().zip(&tangents.values) {
            let tangent = glam::Vec3::new(x, y, z);
            common::near(
                [
                    tangent.length(),
                    tangent.dot(glam::Vec3::from_array(normal)),
                ],
                [1.0, 0.0],
                1e-6,
            );
            assert_eq!(w.abs(), 1.0);
            if normal[2] > 0.999 {
                // The top-left UVs use +V along +Y on both caps, so image-up is -Y.
                common::near([x, y, z], [direction, 0.0, 0.0], 1e-6);
                assert_eq!(w, -direction);
                front_corners += 1;
            }
        }
        assert_eq!(front_corners, 9, "triangulated pentagon cap on {blade:?}");
    }
}

fn assert_arm_weights(scene: &Scene, arm: MeshInstanceId) {
    let instance = &scene[arm];
    let skin = &scene[instance.skin.unwrap()];
    assert_eq!(skin.joints.len(), 2);
    assert_eq!(scene[skin.joints[0]].name.as_deref(), Some("base"));
    assert_eq!(scene[skin.joints[1]].name.as_deref(), Some("tip"));
    let primitive = &scene[instance.mesh].primitives[0];
    let weights = primitive.influences.as_ref().unwrap();
    for vertex in 0..primitive.positions.len() {
        let [x, ..] = primitive.positions.get_f64(vertex);
        let (joints, values) = weights.row(vertex).unwrap();
        match x {
            -1.0 => assert_eq!((joints, values), ([0].as_slice(), [1.0].as_slice())),
            1.0 => assert_eq!((joints, values), ([0, 1].as_slice(), [0.5, 0.5].as_slice())),
            _ => panic!("unexpected arm coordinate {x}"),
        }
    }
}

fn assert_animated_vertices(
    scene: &Scene,
    evaluator: &SceneEvaluator,
    pose: &ScenePose,
    [left, right, arm]: [MeshInstanceId; 3],
    time: f64,
) {
    // Front-cap vertex at the end of the clipped edge, in the two mirrored profiles.
    let [x, y] = left_blade_xy(time, [0.375, 0.625]);
    let tip_y = -1.5 + 0.5 * arm_tip_displacement(time);
    // GlTF to WGPU reverses X and Z. The mesh evaluator returns those world coordinates.
    let mut evaluated = EvaluatedPrimitive::default();
    for (part, expected) in [
        (left, [-x, y, -0.625]),
        (right, [x, y, -0.625]),
        (arm, [-1.0, tip_y, -0.5]),
    ] {
        evaluator
            .deform_positions_at(scene, pose, part, 0, 0, &mut evaluated)
            .unwrap();
        let primitive = primitive(scene, part);
        assert!(
            (0..primitive.corner_count()).any(|corner| {
                evaluated.positions[primitive.vertex_index(corner)]
                    .into_iter()
                    .zip(expected)
                    .all(|(actual, expected)| (f64::from(actual) - expected).abs() < 2e-5)
            }),
            "missing drawn vertex {expected:?} on {part:?} at {time}s"
        );
    }
}

fn screen(frustum: &VisualOrthoFrustum, x: f64, y: f64) -> [f64; 2] {
    let [origin_x, origin_y, _] = frustum.origin_m;
    [
        (0.5 + (x - origin_x) / (2.0 * f64::from(frustum.half_width_m)))
            * f64::from(frustum.viewport_width),
        (0.5 - (y - origin_y) / (2.0 * f64::from(frustum.half_height_m)))
            * f64::from(frustum.viewport_height),
    ]
}

fn arm_tip_displacement(time: f64) -> f64 {
    // The tip moves in +Y until its last key at 0.75 s, then clamps.
    2.0 * time.min(0.75)
}

/// The tip contributes `(x + 1) / 4` of its displacement to each arm vertex.
fn assert_arm_readback(frame: &RenderedFrame, arm: u32, frustum: &VisualOrthoFrustum, time: f64) {
    for x in [-0.75, 0.75] {
        let [column, _] = screen(frustum, x, 0.0);
        let column = column as usize;
        let pixel_x = frustum.origin_m[0]
            + ((column as f64 + 0.5) / f64::from(frame.width) - 0.5)
                * 2.0
                * f64::from(frustum.half_width_m);
        let top = -1.5 + arm_tip_displacement(time) * (pixel_x + 1.0) / 4.0;
        let [_, expected] = screen(frustum, pixel_x, top);
        let row = frame
            .draw_ids
            .chunks_exact(frame.width as usize)
            .position(|row| row[column] == arm)
            .unwrap();
        assert!(
            (row as f64 + 0.5 - expected).abs() < 1.1,
            "arm at x={x}, {time}s: row {row}, edge {expected}"
        );
    }
}

/// The cap uses V = y at rest. A quarter-period V offset gives the two probes
/// opposing tilts along Y, at coordinates where the unshifted slope is near zero.
fn blade_probes(frustum: &VisualOrthoFrustum, time: f64) -> [[u32; 2]; 2] {
    [-0.25, 0.25].map(|y| left_blade_pixel(frustum, time, [0.125, y]))
}

fn left_blade_pixel(frustum: &VisualOrthoFrustum, time: f64, local: [f64; 2]) -> [u32; 2] {
    let [x, y] = left_blade_xy(time, local);
    screen(frustum, x, y).map(|coordinate| coordinate as u32)
}

fn left_blade_xy(time: f64, [x, y]: [f64; 2]) -> [f64; 2] {
    let x = x - 0.625;
    let (sin, cos) = (std::f64::consts::TAU * time).sin_cos();
    [-1.5 + x * cos - y * sin, x * sin + y * cos]
}

fn mirror_column(width: u32, column: u32) -> u32 {
    width - 1 - column
}

fn assert_mirrored_shading(
    shaded: &RenderedFrame,
    flat: &RenderedFrame,
    blades: [u32; 2],
    probes: [[u32; 2]; 2],
    time: f64,
) {
    // At the lateral quarters both slopes tilt across the light, reducing N·L.
    let signs = match time {
        0.25 | 0.75 => [-1.0, -1.0],
        0.5 => [1.0, -1.0],
        _ => [-1.0, 1.0],
    };
    for ([column, row], sign) in probes.into_iter().zip(signs) {
        let mirrored = mirror_column(shaded.width, column);
        let [left, right] = [(column, blades[0]), (mirrored, blades[1])].map(|(x, draw_id)| {
            assert_eq!(
                shaded.draw_ids[(row * shaded.width + x) as usize],
                draw_id,
                "blade trajectory at {time}s, pixel ({x}, {row})"
            );
            let lit = shaded.pixel(x, row).unwrap();
            let geometric = flat.pixel(x, row).unwrap();
            let delta = lit[2] - geometric[2];
            assert_eq!(lit[3], 1.0);
            assert!(
                sign * delta > 0.03,
                "directional normal response at {time}s, pixel ({x}, {row}): {lit:?} vs {geometric:?}"
            );
            lit
        });
        assert!(
            left.into_iter()
                .zip(right)
                .all(|(a, b)| (a - b).abs() < 0.004),
            "mirrored shading differs at {time}s, row {row}: {left:?} vs {right:?}"
        );
    }
}

fn assert_handedness_control(
    shaded: &RenderedFrame,
    corrupted: &RenderedFrame,
    [column, row]: [u32; 2],
) {
    assert!(shaded.draw_ids == corrupted.draw_ids);
    common::near(
        shaded.pixel(column, row).unwrap(),
        corrupted.pixel(column, row).unwrap(),
        0.001,
    );
    let mirrored_column = mirror_column(shaded.width, column);
    let lit = shaded.pixel(mirrored_column, row).unwrap()[2];
    let bad = corrupted.pixel(mirrored_column, row).unwrap()[2];
    assert!(
        lit - bad > 0.1,
        "mirrored blade ignored tangent w: {lit} vs {bad}"
    );
}

fn assert_material_readback(
    scene: &Scene,
    material: MaterialId,
    albedo: &RenderedFrame,
    probes: [[u32; 2]; 2],
    render: impl Fn(&Scene) -> RenderedFrame,
) {
    // Isolate the ambient and emissive terms of the lighting contract.
    let mut ambient_only = scene.clone();
    for light in &mut ambient_only.lights {
        if light.kind == LightKind::Directional {
            light.intensity = 0.0;
        }
    }
    let ambient = render(&ambient_only);
    let mut no_ao = ambient_only.clone();
    no_ao[material]
        .bindings
        .retain(|binding| binding.role != TextureRole::Occlusion);
    let unoccluded = render(&no_ao);

    let [paint, glow] = [TextureRole::BaseColor, TextureRole::Emissive]
        .map(|role| scene[material].bindings_for(role).next().unwrap().texture);
    assert_ne!(scene[paint].image, scene[glow].image);
    for binding in &mut ambient_only[material].bindings {
        match binding.role {
            TextureRole::BaseColor => binding.texture = glow,
            TextureRole::Emissive => binding.texture = paint,
            _ => {}
        }
    }
    let swapped = render(&ambient_only);
    for frame in [&ambient, &unoccluded, &swapped] {
        assert!(frame.draw_ids == albedo.draw_ids);
    }

    let glow = [1.0, 0.0, 0.0];
    let emission_gain = 0.02 * 1.5;
    // Linear 0.5 encodes as sRGB byte 188. The data binding reads that byte as unorm.
    for ([column, row], raw_ao) in probes.into_iter().zip([0.0, 188.0 / 255.0]) {
        let read = |frame: &RenderedFrame| {
            let [r, g, b, a] = frame.pixel(column, row).unwrap();
            assert_eq!(a, 1.0);
            [r, g, b]
        };
        let base = read(albedo);
        let original = read(&ambient);
        let unoccluded = read(&unoccluded);
        let swapped = read(&swapped);
        let ambient_gain = AMBIENT_INTENSITY * (1.0 - OCCLUSION_STRENGTH * (1.0 - raw_ao));
        common::near(
            original,
            std::array::from_fn(|i| ambient_gain * base[i] + emission_gain * glow[i]),
            0.003,
        );
        let ao_delta: [f32; 3] = std::array::from_fn(|i| unoccluded[i] - original[i]);
        common::near(
            ao_delta,
            base.map(|c| (AMBIENT_INTENSITY - ambient_gain) * c),
            0.003,
        );
        if raw_ao == 0.0 {
            assert!(
                ao_delta[2] > 0.2,
                "AO must measurably darken the low red texel"
            );
        }
        common::near::<3>(
            std::array::from_fn(|i| swapped[i] - original[i]),
            std::array::from_fn(|i| (ambient_gain - emission_gain) * (glow[i] - base[i])),
            0.003,
        );
    }
}
