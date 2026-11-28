# Baozi Roadmap

> **Active Architecture Charter (2026-11-26 Reset)**: Baozi is undergoing a pre-release v2
> architecture reset governed by [ADR 0049](adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md)
> and executed through the [Fearless Architecture Reset Plan](plans/2026-11-26-fearless-architecture-reset-plan.md).
> Because the workspace is unreleased (`0.1.0`), breaking changes and removal of superseded crates,
> modules, and compatibility shims are explicitly authorized.

## Product Direction

Baozi aims to be a **Rust-native 3D model loading and geometry processing ecosystem library**
inspired by Assimp's format breadth and ergonomics, while improving on Assimp with modern Rust
foundations:

- **Safe, open, owned Scene IR** (`#![forbid(unsafe_code)]`, direct struct access, `u32` typed IDs,
  `LogicalMesh -> Primitive -> MeshInstance`, flat contiguous index streams, typed PBR/Legacy
  materials, vertex-major skinning, and `Scene::validate()`).
- **Zero-ceremony caller DX** (`baozi::load_file("model.gltf")?` out of the box with portable
  `Read + Seek` Asset IO and lexical root confinement).
- **Simple, ecosystem-friendly `FormatImporter` plugin trait** so community and first-party formats
  can leverage proven pure-Rust, WASM-safe crates (`serde_json`, `quick-xml`, `rawzip`, `flate2`,
  `memchr`, `bytemuck`).
- **Composable, extensible `baozi-postprocess` pipeline** (`PostProcessPass`, `Pipeline`, presets,
  `UnifyAndJoinVertices`, MikkTSpace tangents, `earcut` triangulation, crease-angle smooth normals,
  `ConvertSpace` + `FlipUVs`, `LimitBoneWeights`, `PreTransformVertices`, `SplitLargeMeshes`,
  `OptimizeVertexCache`, `GenerateBounds`).
- **Security strictness separated from format tolerance**: bounds, checked arithmetic, cycle/depth
  limits, and zero-panic/zero-UB invariants are always enforced; real-world exporter quirks are
  degraded gracefully with structured `Diagnostic` warnings in default `Lenient` mode, with an
  opt-in `Strict` validation mode.

## v2 Foundation

The default importer covers glTF/GLB, VRM 1.0, FBX, COLLADA, OpenUSD runtime assets, 3MF,
OBJ/MTL, PLY, and STL.
The optional `export` feature writes GLB/glTF, STL, OBJ/MTL, PLY, and 3MF. The installable `baozi` CLI
lists scenes and external dependencies before decoding geometry. The `archive` feature exposes
the bounded ZIP namespace used by the 3MF importer.

The consumer tests check pinned Khronos and Assimp assets, Strict GLB round trips, and indexed
GPU readback of the original and exported scenes. Optional reference roots extend the corpus to
official VRM samples and larger glTF extension assets.
[Architecture plan](plans/2026-11-26-fearless-architecture-reset-plan.md) · [Ecosystem plan](plans/2026-11-27-wave1-wave2-hardening-and-ecosystem-plan.md) · [Verification](testing/behavior-gates.md)

## Post-Reset Format & Ecosystem Priorities

| Priority | Deliverable | Role |
| --- | --- | --- |
| **P0** | glTF 2.0 / GLB, OBJ/MTL, PLY, STL | Core verified built-in baseline delivered through M0–M7 |
| **P1** | VRM 1.0 and 3MF | Avatar metadata, MToon, and 3MF package and production assemblies are implemented |
| **P1** | COLLADA | Bounded XML import with instancing, skinning, morphs, and animation |
| **P1** | FBX 7.x | Binary and ASCII asset import with geometry, transforms, and animation |
| **P1** | glTF compression | Pure Rust meshopt encoding and decoding, attribute quantization, and a configurable Draco decoder |
| **P2** | `baozi-eval` | Samples animation, skinning, morphs, and VRM node constraints and packs vertex and index streams for GPU use |
| **P2** | Asset conditioning | QEM simplification, opaque overdraw optimization, and first-use vertex layout |
| **P2** | Exporter and CLI | Native mesh writers, scene and dependency listings, semantic `diff`, and static pose baking |
| **P1** | OpenUSD | Bounded USDA, USDC, and USDZ with preview materials and sampled linear skinning |
| **P2** | BVH / PMX | Demand-driven motion-capture and avatar profiles |
