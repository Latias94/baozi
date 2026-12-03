#![forbid(unsafe_code)]
//! View a Baozi model with `cargo run --example viewer -- [ASSET_PATH]`.
//!
//! With no path, the viewer loads an animated glTF from an in-memory Bevy asset source.
//! For a file path, keep its relative sidecars within the model's directory tree.
//!
//! This example's Bevy features leave the built-in `GltfPlugin` disabled so the default
//! Baozi extensions include `.gltf` and `.glb`. In an app with Bevy's glTF feature,
//! use `DefaultPlugins.build().disable::<bevy::gltf::GltfPlugin>()` for the same setup.
//! To keep Bevy's glTF loader alongside Baozi, leave `DefaultPlugins` enabled and use
//! `BaoziPlugin::new().with_limits(limits).with_extensions(["fbx", "usd", "usda", "usdc",
//! "usdz", "obj", "dae", "stl", "ply", "3mf"])` for the other formats.

use std::{env, io, path::Path};

use baozi::ImportLimits;
use baozi_bevy::{BaoziPlugin, BaoziSceneReport};
use bevy::{
    animation::graph::AnimationGraphHandle,
    asset::{
        AssetApp, AssetPath, AssetPlugin, LoadState,
        io::{
            AssetSourceBuilder,
            memory::{Dir, MemoryAssetReader},
        },
    },
    prelude::*,
    render::view::Tonemapping,
    world_serialization::WorldInstanceReady,
};

const DEMO_PATH: &str = "demo://bounce.gltf";

fn main() -> Result<AppExit, io::Error> {
    let mut app = App::new();
    let mut files = AssetPlugin::default();
    let path = if let Some(path) = env::args_os().nth(1) {
        let path = std::path::absolute(path)?;
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a model file path",
            ));
        };
        files.file_path = parent
            .to_str()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "expected a UTF-8 model directory",
                )
            })?
            .to_owned();
        AssetPath::from_path(Path::new(name)).into_owned()
    } else {
        register_demo(&mut app);
        AssetPath::parse(DEMO_PATH)
    };
    let limits = ImportLimits::default().with_max_image_bytes(32 * 1024 * 1024);
    app.add_plugins((
        DefaultPlugins.set(files),
        BaoziPlugin::new().with_limits(limits),
    ));
    init_viewer(&mut app, path);
    Ok(app.run())
}

fn init_viewer(app: &mut App, path: AssetPath<'static>) {
    app.insert_resource(ModelPath(path))
        .insert_resource(ClearColor(Color::srgb(0.05, 0.07, 0.10)))
        .add_systems(Startup, setup)
        .add_systems(Update, spawn_model);
}

