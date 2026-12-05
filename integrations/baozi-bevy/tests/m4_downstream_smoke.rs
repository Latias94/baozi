#![forbid(unsafe_code)]
#![cfg(feature = "format-gltf")]

use std::time::Duration;

use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use baozi::postprocess::{NarrowPositionsToF32, PassContext, PostProcessPass};
use baozi::{ExportMode, Exporter};
use baozi_bevy::BaoziSceneReport;
use bevy::animation::graph::{AnimationGraphHandle, AnimationNodeIndex, AnimationNodeType};
use bevy::gltf::Gltf;
use bevy::math::Affine2;
use bevy::mesh::{
    PrimitiveTopology, VertexAttributeValues,
    skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::time::TimeUpdateStrategy;

mod support;

use support::{headless_baozi, headless_native_gltf, load_asset, spawn_world};

const FILE: &str = "showcase.glb";
const ASSET: &str = "smoke://showcase.glb";
const SCENE: &str = "smoke://showcase.glb#Scene0";
const CLIP: &str = "Cycle";
const TOLERANCE: f32 = 2e-5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loader {
    Baozi,
    Native,
}

impl Loader {
    fn scene_path(self) -> &'static str {
        match self {
            Self::Baozi => ASSET,
            Self::Native => SCENE,
        }
    }

    fn gltf_axis_signs(self) -> Vec3 {
        // Baozi conditions to WGPU space, a half turn about Y from glTF.
        match self {
            Self::Baozi => Vec3::new(-1.0, 1.0, -1.0),
            Self::Native => Vec3::ONE,
        }
    }

    fn app(self, glb: &[u8]) -> App {
        let assets = [(FILE, glb)];
        let mut app = match self {
            Self::Baozi => headless_baozi(assets),
            Self::Native => headless_native_gltf(assets),
        };
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        app
    }
}

#[test]
fn baozi_plays_procedural_showcase() {
    let loader = Loader::Baozi;
    let mut app = loader.app(&export_showcase(&showcase_recipe()));
    let scene = load_asset(&mut app, loader.scene_path());
    let root = spawn_world(&mut app, scene);
    let draws = Draws::get(app.world_mut(), root);
    let (player, node) = start_baozi_animation(&mut app, root);
    verify_geometry_and_material(app.world(), &draws, loader);
    let axes = loader.gltf_axis_signs();
    let tip = blade_tip(app.world(), draws.blade, axes);

    for (index, frame) in FRAMES.iter().enumerate() {
        let delta = if index == 0 {
            Duration::ZERO
        } else {
            Duration::from_millis(250)
        };
        *app.world_mut().resource_mut::<TimeUpdateStrategy>() =
            TimeUpdateStrategy::ManualDuration(delta);
        app.update();
        let world = app.world();
        let active = world
            .get::<AnimationPlayer>(player)
            .unwrap()
            .animation(node)
            .unwrap();
        assert_eq!(active.seek_time(), index as f32 * 0.25, "playhead");
        verify_pose(world, &draws, tip, axes, frame);
    }
}

#[test]
fn native_gltf_loads_procedural_showcase_at_rest() {
    let loader = Loader::Native;
    let mut app = loader.app(&export_showcase(&showcase_recipe()));
    let gltf = load_asset::<Gltf>(&mut app, ASSET);
    let scene = load_asset(&mut app, loader.scene_path());
    let gltfs = app.world().resource::<Assets<Gltf>>();
    assert_eq!(
        gltfs.get(&gltf).unwrap().default_scene.as_ref(),
        Some(&scene)
    );
    let root = spawn_world(&mut app, scene);
    let draws = Draws::get(app.world_mut(), root);
    let world = app.world();
    verify_geometry_and_material(world, &draws, loader);
    // Native clip loading and AnimationPlayer creation require Bevy's gltf_animation feature.
    let axes = loader.gltf_axis_signs();
    let tip = blade_tip(world, draws.blade, axes);
    verify_pose(world, &draws, tip, axes, &FRAMES[0]);
}

