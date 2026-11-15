# A single normal edit reconstructs unrelated primitive descriptions

A public single-target normal operation does work proportional to unrelated Scene primitives.
On seven fixed workloads, its actual attempted/completed work is `10 * N + 30` and its
invocation-owned storage peak is `440 * N + 972` bytes. Only one three-vertex Normal field
is generated. Editing the final primitive has the same counters and storage as editing the
first, so suffix identity renumbering alone cannot explain this work.

This is a demonstrated shared representation problem, not a format-specific OBJ parser cost.
Import is outside the measured operation. The existing flat GeometryFields writer visits and
rewrites unrelated primitive/attribute descriptions, while sharing their numerical payloads.
It is a different issue from the already removed immutable Scene fork and shared domain headers.

The result does not explain all small-model first use or qualify a new runtime improvement.
Production remains `d7f2322` at documentation HEAD `a86d3d6`; all 880 qualified inputs match.
The [original complete comparison](2026-11-15-resource-writer-closure.md) and its four repeated
small timing breaches remain current.

## Complete public operations and independent checks

Generate seven OBJ sources: one primitive; or 32, 512 and 8,192 primitives, with the missing
Normal belonging to either the first or final primitive. Every primitive is the same triangle.
All other primitives have authored unit-Z normals. The N=1 first/final case is deduplicated.

Baozi invokes public `generate_normals` with that one PrimitiveId, default smooth-normal options
and Tangent preservation. Assimp imports with flags zero, then calls public
`ApplyPostProcessing(aiProcess_GenSmoothNormals)`. Before timing, require the imported mesh
count, order and exactly one missing Normal at the declared target. Thus Assimp's public
whole-Scene dispatcher has the same one-field effect, although it still checks its meshes.
No internal Assimp process or selective mutation bypass is used.

Each engine runs three fresh children per case, eight new complete imports/Scenes/operations
per child: **42 children and 336 complete operations**. All pass. Input reading, importer/plan
setup, import, checks and destruction are outside the postprocess clock. First invocation is
kept separate; subsequent results first take a median of seven new calls within each child,
then the median of the three child medians. No Scene or completed output is reused.

After every operation, verify all actual triangles and every output normal. All position
allocations and all previously authored Normal allocations retain their addresses and values.
Baozi also checks changed disposition, original input target, new report/Scene generation match
and stale import-evidence match. This verifies the full resulting Scene rather than timing an
unobserved inner loop. No production source, ledger, allocator or profiler is instrumented.

Use Rust 1.95/O3/ThinLTO/CGU1/System/unwind and the pinned Assimp 6.0.6 F32 library. Both callers
build without warnings. The Cargo external entries remain a subset of the existing Assets
lockfile. Assimp's runtime version and unchanged static-library hash are checked. All builds
and collection run serially; the bounded read-only contract agent is closed before collection.

Diagnostic executable SHA-256 identities are Baozi
`ea3fe6b75e6f2e83bc8764129e2ea707023c1885e3225a0f0f6d96e92292b645`, 5,429,536 B,
and Assimp `3370af3bddbcc3ab16512283ed33565ee845d1de696810da6ddfee89d3945395`, 1,467,592 B.
Their private caller/source paths differ from ordinary qualification. These observations
are explicitly diagnostic and do not replace an original 110-path result or establish a
candidate speedup. No observation is discarded: N=1 Baozi first calls are
232.042 / 36.959 / 43.583 us, which illustrates the small first-call dispersion.

## Observed scale

Microseconds; first-call medians and subsequent complete-call medians are separate.
The [42-row export](2026-11-15-single-target-geometry-scale.csv) retains all eight timings
per child and the actual Baozi resource counters.

| Scene primitives / edited position | Baozi first | Assimp first | Baozi subsequent | Assimp subsequent | Baozi completed actions | Baozi peak bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 / first | 43.583 | 5.125 | 3.708 | 0.375 | 40 | 1,412 |
| 32 / first | 36.833 | 4.208 | 8.333 | 0.667 | 350 | 15,052 |
| 32 / last | 45.875 | 4.542 | 8.292 | 0.458 | 350 | 15,052 |
| 512 / first | 112.625 | 5.667 | 75.166 | 1.416 | 5,150 | 226,252 |
| 512 / last | 110.792 | 6.250 | 78.083 | 1.458 | 5,150 | 226,252 |
| 8,192 / first | 1,503.042 | 31.875 | 1,265.167 | 28.584 | 81,950 | 3,605,452 |
| 8,192 / last | 1,457.458 | 31.291 | 1,273.917 | 25.917 | 81,950 | 3,605,452 |

The staging-scratch high-water mark is 764 B in every Baozi case and call. The growing
invocation peak includes actual newly owned output descriptions, not just scratch.
It is neither whole-process RSS nor the already imported Scene's total allocation.
The empirical formulas apply to these fixed one-triangle/attribute-count fixtures, not to
arbitrary Scenes. They are actual successful operation counters, not a proposed new work unit.

## Actual owner and interface causes

`GeometryFields` owns a Scene-wide `PrimitiveTable` and flat `Vec<StoredAttribute>`
(`crates/baozi-core/src/canonical_scene/store/typed_storage.rs`). A primitive stores a range
into that vector. `GeometrySelectionPlan::plan_output` and Selected `Writer::build` traverse
all primitives and attributes; the latter retains new descriptions for the entire fields owner.
The public preparation report also records all source primitives as reconstructed.

Most readers already ask a primitive for its semantic/domain field. The global-number
dependencies are specific: ProfileOwner/SceneProfileOwner attribute descriptors, generated-field
report indices, metadata remapping and semantic snapshot encoding. A bounded four-owner review
finds no source identity or correspondence obligation that requires renumbering unrelated
primitive attributes. Direct source origins already live on the actual attribute descriptor.

Assimp's relevant precedent is ordinary mesh-owned attribute arrays, including `aiMesh::mNormals`
in `include/assimp/mesh.h` and installation by
`code/PostProcessing/GenVertexNormalsProcess.cpp`. Its whole-Scene dispatch is not constant
time, as these results also show, but it does not rebuild every mesh's attribute descriptions.
Borrow that ownership principle while retaining Baozi's actual precision, metadata, sources,
failure-preserving edits, budgets and cancellation.

The [primitive-local ownership plan](../plans/2026-11-15-primitive-local-attributes-plan.md)
now defines the implementation question. Do not silently reinterpret a Scene-wide index as
local, rebuild a persistent overlay, move unbounded mutation after terminal completion, or
preserve global numbers solely for unreleased compatibility. No production redesign is
implemented or performance-qualified by this diagnostic.

Machine-local `single-target-scale-20261115-*` retains both public callers, exact build/source
identities, seven source hashes, raw child output and the complete receipt. The static contract
review is `.git/baozi-review/format-depth-execution/primitive-local-attribute-contract.md`.
