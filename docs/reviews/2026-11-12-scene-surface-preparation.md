# Prepare surfaces directly from the immutable Scene

`prepare_scene_triangles` now prepares an entire Scene in canonical order, with no caller-owned
ID vector, repeated handle lookup or sorting of that selection. It shares the existing effect
discovery, preparation, source-bound Core transaction, report and consuming finish with explicit
`prepare_triangles`. The explicit API retains its original caller-order lookup errors, duplicate
checks and unsupported point/line behavior.

The new Scene input preserves points and lines, including authored Normal/Tangent fields, while
preparing surfaces under the original policies. A mixed changed report includes every primitive's
final-generation target ID, including unchanged primitives. Empty and non-surface Scenes finish
unchanged after the same initial/final control and callback disposal. Their actual data work and
storage are zero, so zero work/storage budgets are valid. Mixed point/line prefixes still consume
bounded actions and observe cancellation; no filter can scan an arbitrary prefix in one action.

Core's append-only primitive table maintains the actual `PrimitiveTopologies` set at each row write.
`scene.topologies().contains(...)`, `.has_surfaces()` and `.is_empty()` need no traversal or allocation.
Empty primitives contribute their topology. Fresh, Selected and Space use the same insertion boundary;
Selected lowering reports the actual resulting list topology. Production exposes no mutable row or
unchecked Vec conversion. This is reader metadata, not an author-supplied proof or a count mirror.

The real assets application now uses the Scene API and supports mixed point/line/surface models.
Its normal policy removes the ID vector while retaining actual format/morph/skin/tangent rules and
typed causes. Its bound-skin HashSet still has a real fallible allocation. The comparator replaces
only its old gate with the actual topology set and calls the public Scene preparation inside the
original clocks. The 14 cases, fields, F32/F64 controls, output, IO and object lifetimes stay fixed.
Point-only standalone preparation remains Unsupported; point-only pipeline/extraction keeps its
previous preparation omission. No C++ source or comparison corpus is changed.

## Cleanup and verification

The implementation initially added marker steps for empty logical meshes. Source review established
that fresh geometry rejects `EmptyLogicalMesh` and both edits preserve those nonempty ranges.
The final two-file cleanup deletes those markers and their Option branches instead of carrying
extra checks/charges for an impossible valid Scene. Direct enumeration still yields each real
point, line or surface through one bounded next action.

Meaningful existing fixtures cover mixed F64 fields and all-target generation correspondence,
whole-Scene versus explicit-surface output, non-surface field preservation, immediate/final and
later cancellation, the first 256-action frontier and exact/one-short work budgets. Core assertions
cover fresh/empty geometry, Selected strip/fan lowering and Space topology preservation. The real
seven-mode assets fixture now goes through `process` before detached draw/deformation checks.
The original explicit-selection/error-order, ownership and physical-lifetime coverage remains.

Actual initial failures are retained: thirteen Core test Vec fixtures needed the new table
conversion; a new mixed fixture declared UV before Normal/Tangent and was rejected by real
AttributeOrder validation; its cancellation signal used the third rather than second poll;
two assets assertions omitted their additional source-to-target Space conversion. Fixes correct
those fixtures, choose the actual source +Z target for independent bit expectations, and retain
real validation/polling/atomicity assertions. No production check is weakened to obtain green.

Rust 1.95.0, normal parallelism, root target, serial commands:

- The integrated 1,103-input source passes 2,991 workspace tests with six existing manual skips,
  51 doctests, strict workspace/consumer Clippy and format, assets 142/one skip, Scene nine,
  fuzz 16/all binaries, and ten actual archives with independent-format execution.
- After the final private iterator simplification, all Postprocess 330/two skips and assets
  142/one skip pass again, along with strict Postprocess/assets Clippy and format.
- Final input hashing confirms exactly those two private files differ from the full integrated
  check's freeze. All 1,103 inputs match the final freeze before/after ordinary build and sampling.
- The independent source review finds zero confirmed reachable production errors. Its original
  snapshot predates marker deletion; the parent records that delta's source reasoning and actual
  checks separately, without rewriting the review receipt.

Machine-local receipts are `scene-selection-final-verification-1.json`,
`scene-selection-final-cleanup-verification.json`, `scene-selection-final-freeze-source.json` and
`.git/baozi-review/format-depth-execution/scene-selection-{source-review,findings-closure}.md`.
The earlier complete checks are explicitly prior to the final two-file cleanup; they are not
relabeled as identical-source full reruns.

## Ordinary performance

Reference is FixedEditRoles, SHA-256
`b72c6fc67d1b4db74abcb8db64dea241f6c7a476bed81e0fedfa34cadbb54390`. Candidate is
`scene-selection-baozi-probe`, SHA-256
`5e72c99e2e6e70e9a13f210d23921bfbb4d23755ee4fbe5a6741ad33779df8ff`.
Both use the same absolute isolated source path and release/ThinLTO/codegen-one/System/unwind
settings. The candidate binds actual source hashes based at `ed6aa8e`. The builder restores only
its original 1,666 isolated inputs and verifies them; it never restores the main tree.

Two affected campaigns cover all 55 existing memory endpoints. Each series uses 20 retained fresh
children after three excluded warmups. Reference precedes candidate in round one; round two reverses
the campaign order. Builds, tests and timing do not overlap. All semantic/precision checks and
statuses pass. The [110-row export](2026-11-12-scene-surface-preparation-memory-lanes.csv) retains
all medians, IQRs, Assimp ratios and deltas.

There are **ten repeated gains and zero repeated regressions**, requiring both round deltas to
exceed both endpoints' IQRs. All ten gains are unchanged preparation. These preparation endpoints
are now below 3x Assimp in both rounds. Representative preparation medians, microseconds:

| Case | Reference R1 / R2 | Candidate R1 / R2 | Candidate/Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| `obj-grid-2` | 1.812 / 1.792 | 0.729 / 0.771 | 1.458 / 1.542 |
| `obj-grid-128` | 2.250 / 2.292 | 0.855 / 0.854 | 0.027 / 0.027 |
| `gltf-shared-1` | 1.771 / 1.792 | 0.646 / 0.604 | 1.723 / 1.315 |
| `gltf-shared-32` | 2.062 / 2.479 | 0.834 / 0.646 | 0.801 / 0.738 |
| `stl-repeated-1` | 1.646 / 1.354 | 0.625 / 0.417 | 1.580 / 1.428 |
| `ply-f64-neighbors` | 1.542 / 1.480 | 0.479 / 0.541 | 1.279 / 1.444 |

Candidate breaches across all affected endpoints remain **14/55 and 15/55**. Actual normal-generating
OBJ preparation, import and extraction still need work. No new full 110-path or RSS result is claimed;
the latest complete source qualification remains FixedEditRoles' separate 33/34 timing breaches,
32 repeated and five passing RSS cases. The absolute goal stays open.

The next separately scoped responsibility cut removes open numerical schema, transferable work
layouts and numerical phase-byte attribution from the same owner. Actual aggregate/dimension
limits, pending work, physical lifetime, typed causes and session/progress evidence survive. Smaller
source or metadata will require its own ordinary measurement; this feature's ten gains do not
qualify that future code.
