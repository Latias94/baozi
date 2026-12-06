# Baozi for Bevy

[![Crates.io](https://img.shields.io/crates/v/baozi-bevy.svg)](https://crates.io/crates/baozi-bevy)
[![docs.rs](https://img.shields.io/docsrs/baozi-bevy)](https://docs.rs/baozi-bevy)
[![Integrations CI](https://github.com/Latias94/baozi/actions/workflows/integrations.yml/badge.svg)](https://github.com/Latias94/baozi/actions/workflows/integrations.yml)
[![MSRV 1.97.1](https://img.shields.io/badge/MSRV-1.97.1-blue?logo=rust)](https://github.com/Latias94/baozi/blob/main/integrations/baozi-bevy/Cargo.toml)
[![unsafe forbidden](https://img.shields.io/badge/unsafe-forbidden-brightgreen)](https://github.com/Latias94/baozi/blob/main/integrations/baozi-bevy/src/lib.rs)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/Latias94/baozi#license)

`BaoziPlugin` loads Baozi models directly as Bevy `WorldAsset` assets. The adapter
supports Bevy **0.20** and requires Rust **1.97.1** or newer. Its own Cargo
workspace and lockfile keep those requirements separate from Baozi's core
workspace. Rendering apps provide their own window, renderer, camera, and lights.

## Install & load a model

```toml
[dependencies]
baozi-bevy = "0.2"
bevy = "0.20"
```

```rust
use baozi_bevy::BaoziPlugin;
use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, BaoziPlugin::default()))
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

### Coexisting with Bevy's built-in `GltfPlugin`

`BaoziAssetLoader` registers only the file extensions corresponding to `baozi-bevy`'s enabled
format features. To keep Bevy's native `GltfPlugin` for `.gltf` and `.glb` while letting Baozi
load FBX, OpenUSD, OBJ, or other formats without disabling `GltfPlugin`:

```toml
[dependencies]
baozi-bevy = { version = "0.2", default-features = false, features = ["format-fbx", "format-usd", "format-obj"] }
```

When you do enable `format-gltf` (included in `default`) alongside `DefaultPlugins` and want
Baozi to own `.gltf` and `.glb` (including labeled subassets), disable Bevy's built-in loader with
`DefaultPlugins.build().disable::<bevy::gltf::GltfPlugin>()`. To override the registered
extensions, call `BaoziPlugin::with_extensions(...)`.

### Configure import limits and glTF validation

Use `BaoziPlugin::with_importer(Arc<Importer>)` to share a configured Baozi importer with the
loader. The importer's limits apply to dependency discovery, import, and default image decoding.
An explicit `BaoziPlugin::with_limits(...)` overrides those limits regardless of builder order.
When registering a loader directly, `BaoziAssetLoader::with_importer(...)` accepts either an
owned `Importer` or an `Arc<Importer>`. After initializing the Bevy asset types, call
`loader.register(&mut app)` to enable bounded reads for external sidecars.

The default importer uses Lenient mode. With the `format-gltf` feature, both `BaoziPlugin` and
`BaoziAssetLoader` offer `with_strict_gltf(preset)`. It enables Strict mode for all formats
handled by the loader and selects the numeric tolerances for glTF. In Baozi 0.2.0, glTF defaults
to Khronos Validator tolerances in Strict mode. Choose `GltfStrictPreset::Exact` to use Baozi's
0.1.x checks. Explicit tolerances set on the importer with `GltfOptions::with_strict_tolerances(...)`
or `GltfOptions::khronos_validator()` take precedence over the preset.

Add `baozi = { version = "0.2", default-features = false }` to your app's dependencies to use
the importer and preset types directly.

```rust
use std::sync::Arc;

use baozi::{ImportLimits, Importer, formats::gltf::GltfStrictPreset};
use baozi_bevy::BaoziPlugin;

let limits = ImportLimits::default().with_max_image_bytes(32 * 1024 * 1024);
let importer = Arc::new(Importer::default().with_limits(limits));
let plugin = BaoziPlugin::new()
    .with_importer(importer)
    .with_strict_gltf(GltfStrictPreset::Exact);
```

### Cargo features

| Feature | Default | Description |
| --- | :---: | --- |
| `all-formats` | Yes | Enables all 9 scene/mesh formats (`format-stl`, `format-obj`, `format-ply`, `format-gltf`, `format-vrm`, `format-3mf`, `format-fbx`, `format-collada`, `format-usd`) |
| `format-gltf`, `format-vrm` | Yes | glTF 2.0 / GLB (`.gltf`, `.glb`) and VRM 0.x / 1.0 (`.vrm`) |
| `format-fbx` | Yes | Binary and ASCII FBX 7.1–7.7 (`.fbx`) |
| `format-usd` | Yes | OpenUSD layers and packages (`.usd`, `.usda`, `.usdc`, `.usdz`) |
| `format-obj`, `format-stl`, `format-ply` | Yes | Wavefront OBJ/MTL, STL, and PLY |
| `format-collada`, `format-3mf` | Yes | COLLADA (`.dae`) and 3MF (`.3mf`) |
| `draco` | No | Pure-Rust Draco 2.2 mesh decoding for glTF/GLB (implies `format-gltf`) |
| `parallel` | No | Rayon parallel import and post-processing passes (non-WASM targets) |

The loader uses Baozi's default scene selection. Relative sidecars that Baozi discovers, such as
glTF buffers or OBJ material libraries and their images, are read from the same Bevy asset
source as the model. The adapter does not open native absolute paths, remote URLs, or unrelated
asset sources.

## Render and animate

The GPU pipeline converts to `SceneSpace::WGPU`, triangulates surfaces, prepares
vertex attributes and four-influence skin weights, and runs
`ConvertMaterialsToMetallicRoughness`. `DecodeImagesToRaw` decodes supported
encoded images within the configured import budgets. The adapter maps the
material factors to `StandardMaterial` fields `base_color`, `metallic`,
`perceptual_roughness`, `ior`, `specular_transmission`, `clearcoat`, and
`clearcoat_perceptual_roughness`. It derives `reflectance` from IOR and
multiplies emissive RGB by the authored emissive strength.

The adapter projects base color (with a diffuse texture fallback),
metallic-roughness, emissive, tangent-space normal, and occlusion textures as
RGBA8. Transmission and clearcoat use their scalar factors only. Their texture
bindings, including clearcoat normals, produce projection warnings. The adapter
packs compatible metallic and roughness maps when no packed map is authored.
Packing requires matching dimensions, UVs, and samplers. A missing or omitted
map leaves that channel's material factor in effect.

Each supported slot uses UV set 0 or 1. The first projected binding sets the
shared material UV transform. Additional layers, bindings with a conflicting
transform, and unsupported slots such as separate opacity and height produce
projection warnings. The adapter preserves channel swizzles and color versus
data interpretation and applies normal scale and occlusion strength to the
uploaded texels. Samplers use the authored filtering and wrapping where
supported. Images are shared across bindings with the same sampler, color
interpretation, and pixel layout. Authored sRGB vertex RGB is converted to
linear values, with alpha left unchanged.

For glTF, Baozi uses the authored `KHR_texture_transform` rotation. Bevy
0.20.1's native `GltfPlugin` negates that rotation. With an IOR of `1.25`
and no specular extension, Baozi sets `reflectance` to `5/18` while the
native loader keeps the `StandardMaterial` default of `0.5`.

Load the main `WorldAsset` without a label. Use `#Mesh0/Primitive0`, `#Material0`,
`#Animation0`, and `#Skin0/InverseBindposes` for individual assets. Indices are
zero-based Baozi arena indices after conditioning. A rigid copy of a primitive
with authored joint weights has a `/Rigid` suffix. Rigid triangles under a
negative authored world determinant share a `/Mirrored` variant with reversed
winding, keeping single-sided culling intact. The loader chooses the variant at
load time and does not track later determinant sign changes. `#AnimationGraph`
contains the clips in order when animations are present. The scene spawns one
`AnimationPlayer`, already linked to the graph.

With `BaoziPlugin`, load `#Report` as a `Handle<BaoziSceneReport>` on any successfully loaded model.
It includes the format ID, observed source paths and their access outcomes, and
structured import, conditioning, and projection diagnostics. `has_warnings()`
checks the retained diagnostics. The animation catalog includes each clip handle,
authored name, duration, and node index in `#AnimationGraph`.
For a manually registered `BaoziAssetLoader`, call `app.init_asset::<BaoziSceneReport>()`
and enable the label with `BaoziAssetLoader::with_scene_reports()`.

```rust
let report: Handle<BaoziSceneReport> = asset_server.load("models/rig.fbx#Report");

// After the report has loaded and the WorldAssetRoot has spawned its player.
if let Some(entry) = reports.get(&report).and_then(|report| {
    report.animation_by_name("Walk").or_else(|| report.first_animation())
}) {
    player.play(entry.node_index).repeat();
}
```

Node tracks use Baozi's escaped canonical node paths as Bevy animation target
identities, not display names. Duplicate or unnamed siblings remain distinct.
To reconstruct a node's `AnimationTargetId`, collect the full canonical path
as a single string with `[path].into_iter().collect()`.
Skinning uses the remapped joint entities and the authored inverse bind
matrices. Each skinned placement must first yield a finite Baozi mesh-local
palette. Morph target deltas are stored in Bevy meshes. Child meshes reference the
placement's `MorphWeights`, which Bevy's `WeightsCurve` animates directly.
Node visibility propagates through the hierarchy to mesh placements.

The runtime projection omits source cameras, lights, material variants, sparse
morph animation channels, and animation pointers. Color and data images have one
mip level, and border/decal wrapping falls back to clamp-to-edge. Animation uses
endpoint clamping. The loader rejects non-TRS matrices, skinned batches with
nonidentity placements, and skinned primitives with empty or all-zero influence
rows. Enable the optional `draco` feature for Draco-compressed glTF meshes. The
adapter does not transcode KTX2 textures into raw pixels.

## Run the viewer

From this directory, open the bundled animated scene or pass a model file path.
The viewer prints the scene report and loops the first animation when one is available.
Place relative sidecars within the model's directory tree.

```sh
cargo run --example viewer
cargo run --example viewer -- path/to/model.fbx
```

## Run the checks

From this directory, use Rust 1.97.1 or newer and install
`cargo-nextest`. Use the integration's standalone target directory.

```sh
export RUSTC_WRAPPER="" CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo fmt -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo check --locked --examples --all-features
cargo nextest run --locked
cargo nextest run --locked --features bevy/debug_glam_assert
RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --all-features
```

The tests use Bevy's in-memory asset reader and spawn real Bevy scenes. They do
not need a window, GPU, or external fixture download.
