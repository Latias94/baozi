---
status: accepted
date: 2026-12-05
updated: 2026-12-07
authors:
  - Antigravity
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0006-public-api-versioning-and-crate-stability-policy.md
  - docs/adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md
  - docs/adr/0030-logical-mesh-primitive-and-attribute-domain.md
  - docs/adr/0034-supported-targets-and-portability.md
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
  - docs/adr/0050-ecosystem-extensibility-and-api-stability-contract.md
related:
  - docs/adr/0002-runtime-concurrency-observability.md
  - docs/adr/0005-testing-fuzzing-and-differential-oracle-strategy.md
---

# ADR 0052: Headless Procedural 3D Modeling Kernel

Baozi's existing crates import, inspect, postprocess, preview, and export 3D scenes, but lack a deterministic, pure-Rust procedural modeling and semantic assembly kernel that compiles structured geometry recipes directly into `baozi_core::Scene` without external GUI DCCs, C++ FFI, or async runtimes.

## Decision

Introduce a new publishable lockstep crate `baozi-model` positioned strictly upstream of `baozi` (depending on `baozi-core`, never on `baozi`, `baozi-import`, `baozi-export`, or `baozi-image-codec`) and expose it through three synchronized authoring surfaces sharing one canonical versioned operation graph (`Recipe` v1):

1. **Rust Core API (`crates/baozi-model`)**: single source of truth for the bounded op-graph (`Recipe` v1), arena half-edge polygonal kernel (`PolyMesh`), 2D sketch profiles (`Profile2D`), named coordinate sockets, semantic selectors, deterministic `baozi_core::Scene` lowering, and optional manifold CSG (`csg` feature).
2. **Canonical Declarative JSON Recipe IR (`baozi build`)**: stateless serialized `Recipe` v1 compiled by `baozi-cli` directly to game-ready assets with optional `--target`, `--lint`, `--render`, and `--dry-run`.
3. **Stateless Algebraic Python API (`bindings/baozi-python`, `baozi3d.model`)**: immutable value-returning wrappers constructing the exact same `Recipe` v1 graph so `to_recipe_json()` is lossless and budget limits apply before any geometry is allocated.

### Architecture Flow

```mermaid
flowchart LR
    Rust["Rust Builder API"] --> Recipe["Canonical Recipe v1 Op-Graph"]
    JSON["JSON Recipe (baozi build)"] --> Recipe
    Py["Python baozi3d.model"] --> Recipe
    Recipe --> Ledger["Shared ModelLedger (Pre-Allocation Budgets + Cycle Check)"]
    Ledger --> TrackA["Track A: PolyMesh (Arena Half-Edge, f64, Analytical UVs, Tags)"]
    Ledger --> Resolver["ExternalAssetResolver (Pinned AssetIo + ExternalRefPolicy)"]
    TrackA -->|Validated Leaf Import| TrackB["Track B: ManifoldSolid (MeshGL64 f64 + Leaf ProvenanceTable)"]
    TrackB -->|Validated Polygon Recovery| TrackA
    Resolver -->|ExternalSolid Extraction| TrackB
    Resolver -->|ExternalPart Assembly| Lower["Scene Lowering (Positions::F64 + Corner Normals/UVs)"]
    TrackA --> Lower
    TrackB --> Lower
    Lower --> Scene["baozi_core::Scene -> postprocess / eval / export"]
```

## Normative Contracts

### 1. Crate Graph, Feature Defaults, and Licensing