#[test]
fn texture_strengths_and_conflicting_uv_transform_differ_between_loaders() {
    let mut recipe = showcase_recipe();
    let coated = recipe.materials.get_mut("Coated").unwrap();
    coated.normal_scale = Some(0.5);
    coated.occlusion_strength = Some(0.5);
    coated.emissive_texture.as_mut().unwrap().offset = [0.5, 0.25];
    let glb = export_showcase(&recipe);

    for loader in [Loader::Baozi, Loader::Native] {
        let mut app = loader.app(&glb);
        let scene = load_asset(&mut app, loader.scene_path());
        let root = spawn_world(&mut app, scene);
        let draws = Draws::get(app.world_mut(), root);
        let rewrites_textures = loader == Loader::Baozi;
        verify_housing_material(app.world(), draws.housing, loader, rewrites_textures);
        if rewrites_textures {
            let report = load_asset::<BaoziSceneReport>(&mut app, format!("{ASSET}#Report"));
            let reports = app.world().resource::<Assets<BaoziSceneReport>>();
            let warnings: Vec<_> = reports
                .get(&report)
                .unwrap()
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.code == "bevy-material-texture")
                .map(|diagnostic| diagnostic.message.as_str())
                .collect();
            let [warning] = warnings.as_slice() else {
                panic!("expected one texture warning, got {warnings:?}");
            };
            assert!(warning.contains("Emissive texture"));
            assert!(warning.contains("only one UV transform"));
        }
    }
}

fn showcase_recipe() -> Recipe {
    Recipe::from_json_bounded(
        include_bytes!("fixtures/procedural_showcase.json"),
        &ModelBudget::default(),
    )
    .unwrap()
}

fn export_showcase(recipe: &Recipe) -> Vec<u8> {
    let mut scene = compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;
    let [clip] = scene.animations.as_slice() else {
        panic!("expected one procedural clip");
    };
    assert_eq!(clip.name.as_deref(), Some(CLIP));
    assert_eq!(clip.channels.len(), 2);
    for channel in &clip.channels {
        assert_eq!(channel.timestamps.first(), Some(&0.0));
        assert_eq!(channel.timestamps.last(), Some(&1.0));
        assert!(channel.timestamps.windows(2).all(|pair| pair[0] < pair[1]));
        for quarter in [0.25, 0.5, 0.75] {
            assert!(channel.timestamps.contains(&quarter));
        }
        for &time in &channel.timestamps {
            assert_eq!(f64::from(time as f32), time, "deliverable f32 key time");
        }
    }
    NarrowPositionsToF32
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes(FILE, &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{report:?}");
    bytes
}

fn verify_geometry_and_material(world: &World, draws: &Draws, loader: Loader) {
    let housing = mesh(world, draws.housing);
    assert_eq!(
        housing.primitive_topology(),
        PrimitiveTopology::TriangleList
    );
    let elements = housing
        .indices()
        .map_or(housing.count_vertices(), |indices| indices.len());
    // Six quads split into four quads each, with two triangles per refined quad.
    assert_eq!(
        elements,
        6 * 4 * 2 * 3,
        "{loader:?}: housing triangle count"
    );
    verify_housing_material(world, draws.housing, loader, false);
    assert_eq!(
        material(world, draws.blade).base_color.to_linear(),
        LinearRgba::new(1.0, 0.125, 0.25, 1.0),
    );
    assert_eq!(
        material(world, draws.arm).base_color.to_linear(),
        LinearRgba::new(0.125, 0.75, 0.5, 1.0),
    );
}

fn blade_tip(world: &World, draw: Entity, axes: Vec3) -> Vec3 {
    // Select the asymmetric outer corner from the spawned blade's real mesh.
    positions(mesh(world, draw))
        .iter()
        .map(|&position| Vec3::from_array(position))
        .find(|&point| {
            global(world, draw)
                .transform_point(point)
                .abs_diff_eq(FRAMES[0].tip * axes, TOLERANCE)
        })
        .expect("outer corner of the blade in its rest pose")
}

fn verify_pose(world: &World, draws: &Draws, tip: Vec3, axes: Vec3, frame: &Frame) {
    near(
        global(world, draws.rotor).translation(),
        Vec3::new(3.5, 1.25, 3.25) * axes,
        "socket pivot",
    );
    near(
        global(world, draws.blade).transform_point(tip),
        frame.tip * axes,
        "signed blade corner",
    );
    verify_skin(world, draws.arm, axes, frame);
}

fn start_baozi_animation(app: &mut App, root: Entity) -> (Entity, AnimationNodeIndex) {
    let player = {
        let world = app.world_mut();
        let mut children = world.query::<&Children>();
        only(
            children
                .query(world)
                .iter_descendants(root)
                .filter(|&entity| world.get::<AnimationPlayer>(entity).is_some()),
            "scene animation player",
        )
    };
    let report = load_asset::<BaoziSceneReport>(app, format!("{ASSET}#Report"));
    let graph = load_asset::<AnimationGraph>(app, format!("{ASSET}#AnimationGraph"));
    let world = app.world();
    let reports = world.resource::<Assets<BaoziSceneReport>>();
    let report = reports.get(&report).unwrap();
    let entry = report.animation_by_name(CLIP).unwrap();
    assert_eq!(entry.duration_seconds, 1.0);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "bevy-material-texture")
    );
    assert_eq!(world.get::<AnimationGraphHandle>(player).unwrap().0, graph);
    let graphs = world.resource::<Assets<AnimationGraph>>();
    let graph = graphs.get(&graph).unwrap();
    assert!(
        matches!(graph.get(entry.node_index).map(|node| &node.node_type), Some(AnimationNodeType::Clip(clip)) if clip == &entry.clip)
    );
    let node = entry.node_index;
    app.world_mut()
        .get_mut::<AnimationPlayer>(player)
        .unwrap()
        .play(node);
    (player, node)
}

