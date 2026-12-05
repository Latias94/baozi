use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use baozi_bevy::BaoziPlugin;
use bevy::animation::{AnimatedBy, AnimationPlugin, AnimationTargetId};
use bevy::asset::{
    AssetPlugin, LoadState, RecursiveDependencyLoadState,
    io::{AssetSourceBuilder, AssetSourceId, memory::Dir, memory::MemoryAssetReader},
};
use bevy::camera::{
    primitives::Aabb,
    visibility::{DynamicSkinnedMeshBounds, VisibilityPlugin},
};
use bevy::gltf::{
    GltfExtras, GltfMaterialExtras, GltfMaterialName, GltfMeshExtras, GltfMeshName, GltfPlugin,
    GltfSceneExtras, GltfSceneName,
};
use bevy::image::ImagePlugin;
use bevy::mesh::{MeshPlugin, skinning::SkinnedMesh};
use bevy::pbr::PbrPlugin;
use bevy::prelude::*;
use bevy::shader::{Shader, ShaderLoader};
use bevy::transform::components::TransformTreeChanged;
use bevy::world_serialization::{WorldInstance, WorldSerializationPlugin};

pub fn headless_baozi<'a>(assets: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> App {
    let mut app = headless(assets);
    app.add_plugins(BaoziPlugin::default());
    app.finish();
    app.cleanup();
    app
}

pub fn headless_native_gltf<'a>(assets: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> App {
    let mut app = headless(assets);
    // PBR registers Bevy's glTF material handler without a render sub-app.
    app.init_asset::<Shader>()
        .init_asset_loader::<ShaderLoader>()
        .add_plugins((
            WorldSerializationPlugin,
            AnimationPlugin,
            ImagePlugin::default(),
            MeshPlugin,
            GltfPlugin::default(),
            PbrPlugin::default(),
        ))
        .register_type::<Name>()
        .register_type::<Transform>()
        .register_type::<GlobalTransform>()
        .register_type::<TransformTreeChanged>()
        .register_type::<ChildOf>()
        .register_type::<Children>()
        .register_type::<Visibility>()
        .register_type::<InheritedVisibility>()
        .register_type::<ViewVisibility>()
        .register_type::<Aabb>()
        .register_type::<Mesh3d>()
        .register_type::<GltfSceneName>()
        .register_type::<GltfMeshName>()
        .register_type::<GltfMaterialName>()
        .register_type::<GltfExtras>()
        .register_type::<GltfSceneExtras>()
        .register_type::<GltfMeshExtras>()
        .register_type::<GltfMaterialExtras>()
        .register_type::<DynamicSkinnedMeshBounds>()
        .register_type::<SkinnedMesh>()
        .register_type::<AnimationPlayer>()
        .register_type::<AnimationTargetId>()
        .register_type::<AnimatedBy>();
    app.finish();
    app.cleanup();
    app
}

fn headless<'a>(assets: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> App {
    let dir = Dir::default();
    for (name, bytes) in assets {
        dir.insert_asset(Path::new(name), bytes.to_vec());
    }
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .register_asset_source(
            AssetSourceId::Name("smoke".into()),
            AssetSourceBuilder::new(move || Box::new(MemoryAssetReader { root: dir.clone() })),
        )
        .add_plugins((AssetPlugin::default(), TransformPlugin, VisibilityPlugin));
    app
}

pub fn load_asset<A: Asset>(app: &mut App, path: impl Into<String>) -> Handle<A> {
    let path = path.into();
    let server = app.world().resource::<AssetServer>().clone();
    let asset = server.load::<A>(path.clone());
    advance(app, &path, |_| {
        if let LoadState::Failed(error) = server.load_state(asset.id()) {
            panic!("{path}: {error}");
        }
        match server.recursive_dependency_load_state(asset.id()) {
            RecursiveDependencyLoadState::Failed(error) => panic!("{path}: {error}"),
            _ => server.is_loaded_with_dependencies(asset.id()),
        }
    });
    asset
}

pub fn spawn_world(app: &mut App, scene: Handle<WorldAsset>) -> Entity {
    let root = app.world_mut().spawn(WorldAssetRoot(scene)).id();
    advance(app, "spawned WorldAsset", |world| {
        world.get::<WorldInstance>(root).is_some_and(|instance| {
            world
                .resource::<WorldInstanceSpawner>()
                .instance_is_ready(**instance)
        })
    });
    root
}

fn advance(app: &mut App, operation: &str, ready: impl Fn(&World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.update();
        if ready(app.world()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {operation}"
        );
        thread::sleep(Duration::from_millis(1));
    }
}
