---
title: "Preserve authored quaternions and derive one effective rotation"
type: refactor
date: 2026-11-19
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 1a5d7b710c018a2cad97ce34c7e656841cdb43fa
---

# Authored and effective rotation

The [executed differential](../reviews/2026-11-19-gltf-validator-assimp-differential.md)
finds that unchanged SimpleSkin passes the pinned official Validator and loads
in Assimp 6.0.6, while Baozi rejects eight source keys. The existing source
audit additionally finds raw static TRS arithmetic and normalized temporary
animation evaluation. Change these responsibilities together; an importer-only
epsilon exception is incomplete.

## Decisions

- Keep existing F32 XYZW authored storage, names, signs, signed zeros,
  coordinate transport and snapshot bit encoding. No retained normalized copy,
  source mutation, fixture allowlist, policy tag or new validation framework.
- Core owns one authored admission predicate,
  `Quat::is_admissible_rotation()`, requiring finite, nonzero components. Any
  finite nonzero quaternion defines an effective unit orientation; its amplitude
  is preserved as source data. Format requirements belong to their adapters:
  glTF applies its pinned Validator length envelope `0.00769` before authoring,
  with JSON component bounds checked in the source F64 domain and length checked
  after F32 materialization, matching the official executable. Retire the old global
  strict predicate/constant, migrating all
  real callers in this unpublished v1 change. Do not keep compatibility aliases
  or a second unused admission policy for its tests.
- Core exposes `normalize_rotation_f64([f64; 4]) -> Option<[f64; 4]>` for the two
  real consumers: static TRS derivation and detached application evaluation.
  It accepts any finite nonzero temporary tuple, scales by its largest component
  before the norm, and preserves component signs. It does not apply authored
  admission to cubic interpolation results.
- `Mat4::from_trs` retains its documented unchecked math role. Nonzero finite
  rotations are interpreted through the effective unit rotation. Zero or
  nonfinite rotation yields nonfinite arithmetic output, without a panic or an
  identity fallback. Validated authored transforms cannot reach that invalid
  branch. F32 output cells still round once after F64 arithmetic.
- All Core static/base-pose derivation and all detached base/default/key
  rotation evaluation use the same effective interpretation. LINEAR normalizes
  temporary endpoints and result. CUBICSPLINE uses raw keys and raw derivatives
  with actual interval scaling, then normalizes only the evaluated result.
- Authored matrices remain matrices. No decomposition or source normalization
  is introduced. Existing hierarchy, precision, ownership, work, cancellation,
  first-cause and failed-edit contracts remain at their actual owners.

## Ownership and execution

Core owns math, exports, TRS admission, animation writer/edit re-admission,
base-pose math and their existing tests. Assets owns detached evaluation,
source-preservation manifest loops, unchanged SimpleSkin public workflow and
its fixture documentation. Main owns the facade export, glTF caller/test
migration, public contract documents, integration, serial Rust1.95 verification
and measurements. Source workers have disjoint write sets and cannot run Cargo,
fmt, benchmarks, GUI or nested agents.

## Required observations

1. Independently bracket glTF's source endpoints with adjacent F32 witnesses
   near `1 +/- 0.00769`, including negative signs. Core admits subnormal and
   large finite nonzero amplitudes, while glTF rejects these as non-unit source.
   Zero and nonfinite tuples remain Core errors. Signed-axis conversion preserves
   admission and exact transported component bits. Keep meaningful arithmetic
   tests without retaining the displaced strict-policy assertions.
2. For the same admitted tuple, static TRS, unanimated/default poses, exact/STEP
   keys and source-default extrapolation agree as effective rotations. Verify
   derived matrices/points against independent geometry; source arrays and
   snapshots remain unchanged. Keep raw authored matrices and scale behavior.
3. Preserve shortest-path LINEAR behavior, raw cubic derivatives, compensated
   tiny nonzero cubic residuals and the named exactly-zero result failure.
4. Import all five unchanged SimpleSkin files. Compare all 48 rotation
   component bits and actual joint/influence/inverse-bind data against original
   bytes. Destroy Scene/import/IO owners before detached evaluation. Source
   vertex 9 reaches `(-1,1.5,0)` at t=1 under effective normalized Z rotation;
   source vertex 4 reaches `(-0.25,0.75,0)`. Cover an interval interior and
   identity endpoints using analytic source-space expectations.
5. Exercise the converted public workflow with `NormalIntent::Preserve` and
   `FramePolicy::PositionOnly`. Keep the separate default implicit-flat-skinned
   normal-policy rejection; do not claim a new shaded-workflow capability.
6. Execute focused contracts, workspace nextest/docs/strict lint, relevant
   excluded consumers and the identical official differential after integration.
   Only main runs toolchains, serially in the existing target. No latency/RSS
   claim follows from source inspection or these behavior tests. The parent
   plan's original product and measured performance work remains open.

## Integration checkpoint

Core's 18-file and Assets' eight-file source slices are integrated with the facade,
glTF source rules and documents. All workers are closed. A first test compilation
finds a new temporary-array lifetime error, fixed by an actual local binding.
The second whole workspace passes 3,057/six skips and Assets 159/one skip,
including original SimpleSkin detached/converted evaluation. The 1,080-input
freeze stays unchanged during those commands. Both bounded reviews are read;
the one expectation-digest finding is closed by updating only current metadata
digests and verifying all 63 inventory entries. The repeated 36-input official
differential accepts 26/29 zero-error inputs and all eight unchanged official
assets. A later direction negative exposes the mistaken use of Vec4's tolerance
for Vec3; the format constant and adjacent-F32 tests are corrected to `0.00674`.
Final affected checks pass glTF 566, Assets 159/one skip, strict glTF Clippy and
formatting. The final 38-input differential rejects all nine invalid controls,
including the two newly discriminating directions. Only the three typed camera/
image capability limitations remain. All ten broad quality steps pass, including
32 doctests, strict workspace/Assets Clippy and independent consumers. Disk-full
and damaged-cache attempts are retained separately from the passing retry.
Current-source performance and package qualification belong to the parent plan.