struct Draws {
    housing: Entity,
    rotor: Entity,
    blade: Entity,
    arm: Entity,
}

impl Draws {
    fn get(world: &mut World, root: Entity) -> Self {
        let mut query = world.query::<&Children>();
        let children = query.query(world);
        let named = |name: &str| {
            only(
                children.iter_descendants(root).filter(|&entity| {
                    world
                        .get::<Name>(entity)
                        .is_some_and(|value| value.as_str() == name)
                }),
                name,
            )
        };
        let draws = |entity| {
            children
                .iter_descendants(entity)
                .filter(|&entity| world.get::<Mesh3d>(entity).is_some())
        };
        let rotor = named("Rotor");
        let blade = only(draws(rotor), "blade draw");
        let arm = only(draws(named("Arm")), "arm draw");
        let housing = only(
            draws(root).filter(|&draw| draw != blade && draw != arm),
            "housing draw",
        );
        Self {
            housing,
            rotor,
            blade,
            arm,
        }
    }
}

fn only(mut entities: impl Iterator<Item = Entity>, what: &str) -> Entity {
    let entity = entities.next().unwrap_or_else(|| panic!("missing {what}"));
    assert!(entities.next().is_none(), "expected one {what}");
    entity
}

struct Frame {
    tip: Vec3,
    elbow_axis: Vec3,
    blended_vertex: Vec3,
    arm_bounds: [Vec3; 2],
}

