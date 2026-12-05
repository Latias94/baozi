#![forbid(unsafe_code)]

#[allow(dead_code)]
mod common;

use baozi::eval::preview::{
    PreviewLayout, PreviewTexture, PreviewTextures, PreviewView, VisualDiffConfig,
    VisualOrthoFrustum, capture_pose_comparison_with_textures, compare_captures,
};
use baozi::eval::{ClipSelector, SceneEvaluator, ScenePose, resolve_clip};
use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use baozi::scene::{AuthoredTransform, Light, LightKind, MeshInstanceId, Node};
use baozi::{CancellationToken, Quat, Scene, Vec3};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::{
    CameraInput, ExplicitOrthoCamera, RenderMode, RenderSettings, RenderedFrame,
};
use serde_json::json;

const TIMES: [f64; 4] = [0.0, 0.25, 0.5, 0.75];
// One Catmull–Clark level produces four quads per box face.
const HOUSING_INDEX_COUNT: u32 = 6 * 4 * 2 * 3;

#[test]
fn procedural_motion_and_mirrored_normal_mapping_reach_gpu_readback() {
    let mut scene = showcase();
    let [housing, left, right, arm] =
        ["housing", "left_blade", "right_blade", "arm"].map(|name| instance(&scene, name));
    assert_arm_weights(&scene, arm);
    prepare_for_render(&mut scene).unwrap();
    assert_eq!(
        scene[scene[housing].mesh].primitives[0].corner_count(),
        HOUSING_INDEX_COUNT as usize
    );

    let clip = resolve_clip(&scene, &ClipSelector::Name("cycle".into()))
        .unwrap()
        .unwrap();
    let cancel = CancellationToken::new();
    let mut textures = PreviewTextures::default();
    for id in PreviewTextures::required_image_ids(&scene, None, Some(&cancel)).unwrap() {
        let rgba = decode_image_rgba8(&scene[id], DecodeLimits::default(), &cancel).unwrap();
        let texture = PreviewTexture::new(rgba.width, rgba.height, rgba.bytes.into_vec()).unwrap();
        textures.images.insert(id, texture);
    }
    let mut config = VisualDiffConfig::default();
    config.width = 256;
    config.height = 208;
    config.layout = PreviewLayout::Single(PreviewView::Front);
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let cpu_frames = TIMES.map(|time| {
        evaluator
            .evaluate_clip(&scene, clip, time, &mut pose)
            .unwrap();
        let [panel]: [_; 1] =
            capture_pose_comparison_with_textures(&scene, &pose, &config, &textures, &cancel)
                .unwrap()
                .try_into()
                .unwrap();
        assert_eq!(panel.coverage.missing_texture_faces, 0);
        panel
    });
    let frustum = cpu_frames[0].frustum;
    // The housing bounds fix the camera throughout the cycle.
    assert_eq!(frustum.origin_m[0], 0.0);
    for (quarter, panel) in cpu_frames.iter().enumerate() {
        assert_eq!(panel.frustum, frustum);
        for [column, row] in blade_probes(&frustum, quarter) {
            let [first, second] = [column, mirror_column(config.width, column)].map(|column| {
                let pixel = (row * config.width + column) as usize;
                assert_eq!(panel.surface.surface_mask[pixel], 1);
                panel.surface.rgba[pixel]
            });
            assert!(
                first[2].saturating_sub(first[0]) > 40,
                "missing blue blade at quarter {quarter}, pixel ({column}, {row}): {first:?}"
            );
            assert!(
                first
                    .into_iter()
                    .zip(second)
                    .all(|(a, b)| a.abs_diff(b) <= 1),
                "mirrored albedo at quarter {quarter}: {first:?} vs {second:?}"
            );
        }
    }
    let settings = RenderSettings {
        width: config.width,
        height: config.height,
        camera: CameraInput::ExplicitOrtho(
            ExplicitOrthoCamera::from_visual_frustum(frustum).unwrap(),
        ),
    };
    let renderer = common::renderer();
    let mut blade_masks: Vec<Vec<bool>> = Vec::new();

    for (quarter, (time, panel)) in TIMES.into_iter().zip(&cpu_frames).enumerate() {
        let albedo = renderer
            .render_with_mode(
                &scene,
                Some(clip.index()),
                time,
                settings,
                RenderMode::UnlitAlbedo,
            )
            .unwrap();
        let shaded = renderer
            .render(&scene, Some(clip.index()), time, settings)
            .unwrap();
        assert!(shaded.draw_ids == albedo.draw_ids, "coverage at {time}s");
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
        // The cut corner follows the left blade and exposes the housing beneath it.
        let [column, row] = left_blade_pixel(&frustum, quarter, [0.65, 0.55]);
        assert_eq!(
            albedo.draw_ids[(row * albedo.width + column) as usize],
            housing_id,
            "blade cutout at {time}s"
        );
        let probes = blade_probes(&frustum, quarter);
        assert_mirrored_shading(&albedo, &shaded, [left_id, right_id], probes, quarter);
        if quarter == 0 {
            let mut wrong_sign = scene.clone();
            let mirrored_mesh = scene[right].mesh;
            assert_ne!(scene[left].mesh, mirrored_mesh);
            for primitive in &mut wrong_sign[mirrored_mesh].primitives {
                for tangent in &mut primitive.tangents.as_mut().unwrap().values {
                    tangent[3] = -tangent[3];
                }
            }
            let corrupted = renderer
                .render(&wrong_sign, Some(clip.index()), time, settings)
                .unwrap();
            assert_handedness_control(&shaded, &corrupted, probes[0]);
        }

        let blades: Vec<_> = albedo
            .draw_ids
            .iter()
            .map(|id| [left_id, right_id].contains(id))
            .collect();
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

fn showcase() -> Scene {
    let budget = ModelBudget::default();
    let recipe = json!({
        "schema_version": 1,
        "defs": {
            "base": {"op": "box", "size": [7, 5.5, 0.5]},
            "refined": {"op": "subdivide", "source": "base", "levels": 1, "creases": [{
                "selector": {"face_tag": {"tag": "cap_top", "match_mode": "any"}},
                "weight": 1, "assertion": {"exact_count": 4}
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
                "occlusion_texture": {"texture": "orm"},
                "normal_texture": {"texture": "ridges"},
                "emissive_texture": {"texture": "paint"}, "emissive": [0.02, 0.02, 0.02],
                "emissive_strength": 1.5
            }
        },
        "textures": {
            "paint": {"kind": "gradient", "width": 16, "height": 2,
                "color_a": [0.24, 0.42, 0.66, 1], "color_b": [0.48, 0.72, 0.9, 1]},
            "orm": {"kind": "metallic_roughness", "width": 1, "height": 1,
                "occlusion": 0.75, "roughness": 0.8, "metallic": 0.25},
            "ridges": {"kind": "normal_map", "width": 2, "height": 16,
                "height_source": {"kind": "sine", "cycles": [0, 1]}, "strength": 0.75}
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

    let source = scene.add_light(Light::new(LightKind::Directional, [1.0; 3], 2.0));
    let mut light = Node::new();
    // The direction toward the light is (0, 0.8, 0.6), invariant under the X reflection.
    let rotation = glam::Quat::from_rotation_x(-0.8_f32.atan2(0.6));
    light.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::from_array(rotation.to_array()),
        scale: Vec3::ONE,
    };
    light.lights.push(source);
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

fn screen(frustum: &VisualOrthoFrustum, x: f64, y: f64) -> [f64; 2] {
    let [origin_x, origin_y, _] = frustum.origin_m;
    [
        (0.5 + (x - origin_x) / (2.0 * f64::from(frustum.half_width_m)))
            * f64::from(frustum.viewport_width),
        (0.5 - (y - origin_y) / (2.0 * f64::from(frustum.half_height_m)))
            * f64::from(frustum.viewport_height),
    ]
}

/// The tip moves 2 m/s in +Y and contributes `(x + 1) / 4` of the displacement.
fn assert_arm_readback(frame: &RenderedFrame, arm: u32, frustum: &VisualOrthoFrustum, time: f64) {
    for x in [-0.75, 0.75] {
        let [column, _] = screen(frustum, x, 0.0);
        let column = column as usize;
        let pixel_x = frustum.origin_m[0]
            + ((column as f64 + 0.5) / f64::from(frame.width) - 0.5)
                * 2.0
                * f64::from(frustum.half_width_m);
        let top = -1.5 + 2.0 * time * (pixel_x + 1.0) / 4.0;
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

/// The cap uses V = y at rest. The probes span half a period of the V sine,
/// so the first mapped normal tilts toward +Y and the second toward -Y.
fn blade_probes(frustum: &VisualOrthoFrustum, quarter: usize) -> [[u32; 2]; 2] {
    [-0.375, 0.125].map(|y| left_blade_pixel(frustum, quarter, [0.125, y]))
}

fn left_blade_pixel(frustum: &VisualOrthoFrustum, quarter: usize, [x, y]: [f64; 2]) -> [u32; 2] {
    let x = x - 0.625;
    let [x, y] = [[x, y], [-y, x], [-x, -y], [y, -x]][quarter];
    screen(frustum, -1.5 + x, y).map(|coordinate| coordinate as u32)
}

fn mirror_column(width: u32, column: u32) -> u32 {
    width - 1 - column
}

fn assert_mirrored_shading(
    albedo: &RenderedFrame,
    shaded: &RenderedFrame,
    blades: [u32; 2],
    probes: [[u32; 2]; 2],
    quarter: usize,
) {
    let [up_slope, down_slope] = probes.map(|[column, row]| {
        let mirrored_column = mirror_column(shaded.width, column);
        let read = |frame: &RenderedFrame, x| frame.pixel(x, row).unwrap();
        for (x, draw_id) in [column, mirrored_column].into_iter().zip(blades) {
            assert_eq!(
                shaded.draw_ids[(row * shaded.width + x) as usize],
                draw_id,
                "blade trajectory at quarter {quarter}, pixel ({x}, {row})"
            );
        }
        let left = read(shaded, column);
        let right = read(shaded, mirrored_column);
        assert!(
            left.into_iter()
                .zip(right)
                .all(|(a, b)| (a - b).abs() < 0.004),
            "mirrored shading differs at quarter {quarter}, row {row}: {left:?} vs {right:?}"
        );
        (read(albedo, column), left)
    });
    if quarter == 0 || quarter == 2 {
        common::near(up_slope.0, down_slope.0, 0.002);
        let (lit, dark) = if quarter == 0 {
            (up_slope.1, down_slope.1)
        } else {
            (down_slope.1, up_slope.1)
        };
        assert_eq!(lit[3], 1.0);
        assert!(
            lit[2] > 0.15 && lit[2] - dark[2] > 0.1,
            "directional normal response at quarter {quarter}: {lit:?} vs {dark:?}"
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