- `baozi-model` compiles with `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`, no `#[doc(hidden)]`, Rust `1.95` MSRV, and `docs.rs` `all-features = true`.
- `baozi-model` has `default = []`: its default build includes `PolyMesh`, `Profile2D` with `earcut` hole triangulation, analytical primitives and `ChamferedBox`, sockets, selectors, `Recipe` v1 JSON serialization, and `baozi_core::Scene` lowering with zero CSG dependencies.
- Optional feature `csg` enables `manifold-rust` (`default-features = false`, keeping `rayon` disabled so `deny.toml`'s rayon wrapper ban and `wasm32-unknown-unknown` portability remain intact) strictly behind an isolated `CsgEngine` backend adapter.
- `baozi` facade exposes `model = ["dep:baozi-model"]` (with `default-features = false`) and `model-csg = ["model", "baozi-model/csg"]`. `baozi-cli` enables `baozi/model-csg`. `baozi-wasm` does not enable `model` or `model-csg` by default.
- `deny.toml` scopes `BSL-1.0` exclusively to `clipper2-rust`. Any transitive crates.io dependency omitting a packaged license file is covered by checksum-pinned upstream notice verification in `scripts/bundle_cli_licenses.py`.
- Adding `baozi-model` to the lockstep train bumps all six Cargo workspaces and language bindings cleanly to `0.2.0` (`PUBLISH_ORDER` places `baozi-model` after `baozi-image-codec` and before `baozi` and `baozi-cli`). First crates.io publication of the new crate name requires owner bootstrap authorization outside the existing OIDC update workflow.

### 2. Dual-Track Recovery & Leaf Provenance Preservation

- **Track A (`PolyMesh`)**: Contiguous arena half-edge storage with `f64` vertex positions, per-corner UV0, and per-face `FaceMeta` (`material: MaterialSlotId`, `smoothing_group: u32`, interned `TagId`s, optional source-local `PlanarUvBasis`, and `UvScaleMode`). Closed manifold validation checks finite coordinates, positive face areas, exact opposite half-edge pairing, **single vertex umbrella per vertex** (rejecting pinch vertices), and positive enclosed volume.
- **2D Profiles (`Profile2D`)**: Explicit CCW outer loop and optional CW inner hole loops; verifies simplicity, hole containment, exact per-corner miter setback (`d_i + d_{i+1} < edge_len * (1 - eps)`), and `earcut` triangulation area and boundary edge coverage with real hole offsets.
- **General Topology-Safe 3D Edge Bevel Contract (M8 Amendment, 2026-12-07)**: `baozi-model` provides analytical 2D profile fillet/chamfer, analytical `ChamferedBox`, verified convex-cap extruded bevels, and general topology-safe 3D edge bevel (`make_bevel_edges`) across closed embedded `PolyMesh` inputs accepted by `PolyMesh::validate_surface_mesh` (including non-convex solids, genus >= 1, multi-component assemblies, nested cavities, and triangulated `ExternalSolid` imports). Selected edges require `1° < |signed_dihedral_deg| < 179°` (both convex material removal and concave material addition, plus mixed saddle corners) with `1 <= segments <= 64` (flat chamfer for `segments == 1` preserving M2 convex geometry and absolute UVs; uniform-angle tangent circular arc fillets for `segments >= 2` with continuous attached metric arc-length UVs, isolated smoothing groups, and preserved/sharp miter `hard_edges`). Coplanar support coalescing uses a fixed seed reference plane and affine UV verification without dissolving protected `construction_edges`, `hard_edges`, or UV seams. Offset collisions, face inversions, and continuous `t ∈ [0, 1]` tunneling (verified via exact `orient3` simplex contact over swept wedges/cones and simultaneous-time moving pairs) plus final exact `PolyMesh::validate_surface_mesh_with_scratch` fail deterministically with `InvalidRecipe` rather than clamping or collapsing topology.
- **Track B (`ManifoldSolid` + `ProvenanceTable`)** imports validated closed polygon meshes through `MeshGL64` with `f64` positions and checked `u32` indices and source triangle IDs. Import fails explicitly if backend cleanup removes any distinct attributed face or protected feature edge.
  - **Leaf provenance.** Each import allocates a leaf `OriginalId`. Nested CSG merges leaf provenance tables and retains source identity through Boolean evaluation and placement. Export validates each nonempty run and source triangle relation, uses backend winding for reflections and subtraction, and applies the external placement once.
  - **Corner attributes.** Attached UVs copy surviving source corners and use a consistent interpolation parameter on split source edges. Face interiors use source-triangle interpolation. World-density planar UVs carry metric tangents separately from projection covectors so affine placement composes across shear and polygon recovery.
  - **Polygon recovery.** `ManifoldSolid::to_poly_mesh` is the boundary back to Track A for topology edits and semantic selectors. It recovers tags, materials and named origins and tracks hard edges, Boolean seams, construction edges, and internal triangulation diagonals independently. New non-flat intersections receive seam and hard marks. Recovery reclassifies diagonals against their incident logical faces, collapses micro-edges only after local topology, geometry and attribute checks, and validates rebuilt meshes before delivery. Coplanar triangles coalesce when their source face, metadata and UV mapping agree. Recovery retains triangulation where holes or protected edges require it.
  - **Re-entry.** A recovered polygon mesh carries materialized attributes, named origins, edge marks and logical face groups. Import after polygon editing starts a new backend leaf namespace. Named part origins survive the reset and continue to identify inherited faces and seams.
  - **Normal weighting.** `NormalWeighting::TriangleArea` is the default. `FaceWeighted` sums the surviving area of a logical source face across its islands, then uses squared relative face area within each connected smoothing fan. Both tracks retain the same face grouping. Uniform scale leaves the weights unchanged. Hard marks, smoothing groups and dihedral thresholds delimit each fan.
  - **Precision Guard**: Emit `Positions::F64` into `baozi_core::Scene`. Never delete thin post-CSG triangles in isolation (which opens holes in closed shells); validate `f32` quantization safety at export boundaries and return `ModelError::PrecisionCollapse` when a target precision collapses geometry or breaks manifold edge pairing.
- **Face detailing and shell.** Track A supports planar region `inset_faces` and `extrude_faces`, plus inward and outward `shell` on general non-convex polyhedra with optional openings. Openings use a fixed reference plane. Sharp offsets solve consistent incident planes exactly, while smooth approximations use a bounded quadratic error solve. Face detailing and shell share a continuous motion collision gate over the full edit trajectory before final closed-surface validation.

### 3. Selectors, Named Sockets, and Spatial Algebra

- `FaceSelector` evaluates logical `PolyMesh` faces and `EdgeSelector` evaluates selectable manifold edges. `from_part` matches inherited named face origins. `boolean_seam` selects marked intersections and `on_seam` matches the named origins on opposite sides of a marked intersection. Construction edges and internal triangulation diagonals stay outside the edge selection domain. Directional face and edge selectors, top and bottom rim selectors, and explicit one- or two-sided face-tag predicates compose with cardinality assertions.
- Declarative `align` places a source against a target's bounds via independently selected min, center, or max anchors and metric offsets. At least one axis is required. Axes omitted by the author retain their existing placement.
- Every `Socket` defines a local-space metric frame `(origin, up, forward)` with finite, non-zero, non-collinear axes orthonormalized via Gram-Schmidt, unique names per definition, explicit built-in bounding anchors (`BottomCenter`, `TopCenter`, `Center`, `MinX`..`MaxZ`), deterministic reflection chirality, and explicit errors on missing names. AABB overlap diagnostics are explicitly labeled coarse bounds checks.

### 4. Resource Budgets, Cancellation, External Assets, and `baozi build` Safety

- **Shared `ModelLedger`**: Created before parsing a `Recipe` and charged via checked arithmetic for recipe bytes, node/profile/segment/depth limits, DAG cycle detection, expanded instances, vertices, triangles, CSG operations, provenance tables, and estimated memory bytes. Reusable definitions share immutable payloads while every instantiation or recomputation is billed.
- **Cooperative Cancellation**: CSG calls invoke `manifold-rust`'s token-aware engine API, always check `Manifold::status()`, and distinguish `ValidEmpty`, `InvalidInput`/`NotManifold`, `Cancelled`, and `DeadlineExceeded`. In-process execution guarantees accounted bounds and cooperative cancellation at backend checkpoints; hard preemptive timeouts or hard OS RSS limits for untrusted inputs require an out-of-process worker.
- **Canonical Digest vs. Build Key**: Canonical Recipe JSON fixes `schema_version = 1`, sorted keys, explicit defaults, finite floats (`-0.0` normalized to `0.0`), and semantic operand/instance order for `recipe_digest`. A compiled artifact cache `build_key` separately incorporates authorized recursive external dependency content digests, kernel version, and effective engine/target options.
- **External Asset Isolation**: `baozi-model` defines a typed `ExternalAssetResolver` trait accepting logical asset references, declaring asset identity, and the active ledger. `ExternalPart` preserves full assembly hierarchy and open shells; `ExternalSolid` normalizes `SceneSpace` to `+Y`-up meters, applies placement transforms with reflection winding correction, welds geometric vertices across material subsets, remaps materials, and reports node/primitive errors on open or singular geometry. `baozi-cli` pins a single asset root when opening a recipe and routes the primary external asset and all nested buffers/textures hop-by-hop through the same `AssetIo` and `ExternalRefPolicy`, blocking root-escaping symlinks and traversal. `--asset-root` and `FsAssetIo` require a stable directory tree throughout the build. Memory, Python, and WASM hosts permit only caller-supplied asset maps.
- **Atomic Publish & Input Overwrite Protection**: `baozi build` enumerates the primary asset, all exporter companion files, and all expanded `--render` PNG paths before writing anything, rejecting any existing output leaf symlink, output-hits-input (recipe or resolved external asset/buffer/texture), or output-hits-output collision even when `--overwrite` is set. Compilation, target transforms, `--lint` thresholds, asset encoding, and optional PNG encoding complete before publication. Single-file outputs publish atomically via rename when replacing an existing file and via hard link (falling back to exclusive creation on volumes without hard-link support) when creating a new file. Multi-file formats publish sidecars before the primary file and restore backups on error. `--dry-run` executes bounded checks in memory with zero filesystem writes; `--json` emits exactly one JSON object on stdout.

### 5. Preview and Spatial Diagnostics

- `PreviewMode::PartId` assigns distinct display colors to occurrence labels after disambiguation. The legend maps visible colors to part occurrences. Part IDs and metric HUD dimensions share wide evaluated positions for projection and measurement.
- Optional bilateral screen-space ambient occlusion uses metric sampling radii and clips taps to their viewport. It is available for shaded and clay previews. The optional dimension HUD reports model extents in metric units.
- Session `spatial_summary` combines bounds and contact diagnostics computed from wide rest geometry. Floating contact tracking is independent of displayed contact-pair truncation. Budget-limited contact or mating analysis is reported as incomplete.

## Alternatives Considered

1. **Wrap Headless Blender (`bpy`) or OpenCascade (`OCCT`) via Subprocess / C++ FFI**:
   - Rejected because it violates Baozi's single-binary pure-Rust portability, introduces GPL/LGPL licensing friction, adds 400 MB+ external runtime dependencies, and breaks WASM and sandboxed CI execution. Headless Blender remains an optional offline escape hatch outside Baozi's core loop.
2. **Build a Pure-Triangle OpenSCAD-Style CSG Kernel Without a Polygonal Frontend**:
   - Rejected because immediate triangulation destroys clean quad loops, analytical 2D/3D bevels, logical face/edge selection, and clean author-level UVs before CSG ever runs.
3. **Eagerly Mutate Opaque `PolyMesh`/`ManifoldSolid` Objects in Rust/Python Without a Shared Op-Graph**:
   - Rejected because eager mutation cannot losslessly emit `to_recipe_json()`, cannot enforce `ModelBudget` before Python/Rust geometry allocation, and risks subtle evaluation drift between Rust, CLI JSON, and Python.

## Risks and Mitigations

| Risk | Mitigation |
| --- | --- |
| Multi-level CSG loses leaf material/UV provenance or calls `as_original()` | Allocate leaf `OriginalId` once via `Manifold::reserve_ids`, merge `ProvenanceTable` across ops, test 5-level nested CSG with GLB readback assertions. |
| Curved UV seams tear or mirrored cutters invert normals/UVs | Key source triangles by `face_id` for local-space barycentric UV interpolation, inverse-transform via run matrix, never double-flip backend reflection winding, test cylinder/sphere seams and mirrored cutters. |
| Recipe Kitbash escapes directory root or overwrites source assets | Pin single `AssetIo` + `ExternalRefPolicy` root for all nested hops; pre-check all planned outputs against all inputs and sibling outputs before writing even under `--overwrite`. |
| Upstream `manifold-rust` transitive crate lacks packaged license text | Verify `cargo deny check`, `scripts/bundle_cli_licenses.py --target ... --check`, and `--binding python --check` against real resolved lockfiles. |
| Lockstep `0.2.0` misses excluded workspaces or CI shard counts | Update all 6 Cargo workspaces, language manifests, `PUBLISH_ORDER`, `registry-state.toml`, `tools/ci/src/matrix.rs`, and run `scripts/check_hygiene.py` plus packaged consumer checks. |

## Permanent Non-Goals

- Interactive GUI viewport, mouse picking, or undo history.
- General-purpose analytic NURBS / STEP CAD tolerance modeling.
- Arbitrary topology-mutating 3D edge bevel on general concave or N-gon meshes in Slice 1.
- Organic sculpting, voxel retopology, cloth/fluid simulation, or character skin-weight painting.

## Success Criteria

- `cargo nextest run`, `cargo +1.95.0 check`, `cargo clippy --all-targets -- -D warnings`, `cargo deny check`, `python3 scripts/check_hygiene.py`, and `scripts/bundle_cli_licenses.py --check` all pass with zero warnings.
- Exported GLB readback tests prove exact cavity material slots, curved/planar UV seam integrity, outward normal orientation, crisp hard edges at boolean seams, 5-level nested CSG provenance survival, mirrored cutter accuracy, watertight closed-manifold edge pairing, budget pre-allocation rejection, precision-collapse rejection, symlink/path-traversal rejection, and input-overwrite protection.
- `bindings/baozi-wasm` default `wasm32-unknown-unknown` normal dependency tree remains free of `baozi-model`, `manifold-rust`, and `baozi-image-codec`.
- End-to-end `baozi build` + `baozi lint --fail-on warning` + `baozi render --layout quad --mode clay,normals,wireframe` passes visual inspection on multi-part hard-surface assemblies.

## Amendment History

### 2026-12-07: General topology-safe 3D edge bevel with continuous swept-volume collision (M8)

- Affected: `Normative Contracts / 2. Dual-Track One-Way Lowering & Leaf Provenance Preservation` (`Bounded Safe Bevel Contract` -> `General Topology-Safe 3D Edge Bevel Contract`).
- Previous: Slice 1 limited `bevel_edges` to single-segment (`segments == 1`) convex edges on a single closed convex planar polyhedron via global half-space clipping, deferring general non-convex / concave / multi-segment 3D edge bevel until global offset-collision detection was implemented.
- New: Replaced global half-space clipping with local half-edge bevel surgery (`crates/baozi-model/src/ops/bevel_edges/`), supporting convex, concave, and saddle edges (`1° < |signed_dihedral_deg| < 179°`), `1..=64` segments (exact flat chamfer parity on convex `k == 1`; uniform-angle tangent circular arc fillets with ring-contraction corner grids, local offset-plane exact-sphere fast path, and pre-billed deterministic sparse positive-weight CG Laplacian interiors for `k >= 2`), fixed-plane coplanar support coalescing with affine UV and protected-seam preservation, exact `orient3` continuous swept-volume collision rejection (`t ∈ [0, 1]`, paired island-free dual-shell pass vs triple-shell tunneling rejection), `shell` hard-edge preservation, and `.bzi 1` positional/pipe sugar (`bevel_edges(selector, width[, segments])`) with zero `Recipe` v1 JSON schema break and locked `4,416`-byte MCP `tools/list` frame.
- Impact: Expands Track A `PolyMesh` modeling capabilities without changing the Track A -> Track B one-way lowering boundary, default `baozi-model` / `@baozi3d/wasm` dependency isolation, or M2 convex single-segment geometry, UV, and `ModelLedger` pre-allocation contracts.
- Review: Approved on 2026-12-07 by `Latias94` (repository maintainer, M8 milestone authorization); cross-audited via `arch-design-gate` plan review and dual Codex `astra` code audits (`0` P0, all `9` P1 and `12` P2 resolved), verified with `baozi-model` 483/483 tests, full workspace `nextest`, `cargo test -p ci` (18/18), Rust `1.95.0` and default Clippy `-D warnings`, `scripts/check_hygiene.py`, `scripts/tests` (216 tests), Python `baozi3d` (89 model/BZI tests), WASM default + `session`/`preview` flavors (80 tests, 1 `.wasm` tarball), 3-runtime `m8_bevel_l_bracket.bzi` parity (`0` RGBA pixel diff, `IoU = 1.000`), and visual inspection of 12 quad-view renders.
- Rationale: Satisfies the global offset-collision precondition recorded in Slice 1 while preserving strict fail-closed manifoldness, pre-allocation budgets, and cooperative cancellation.

### 2026-12-07 — Polygon recovery, hard-surface detailing, and spatial diagnostics (M9)

- Added validated Track B to Track A recovery and an explicit backend provenance reset when edited polygons re-enter CSG. Boolean results continue into provenance-based face and seam selection, face detailing, shell, and general bevel.
- Added declarative axis alignment, scale-invariant face-weighted normals, and PartId, SSAO, metric dimensions, and spatial contact diagnostics across the supported authoring and preview surfaces.

### 2026-12-07 — Curves, UV atlases, surface baking, and inspection previews (M10)

- Added analytical 3D `Arc`, `CubicBezier`, and `CatmullRom` paths and variable-scale `sweep` with `profile_scale_curve` knots.
- Added deterministic pure-Rust `auto_uv` with mandatory material seams and topologically injective charts, plus seamless periodic `PerlinFbm`, `Worley`, and `DiamondKnurl` noise.
- Added CPU `BakeSurfaceMaps` with edge wear, BVH cavity AO, micro-roughness, conservative sliver rasterization, and mip-safe Voronoi dilation. `ProjectDecal` composites 2D patterns via planar and cylindrical projectors.
- VLM Preview Pass 2 added Studio Softbox IBL, the `Orbit` camera labeled `ORBIT(AZ,EL)`, `focus_part` with neutral-gray ghost context and HDR-preserving compositing, and a world-space `clip_plane`.
- Added reusable `.bzi 1` recipes `std_fasteners`, `std_spur_gear`, and `reverse_hybrid_camera_body`.

### 2026-12-07 — SimReady physics, convex collision proxies, kinematic sweep lint, and multi-target robotics export (M11)

- `baozi_core::physics` defines the canonical `PhysicsMaterial`, `RigidBodyPhysics`, `KinematicJoint`, `CollisionRole`, and `GeometryRoleFilter`. Mass properties use `f64` center of mass and symmetric inertia tensors in the link frame. `ConvertSpace` applies the exact signed basis and unit conversion to COM, tensors (including squared length scaling), and joint axes (axial vectors for rotation, polar vectors for translation).
- Closed solids integrate exact tetrahedral mass moments about a local origin, then combine COM-relative inertia with the parallel-axis theorem. Conservative 3D Quickhull collision proxies and budgeted `ConvexDecomposition` produce convex pieces within the modeling ledger. `.bzi 1` supports SimReady materials, `rigid_body`, `collision_proxy`, and articulated `joint` declarations, lowering angular quantities from degrees to radians and resolving visual geometry, collision geometry, mass properties, and motion into a single local link frame.
- `CollisionRole` selects visual occurrences for previews and glTF/GLB, including compaction of their reachable appearance and skin resources, so adding collision-only proxies leaves visual glTF and GLB bytes identical. `evaluate_joint_pose` composes articulated link motion through the hierarchy. `analyze_kinematic_sweep` reports `SweepCoverage::Sampled`, retains sampled intersections, and identifies incomplete sweeps when limits, geometry coverage, or budgets prevent a clearance conclusion. Robotics import records explicitly omitted collision geometry for that audit.
- The native OpenUSD exporter writes `UsdPhysics` across USDA, USDC, and aligned USDZ, using deterministic Jacobi inertia diagonalization, canonical principal-axis quaternions, `!resetXformStack!` and world transforms for nested rigid bodies, and joint frames resolved to physical bodies or world. Native regression tests run Pixar `usdchecker` and `usdcat` when available.
- `UrdfExporter` and `MjcfExporter` live in `baozi-export`, preserving the 24-crate lockstep publish order, with link-local STL sidecars and explicit diagnostics for unrepresentable motion and dynamics. The typed `UrdfImporter` and `MjcfImporter` remain in the importer-only `baozi-format-robotics` crate (depending only on `baozi-core` and `baozi-import`), supporting mass-property and joint-frame round-trips in SI units. Browser Workbench retains URDF and MJCF sample imports. The MCP `tools/list` raw frame remains locked at 4,416 bytes with SHA-256 `00ca7c1c28e9b0b0e1cb9c5397c6fcf6641767bbe13d51af712fb708170e265b`.
