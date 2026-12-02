# Baozi Roadmap

Baozi is a Rust-native library for loading 3D assets and preparing them for tools and engines.
Its first canonical release, `0.1.0`, establishes the owned scene model, format plugin contracts,
and lockstep versioning for the Rust crates. The format support matrix describes the
runtime profiles and the release policy defines the qualification and publication gates.
[Format support](formats/support-matrix.md) · [Release policy](contributing/release-policy.md)

## `0.1.0` Foundation

- **Scene and import.** Inspect or edit an owned `Scene` through typed arena IDs and validate it
  at operation boundaries. Read models from files, memory, or an application-provided `AssetIo`.
  Both import modes enforce resource limits and backend authorization. Lenient import reports
  recoveries for selected format deviations.
  [Scene model](model/scene-ir.md) · [Parser and IO boundaries](security/parser-threat-model.md)
- **Asset preparation.** Compose post-process passes to convert coordinate spaces, preserve or
  unify attribute domains, generate normals and tangents, and prepare indexed geometry. Sample
  animation with reusable pose storage, pack vertex data, and optionally decode or transcode
  textures for the target engine.
  [Engine integration](guides/engine-integration.md) · [WASM IO](guides/wasm-browser-viewer.md)
- **Conversion and extensions.** Use the CLI to inspect scenes, dependencies, features, and mesh
  quality before conversion. The library supports six export profiles, including glTF/GLB and
  OpenUSD. Applications can register format and processing plugins, and the standalone Bevy
  adapter consumes conditioned scenes.
  [CLI usage](../crates/baozi-cli/README.md) · [Format onboarding](contributing/format-onboarding.md)

Consumer tests compare Khronos and Assimp assets and pinned ufbx and Pixar references. They also
exercise Strict GLB round trips and indexed GPU readback. The wild-corpus workflow runs the CLI on
pinned fixture roots and records rejections separately from test failures. The scale harness measures
time and peak resident memory at up to one million triangles and compares serial and parallel GLB
output.
[Verification](testing/behavior-gates.md) · [Scale benchmarks](testing/benchmarks.md)

## After `0.1.0`

- Extend existing format profiles using real assets and recorded parity checks. Start with cases
  that have a concrete runtime consumer and an independent reference implementation.
- Profile importer and conditioning working sets separately. Investigate the measured USDA import
  and PLY conditioning peaks in their respective workloads.
  [Scale benchmarks](testing/benchmarks.md)
- Expand DCC provenance coverage and parity suites across Blender, Maya, and 3ds Max FBX assets,
  and evaluate additional motion or avatar formats (such as PMX) when a concrete runtime consumer
  and reference oracle justify each profile.