// World positions in glTF axes. The blade corner is (2, 3/8, 1/8) from
// the bearing. The arm's +X corners use 3/4 base and 1/4 elbow weight,
// with the elbow pivot half a meter along +X from the arm origin.
const REST_BOUNDS: [Vec3; 2] = [Vec3::new(-3.0, 2.75, 1.25), Vec3::new(1.0, 3.25, 1.75)];
const FRAMES: [Frame; 4] = [
    Frame {
        tip: Vec3::new(5.5, 1.625, 3.375),
        elbow_axis: Vec3::X,
        blended_vertex: Vec3::new(1.0, 3.25, 1.75),
        arm_bounds: REST_BOUNDS,
    },
    Frame {
        tip: Vec3::new(3.125, 3.25, 3.375),
        elbow_axis: Vec3::Y,
        blended_vertex: Vec3::new(0.5625, 3.5625, 1.75),
        arm_bounds: [Vec3::new(-3.0, 2.75, 1.25), Vec3::new(0.6875, 3.5625, 1.75)],
    },
    Frame {
        tip: Vec3::new(1.5, 0.875, 3.375),
        elbow_axis: Vec3::X,
        blended_vertex: Vec3::new(1.0, 3.25, 1.75),
        arm_bounds: REST_BOUNDS,
    },
    Frame {
        tip: Vec3::new(3.875, -0.75, 3.375),
        elbow_axis: Vec3::NEG_Y,
        blended_vertex: Vec3::new(0.6875, 2.8125, 1.75),
        arm_bounds: [Vec3::new(-3.0, 2.4375, 1.25), Vec3::new(0.6875, 3.25, 1.75)],
    },
];

fn verify_skin(world: &World, draw: Entity, axes: Vec3, frame: &Frame) {
    let skin = world.get::<SkinnedMesh>(draw).expect("skinned arm draw");
    let &[base, elbow] = skin.joints.as_slice() else {
        panic!("expected two joints");
    };
    assert_eq!(world.get::<Name>(base).unwrap().as_str(), "Base");
    assert_eq!(world.get::<Name>(elbow).unwrap().as_str(), "Elbow");
    near(
        global(world, base).translation(),
        Vec3::new(-1.0, 3.0, 1.5) * axes,
        "base joint",
    );
    let elbow = global(world, elbow);
    near(
        elbow.translation(),
        Vec3::new(-0.5, 3.0, 1.5) * axes,
        "elbow joint",
    );
    near(
        elbow.affine().transform_vector3(Vec3::X * axes),
        frame.elbow_axis * axes,
        "elbow direction",
    );

    let bindposes = world.resource::<Assets<SkinnedMeshInverseBindposes>>();
    let inverse_binds = bindposes.get(&skin.inverse_bindposes).unwrap();
    assert_eq!(inverse_binds.len(), 2);
    // Bevy's skin palette maps from mesh bind space directly to world space.
    let matrices = skin
        .joints
        .iter()
        .zip(inverse_binds.iter())
        .map(|(&joint, &inverse_bind)| {
            assert!(inverse_bind.is_finite());
            global(world, joint).to_matrix() * inverse_bind
        })
        .collect::<Vec<_>>();
    let mesh = mesh(world, draw);
    let Some(VertexAttributeValues::Uint16x4(joints)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
    else {
        panic!("expected per-vertex joint indices");
    };
    let Some(VertexAttributeValues::Float32x4(weights)) =
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)
    else {
        panic!("expected per-vertex joint weights");
    };
    let positions = positions(mesh);
    assert_eq!(positions.len(), joints.len());
    assert_eq!(positions.len(), weights.len());
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut found_blended = false;
    for ((&position, joints), weights) in positions.iter().zip(joints).zip(weights) {
        let position = Vec3::from_array(position);
        let world_position = joints
            .iter()
            .zip(weights)
            .map(|(&joint, &weight)| {
                matrices[usize::from(joint)].transform_point3(position) * weight
            })
            .sum::<Vec3>();
        assert!(world_position.is_finite());
        if (position * axes).abs_diff_eq(Vec3::new(2.0, 0.25, 0.25), TOLERANCE) {
            found_blended = true;
            near(
                world_position,
                frame.blended_vertex * axes,
                "blended arm corner",
            );
        }
        min = min.min(world_position * axes);
        max = max.max(world_position * axes);
    }
    assert!(found_blended, "arm mesh must contain the blended corner");
    near(min, frame.arm_bounds[0], "deformed arm minimum");
    near(max, frame.arm_bounds[1], "deformed arm maximum");
}

fn near(actual: Vec3, expected: Vec3, label: &str) {
    assert!(
        actual.abs_diff_eq(expected, TOLERANCE),
        "{label}: expected {expected}, got {actual}"
    );
}

