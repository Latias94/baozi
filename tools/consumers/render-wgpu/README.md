# Headless Baozi renderer

`baozi-render-wgpu` checks that Baozi scenes reach an indexed GPU draw and produce
inspectable pixels. The file entry point calls `baozi_asset_consumer::load_for_render`,
which uses `baozi::load_file` with default Lenient import settings and a Baozi
postprocess pipeline. The pipeline prepares triangles, converts the scene to
`SceneSpace::WGPU`, fills missing normals and tangents, unifies attributes into
the vertex domain, limits skin influences, and splits large primitives.

`baozi-eval` applies authored instance transforms, morph weights, and skinning on the CPU.
A selected animation clip can override the base pose at a given source time. Each draw uploads
the resulting world-space positions, normals, and signed tangents, material inputs from the
scene, and indices packed into 16 or 32 bits. The renderer submits indexed triangles with depth
testing to wgpu and reads back linear color (`RGBA16Float`) and a `R32Uint` draw ID attachment.

## Minimal indexed draw

[`minimal_wgpu.rs`](examples/minimal_wgpu.rs) imports an inline OBJ triangle,
normalizes it to a unit box and packs it with a derived vertex layout. It draws
offscreen, checks foreground and background pixels, and writes a 256 × 256 PNG.

```console
cargo run --locked -p baozi-render-wgpu --example minimal_wgpu
```

The default output is `target/minimal_wgpu.png`. Set `BAOZI_WGPU_OUTPUT` to
choose a different file in an existing directory.

## Render an asset

Run the workspace binary from the repository root. The example renders the pinned
BoxTextured fixture without a display surface.

```console
cargo run --locked -p baozi-render-wgpu -- adapters
cargo run --locked -p baozi-render-wgpu -- render --asset tools/consumers/assets/fixtures/upstream/Models/BoxTextured/glTF/BoxTextured.gltf --output target/box-textured
```

| Platform | Automatic backend | Explicit selection |
| --- | --- | --- |
| macOS | Metal | `--backend metal` |
| Linux | Vulkan, including software ICDs | `--backend vulkan --fallback` for CPU-only Vulkan (Mesa lavapipe) |
| Windows | DX12, then Vulkan | `--backend dx12` or `--backend vulkan` |

Use `adapters --backend NAME` to list the drivers for a specific backend. Add
`--adapter NAME --vendor ID --device ID` to pin the exact adapter when qualifying a
driver. `--vendor` and `--device` accept decimal or `0x` hex numbers. The Vulkan
loader must see a compatible installable client driver (ICD). On Linux without a
physical GPU, install the Vulkan loader and the Mesa Vulkan drivers. Debian and
Ubuntu package them as `libvulkan1` and `mesa-vulkan-drivers`.

The default orthographic camera frames the evaluated pose. Use `--camera-node ID`
to select an authored camera by its Baozi node index, or `--eye X,Y,Z` for a
perspective view toward `-Z` with `+Y` up. Set `--clip INDEX --time SECONDS` to
sample a clip. `--width` and `--height` default to `512`. Paths can be passed as a
single `--asset PATH` or split into `--root DIRECTORY --asset RELATIVE_PATH`.
With `--root`, the import runs before GPU initialization, and the filesystem
backend rejects absolute references, traversal above the root and symlinks
pointing outside it. Without `--root`, the renderer uses the regular file entry
point.
`--source-revision REVISION` records provenance in the JSON report.

The output prefix names four files in an existing directory.

| Suffix | Contents |
| --- | --- |
| `.png` | Straight-alpha preview with tone mapping and sRGB encoding |
| `.rgba32f` | Four little-endian `f32` values per pixel, top-to-bottom, linear and composited over transparent black |
| `.draw-ids.u32` | One little-endian `u32` per pixel, top-to-bottom, with `0` for clear and `1..N` for entries in `indexed_draws` |
| `.json` | Adapter, dimensions, pose selection, submitted index counts and visible pixel counts |

Visible pixel counts come from the depth-tested ID attachment. An occluded draw
can have a nonzero index count and zero visible pixels. For alpha blending, the ID
identifies the last surviving fragment at that pixel.

## Rendering profile

The shader supports unlit and metallic-roughness shading with GGX/Smith direct
lighting. It reads base color, vertex color, metallic-roughness, normal, emissive,
and occlusion inputs. Texture coordinates follow the binding's UV set and affine
transform. Normal maps use the signed world-space tangent frame when it matches
the sampled UV channel. Morph targets change tangent directions without changing
the authored sign, and reflected node or skin transforms reverse that sign.
Without a usable tangent frame, the shader derives one from the evaluated
positions and transformed UVs. PNG and JPEG use Rust image decoders. Sampling
applies the material's color interpretation, swizzle and sampler state. The
renderer handles opaque surfaces, masks using the scene's `f32` cutoff, and
back-to-front source-over blending at primitive granularity. A default
directional light and ambient fill illuminate assets without authored lights.
Authored cameras and directional, point, spot and ambient lights use the
evaluated node transforms.

This consumer targets fixture verification and previews. Extended PBR layers
such as clearcoat, sheen and transmission, image-based lighting, GPU deformation,
and the former detached renderer's resource budgets and mask precision profile
are outside this rendering profile.

## Verify native readback

```console
cargo nextest run --locked -p baozi-render-wgpu
cargo nextest run --locked -p baozi-render-wgpu --test cpu_gpu_parity --success-output immediate
```

The readback tests require a native adapter and fail if none can be initialized.
The parity tests use Baozi's CPU comparison panels to supply an
`ExplicitOrthoCamera` to `Renderer::render_with_mode`. Its dimensions must match
the CPU panel, and its input scene must be prepared in `SceneSpace::WGPU`.
`RenderMode::UnlitAlbedo` samples level zero with the base texture's magnification
filter, applies opaque or masked alpha, and leaves the renderer's culling in
effect. The CPU visual comparison captures both face orientations, so test
single-sided surfaces from the front for coverage parity.

`RenderedFrame::into_comparison_capture` encodes the linear readback once to
sRGB and uses the GPU's draw IDs, depth and facing for `compare_captures`.
It does not use the tone-mapped preview PNG.

The pinned Khronos corpus also exercises exported GLB after a Strict re-import, comparing
submitted draws, foreground coverage and linear color against the source render.
Set `BAOZI_GPU_BACKEND=metal`, `vulkan`, or `dx12` to verify a specific backend.
`BAOZI_GPU_FALLBACK=1` forces a software adapter. Set `BAOZI_GPU_ADAPTER`,
`BAOZI_GPU_VENDOR`, and `BAOZI_GPU_DEVICE` together to pin an adapter in tests.
The test vendor and device IDs are decimal.

The upstream suite checks index counts and visible GPU draw IDs in ten pinned
Khronos assets, including `AttenuationTest` and `SpecularTest` under the base
rendering profile. It does not verify volume, transmission or specular extensions.
The textured assets are compared against a render with the base color texture
removed, and `SimpleSkin` and `CesiumMan` also exercise animation with a fixed camera.
Other tests check hierarchy, reflections and depth, morphing and skinning,
authored light and camera placement, UV transforms, sRGB transfer, sampler
behavior, tangent handedness in normal maps and the equivalence of quantized
and physical floating-point geometry. [Fixture sources and licenses](../assets/fixtures/README.md)
