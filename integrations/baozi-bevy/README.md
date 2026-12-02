# Baozi for Bevy

`BaoziPlugin` loads Baozi models directly as Bevy `WorldAsset` assets. The adapter
supports Bevy **0.20** and requires Rust **1.97.1** or newer. Its own Cargo
workspace and lockfile keep those requirements separate from Baozi's core
workspace. Rendering apps provide their own window, renderer, camera, and lights.

## Load a model

Add the adapter by path from a checkout of Baozi:

```toml
[dependencies]
baozi-bevy = { path = "../baozi/integrations/baozi-bevy" }
bevy = "0.20"
```

```rust
use baozi_bevy::BaoziPlugin;
use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, BaoziPlugin))
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn(WorldAssetRoot(assets.load("models/chair.obj")));
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(3.0, 2.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        DirectionalLight::default(),
        Transform::from_rotation(Quat::from_rotation_x(-0.8)),
    ));
}
```

If the app enables Bevy's native `bevy_gltf` loader, use
`DefaultPlugins.build().disable::<bevy::gltf::GltfPlugin>()` when you want Baozi
to own `.gltf` and `.glb`, including requests for labeled subassets. With a
narrow Bevy feature set that does not include `bevy_gltf`, there is no conflict.

The loader registers OBJ, STL, PLY, glTF/GLB, VRM, FBX, COLLADA, 3MF, and
USD/USDA/USDC/USDZ extensions. It uses Baozi's default scene selection. Relative
sidecars that Baozi discovers, such as glTF buffers or OBJ material libraries and
their images, are read from the same Bevy asset source as the model. The adapter
does not open native absolute paths, remote URLs, or unrelated asset sources.

## Render and animate

The GPU pipeline converts to `SceneSpace::WGPU`, triangulates surfaces, prepares
vertex attributes and four-influence skin weights, and runs
`ConvertMaterialsToMetallicRoughness`. `DecodeImagesToRaw` decodes supported
encoded images. The adapter projects base color (with a diffuse texture
fallback), metallic-roughness, emissive, tangent-space normal, and occlusion
textures as RGBA8. It packs separate metallic and roughness maps when there is
no authored packed map and the sources have compatible dimensions, UVs, and
samplers. A missing or omitted map leaves that channel's material factor in
effect. The adapter logs warnings for bindings it cannot project, including
separate opacity and height textures. It preserves UV set 0 or 1, a common UV
transform, channel swizzles, and color versus data interpretation. Samplers
use the authored filtering and wrapping where supported. Images are shared
across bindings when they need the same sampler, color interpretation, and
pixel layout. Authored sRGB vertex RGB is converted to linear values, with
alpha left unchanged.

Load the main `WorldAsset` without a label. Use `#Mesh0/Primitive0`, `#Material0`,
`#Animation0`, and `#Skin0/InverseBindposes` for individual assets. Indices are
zero-based Baozi arena indices after conditioning. A rigid copy of a primitive
with authored joint weights has a `/Rigid` suffix. Rigid triangles under a
negative authored world determinant share a `/Mirrored` variant with reversed
winding, keeping single-sided culling intact. The loader chooses the variant at
load time and does not track later determinant sign changes. `#AnimationGraph`
contains the clips in order when animations are present. The scene spawns one
`AnimationPlayer`, already linked to the graph. After spawn, find the player
under your `WorldAssetRoot` and call `player.play(AnimationNodeIndex::new(1)).repeat()`
to play clip 0. The graph root is node 0 and clip *n* is node *n + 1*.

Node tracks use Baozi's escaped canonical node paths as Bevy animation target
identities, not display names. Duplicate or unnamed siblings remain distinct.
To reconstruct a node's `AnimationTargetId`, collect the full canonical path
as a single string with `[path].into_iter().collect()`.
Skinning uses the remapped joint entities and the authored inverse bind
matrices. Each skinned placement must first yield a finite Baozi mesh-local
palette. Morph target deltas are stored in Bevy meshes. Child meshes reference the
placement's `MorphWeights`, which Bevy's `WeightsCurve` animates directly.
Node visibility propagates through the hierarchy to mesh placements.

This is a runtime projection, not an interchange round trip. It does not
project source cameras, lights, material variants, extra material lobes, sparse
morph animation channels, or animation pointers. Texture layers and independent
per-map UV transforms that cannot be represented by `StandardMaterial` are not
baked. Color and data images have one mip level, and border/decal wrapping falls
back to clamp-to-edge. Animation uses endpoint clamping. Non-TRS matrices,
skinned batches with nonidentity placements, and skinned primitives with empty
or all-zero influence rows are rejected. The adapter does not enable Baozi's
optional Draco decoder and does not convert KTX2 textures into raw pixels.

## Run the checks

From this directory, use Rust 1.97.1 or newer and install
`cargo-nextest`. Reuse Baozi's root target directory:

```sh
export CARGO_TARGET_DIR="$(git rev-parse --show-toplevel)/target"
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo fmt -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo nextest run --locked
cargo nextest run --locked --features bevy/debug_glam_assert
```

The tests use Bevy's in-memory asset reader and spawn real Bevy scenes. They do
not need a window, GPU, or external fixture download.
