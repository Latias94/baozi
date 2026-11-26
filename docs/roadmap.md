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
  can leverage proven pure-Rust, WASM-safe crates (`serde_json`, `quick-xml`, `zip`, `flate2`,
  `memchr`, `bytemuck`).
- **Composable, extensible `baozi-postprocess` pipeline** (`PostProcessPass`, `Pipeline`, presets,
  `UnifyAndJoinVertices`, MikkTSpace tangents, `earcut` triangulation, crease-angle smooth normals,
  `ConvertSpace` + `FlipUVs`, `LimitBoneWeights`, `PreTransformVertices`, `SplitLargeMeshes`,
  `OptimizeVertexCache`, `GenerateBounds`).
- **Security strictness separated from format tolerance**: bounds, checked arithmetic, cycle/depth
  limits, and zero-panic/zero-UB invariants are always enforced; real-world exporter quirks are
  degraded gracefully with structured `Diagnostic` warnings in default `Lenient` mode, with an
  opt-in `Strict` validation mode.

## Current Reset Milestones (M0–M7)

Detailed specifications, exact crate layouts, Rust signatures, and verification gates live in the
[Fearless Architecture Reset Plan](plans/2026-11-26-fearless-architecture-reset-plan.md):

| Milestone | Scope |
| --- | --- |
| **M0** | Governance & workspace hygiene (remove `baozi-xtask`, `baozi-test-support`, fake-registry scripts, `tools/consumers/scene`; move runtime bans to `deny.toml`; streamline CI) |
| **M1** | Delete `baozi-operation`; rebuild open owned `baozi-core` v2 (`< 6,000` prod LOC, zero `sha2`, zero `#[doc(hidden)]` backdoors) |
| **M2** | Merge `baozi-io` into `baozi-import` with `Read + Seek` and portable `FsAssetIo`; delete `candidates/baozi-native-io` (and 18.9k vendored `cap-*`) |
| **M3** | Rebuild composable `baozi-postprocess` (`PostProcessPass`, `Pipeline`, 12 production passes including `UnifyAndJoinVertices` and MikkTSpace) |
| **M4** | Rewrite `baozi-format-gltf` on `serde_json` (`RawValue`), expanding KHR PBR extension coverage and real-world compatibility |
| **M5** | Rebuild modular `baozi` facade with inlined feature-gated `stl`, `obj`, `ply` formats and clean examples |
| **M6** | Update `gltf-conformance`, `render-wgpu`, `assets`, and `fuzz/` (all 6 targets) to the v2 API |
| **M7** | Verify `cargo package --locked` across all publishable crates, re-benchmark against Assimp 6.0.6, and refresh user docs |

## Post-Reset Format & Ecosystem Priorities

| Priority | Deliverable | Role |
| --- | --- | --- |
| **P0** | glTF 2.0 / GLB, OBJ/MTL, PLY, STL | Core verified built-in baseline delivered through M0–M7 |
| **P1** | VRM 1.0 | Extension layer over `baozi-format-gltf` + `Toon` material |
| **P1** | 3MF & Collada | Pure-Rust `zip` + `quick-xml` importers using `AssetStream: Read + Seek` |
| **P1** | Binary FBX 7.x | Optional format crate (`baozi-format-fbx`) behind `FormatImporter` |
| **P1** | glTF Draco & Meshopt | Feature-gated compression decoders on `baozi-format-gltf` |
| **P2** | `baozi-eval` | Optional companion crate for detached animation/skinning/morph evaluation outputting GPU-ready joint matrices & morph weights |
| **P2** | GLB Exporter | Initial `baozi-export` trait + GLB sink |
| **P2** | BVH / PMX / USD | Demand-driven motion-capture, avatar, and composed-stage profiles |