fn global(world: &World, entity: Entity) -> &GlobalTransform {
    world.get::<GlobalTransform>(entity).unwrap()
}

fn mesh(world: &World, draw: Entity) -> &Mesh {
    world
        .resource::<Assets<Mesh>>()
        .get(&world.get::<Mesh3d>(draw).unwrap().0)
        .unwrap()
}

fn positions(mesh: &Mesh) -> &[[f32; 3]] {
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("draw has no float3 positions");
    };
    positions
}

fn material(world: &World, draw: Entity) -> &StandardMaterial {
    let handle = &world
        .get::<MeshMaterial3d<StandardMaterial>>(draw)
        .unwrap()
        .0;
    world
        .resource::<Assets<StandardMaterial>>()
        .get(handle)
        .unwrap()
}

fn verify_housing_material(world: &World, housing: Entity, loader: Loader, rewritten: bool) {
    let material = material(world, housing);
    assert_eq!(
        material.base_color.to_linear(),
        LinearRgba::new(0.25, 0.5, 0.75, 1.0)
    );
    assert_eq!(material.metallic, 0.625);
    assert_eq!(material.perceptual_roughness, 0.375);
    // Native glTF scales the complete LinearRgba by emissiveStrength.
    let emissive_alpha = match loader {
        Loader::Baozi => 1.0,
        Loader::Native => 3.0,
    };
    assert_eq!(
        material.emissive,
        LinearRgba::new(0.375, 0.75, 1.5, emissive_alpha)
    );
    assert_eq!(material.specular_transmission, 0.375);
    assert_eq!(material.ior, 1.25);
    assert_eq!(material.clearcoat, 0.75);
    assert_eq!(material.clearcoat_perceptual_roughness, 0.125);
    assert_eq!(
        material.uv_transform,
        Affine2::from_scale_angle_translation(Vec2::new(0.5, 0.75), 0.0, Vec2::new(0.125, 0.25))
    );

    let images = world.resource::<Assets<Image>>();
    let srgb = TextureFormat::Rgba8UnormSrgb;
    let data = TextureFormat::Rgba8Unorm;
    let check = |slot, handle: &Option<Handle<Image>>, size, format, pixels: &[[u8; 4]]| {
        let image = handle
            .as_ref()
            .and_then(|handle| images.get(handle))
            .unwrap_or_else(|| panic!("missing {slot} image"));
        assert_eq!(image.size(), size, "{slot} size");
        assert_eq!(image.texture_descriptor.format, format, "{slot} format");
        assert_eq!(
            image.data.as_deref(),
            Some(pixels.as_flattened()),
            "{slot} decoded PNG texels"
        );
    };
    let orange = [255, 137, 188, 255];
    let green = [99, 255, 0, 128];
    let orm = [51, 153, 102, 255];
    check(
        "base color",
        &material.base_color_texture,
        UVec2::splat(2),
        srgb,
        &[orange, green, green, orange],
    );
    check(
        "metallic roughness",
        &material.metallic_roughness_texture,
        UVec2::ONE,
        data,
        &[orm],
    );
    // Four samples of a wrapped U sine give alternating pairs of signed X normals.
    let (negative_x, positive_x, occlusion) = if rewritten {
        (
            [85, 128, 248, 255],
            [170, 128, 248, 255],
            [153, 255, 255, 255],
        )
    } else {
        ([54, 128, 232, 255], [201, 128, 232, 255], orm)
    };
    check(
        "normal",
        &material.normal_map_texture,
        UVec2::new(4, 1),
        data,
        &[negative_x, positive_x, positive_x, negative_x],
    );
    check(
        "occlusion",
        &material.occlusion_texture,
        UVec2::ONE,
        data,
        &[occlusion],
    );
    // Baozi drops a conflicting emissive binding. Native keeps the image and uses the base-color UV affine.
    if rewritten {
        assert!(material.emissive_texture.is_none());
    } else {
        check(
            "emissive",
            &material.emissive_texture,
            UVec2::new(2, 1),
            srgb,
            &[[0, 188, 255, 255], [255, 0, 137, 255]],
        );
    }
}
