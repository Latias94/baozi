# `baozi-model`

Headless pure-Rust procedural 3D modeling kernel, `.bzi 1` compiler, and canonical `Recipe` v1
evaluator for Baozi scenes (`#![forbid(unsafe_code)]`).

`baozi-model` compiles bounded, deterministic 3D geometry, stylized character rigs, surface
materials, and SimReady physics graphs directly into `baozi_core::Scene`:

- **Declarative `.bzi 1` language & JSON Recipe v1:** 4D dimensional type checking (`length`,
  `mass`, `time`, `angle`), multi-module `use` imports (`+Z`, `+Y`, or `agnostic`), reusable `fn`,
  `part`, and `assembly` definitions, compile-time `assert` checks, and built-in standard library
  modules (`std/fasteners`, `std/profiles`, `std/humanoid`).
- **Hard-surface & organic geometry:** 2D Clipper boolean/offset profiles (`Profile2D` /
  `ProfileSet2D`), half-edge `PolyMesh` solids, `extrude`, `revolve`, `loft`, `sweep`,
  `bevel_edges`, `shell`, `deform`, crease-aware Catmull-Clark/Loop `subdivide`, branching
  `skeleton_hull`, 3D Bernstein `lattice_deform`, shading normal projection `transfer_normals`,
  named sockets, provenance selectors (`from`, `on_seam`), and optional Manifold CSG.
- **Rigging, decals & PBR baking:** Unified single-skeleton multi-mesh skinning, sparse Laplacian
  `bone_heat` and bind-space `transfer` weights, live `external_part` avatar/morph/animation
  inheritance, procedural noise textures, CPU `bake_surface_maps` (cavity AO, edge wear,
  micro-roughness), and `project_decal` (`sketch`, `svg`, RGBA `image`, `text`, `badge`).
- **SimReady physics:** Exact tetrahedral mass/inertia integration, 4D unit-checked revolute and
  prismatic joints/actuators, mimic couplings, and conservative f32-safe convex hull /
  decomposition collision proxies.

## Feature Flags

- `default = []`: Pure-Rust polygonal and organic modeling kernel, `.bzi 1` & JSON `Recipe` v1
  compiler, standard library modules, skinning, surface baking, decals, and physics authoring with
  zero CSG dependencies.
- `csg`: Enables exact/robust manifold boolean operations via `manifold-rust`
  (`default-features = false`, zero Rayon, `#![forbid(unsafe_code)]` in `baozi-model`) with
  `MeshGL64` (`f64`) leaf provenance preservation.

## License

Dual-licensed under either `MIT` or `Apache-2.0` at your option. See `LICENSE-MIT` and
`LICENSE-APACHE`.