#[derive(Resource)]
struct ModelPath(AssetPath<'static>);

#[derive(Resource)]
struct PendingModel {
    world: Handle<WorldAsset>,
    report: Handle<BaoziSceneReport>,
}

fn setup(mut commands: Commands, assets: Res<AssetServer>, model: Res<ModelPath>) {
    commands.insert_resource(PendingModel {
        world: assets.load(model.0.clone()),
        report: assets.load(model.0.clone().with_label("Report")),
    });
    commands.spawn((
        Camera3d::default(),
        Tonemapping::AcesFitted,
        Transform::from_xyz(1.8, 1.35, 3.2).looking_at(Vec3::Y * 0.25, Vec3::Y),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 12_000.0,
            ..default()
        },
        Transform::from_xyz(2.0, 4.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

fn spawn_model(
    mut commands: Commands,
    model: Res<ModelPath>,
    pending: Option<Res<PendingModel>>,
    assets: Res<AssetServer>,
    reports: Res<Assets<BaoziSceneReport>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(pending) = pending else { return };
    if let LoadState::Failed(error) = assets.load_state(pending.world.id()) {
        eprintln!("{error}");
        exit.write(AppExit::error());
        commands.remove_resource::<PendingModel>();
        return;
    }
    if !assets.is_loaded_with_dependencies(pending.world.id()) {
        return;
    }
    let Some(report) = reports.get(&pending.report) else {
        return;
    };

    println!("format={} path={}", report.format, model.0);
    for asset in &report.observed_assets {
        println!("asset={} status={:?}", asset.path, asset.status);
    }
    for diagnostic in &report.diagnostics {
        println!("{diagnostic}");
    }
    for entry in &report.animations {
        println!(
            "animation={} name={:?} duration={}s graph_node={:?}",
            entry.index, entry.name, entry.duration_seconds, entry.node_index
        );
    }

    let mut root = commands.spawn(WorldAssetRoot(pending.world.clone()));
    if let Some(entry) = report.first_animation() {
        let graph: Handle<AnimationGraph> =
            assets.load(model.0.clone().with_label("AnimationGraph"));
        let node = entry.node_index;
        root.observe(
            move |ready: On<WorldInstanceReady>,
                  children: Query<&Children>,
                  mut players: Query<(&AnimationGraphHandle, &mut AnimationPlayer)>| {
                for child in children.iter_descendants(ready.entity) {
                    if let Ok((attached_graph, mut player)) = players.get_mut(child)
                        && attached_graph.0 == graph
                    {
                        player.play(node).repeat();
                        info!("Playing animation at graph node {node:?}");
                    }
                }
            },
        );
    }
    commands.remove_resource::<PendingModel>();
}

fn register_demo(app: &mut App) {
    const GLTF: &str = r#"{
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Octahedron", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {
            "baseColorFactor": [0.05, 0.64, 0.75, 1.0], "metallicFactor": 0.1, "roughnessFactor": 0.5
        }}],
        "animations": [{"name": "Bounce", "samplers": [{"input": 2, "output": 3}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]
        }],
        "buffers": [{"uri": "bounce.bin", "byteLength": 168}],
        "bufferViews": [
            {"buffer": 0, "byteLength": 72},
            {"buffer": 0, "byteOffset": 72, "byteLength": 48},
            {"buffer": 0, "byteOffset": 120, "byteLength": 12},
            {"buffer": 0, "byteOffset": 132, "byteLength": 36}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 6, "type": "VEC3",
             "min": [-0.65, -0.8, -0.65], "max": [0.65, 0.8, 0.65]},
            {"bufferView": 1, "componentType": 5123, "count": 24, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "SCALAR", "min": [0.0], "max": [2.0]},
            {"bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC3"}
        ]
    }"#;
    let positions = [
        [0.0_f32, 0.8, 0.0],
        [0.0, -0.8, 0.0],
        [0.65, 0.0, 0.0],
        [0.0, 0.0, 0.65],
        [-0.65, 0.0, 0.0],
        [0.0, 0.0, -0.65],
    ];
    let indices = [
        [0_u16, 3, 2],
        [0, 4, 3],
        [0, 5, 4],
        [0, 2, 5],
        [1, 2, 3],
        [1, 3, 4],
        [1, 4, 5],
        [1, 5, 2],
    ];
    let times = [0.0, 1.0, 2.0];
    let translations = [[0.0, -0.2, 0.0], [0.0, 0.75, 0.0], [0.0, -0.2, 0.0]];
    let mut bytes = Vec::with_capacity(168);
    bytes.extend(positions.into_iter().flatten().flat_map(f32::to_le_bytes));
    bytes.extend(indices.into_iter().flatten().flat_map(u16::to_le_bytes));
    bytes.extend(times.into_iter().flat_map(f32::to_le_bytes));
    bytes.extend(
        translations
            .into_iter()
            .flatten()
            .flat_map(f32::to_le_bytes),
    );

    let dir = Dir::default();
    dir.insert_asset(Path::new("bounce.gltf"), GLTF.as_bytes().to_vec());
    dir.insert_asset(Path::new("bounce.bin"), bytes);
    app.register_asset_source(
        "demo",
        AssetSourceBuilder::new(move || Box::new(MemoryAssetReader { root: dir.clone() })),
    );
}

#[cfg(test)]
mod tests {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    use bevy::{camera::visibility::VisibilityPlugin, time::TimeUpdateStrategy};

    use super::*;

    #[test]
    fn demo_spawns_and_loops_through_the_viewer_systems() {
        let mut app = App::new();
        register_demo(&mut app);
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            TransformPlugin,
            VisibilityPlugin,
            BaoziPlugin::new(),
        ))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            250,
        )));
        init_viewer(&mut app, AssetPath::parse(DEMO_PATH));
        app.finish();
        app.cleanup();

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.update();
            assert!(app.should_exit().is_none(), "the demo failed to load");
            let world = app.world_mut();
            let completed = world.query::<&AnimationPlayer>().iter(world).any(|player| {
                player
                    .playing_animations()
                    .any(|(_, clip)| clip.completions() > 0 && !clip.is_finished())
            });
            if completed {
                break;
            }
            assert!(Instant::now() < deadline, "the demo animation did not loop");
            thread::sleep(Duration::from_millis(1));
        }
    }
}
