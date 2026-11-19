# Refactor follow-up repairs

This execution uses the independently authored
[follow-up review](2026-11-19-library-refactor-follow-up.md) as read-only input.
The review draft is not modified or staged. The
[implementation plan](../plans/2026-11-19-refactor-follow-up-plan.md) records
ownership and acceptance. Face-domain normals and completed geometry allocation
adoption remain in place.

## Current execution evidence

The integrated Rust 1.95 all-feature workspace passes **3,045 tests**, with six
existing skips across 169 binaries, run
`d52434c0-388b-4852-8474-154f0814e47a`. Assets passes **156 / one skip**,
Renderer CPU/default tests **40 / 26 explicit-adapter skips**, Native **39** and
Scene **10**, including its independent format. The 23-PNG native filesystem
and memory controls execute. These are behavior results, not new elapsed-time
or whole-process memory observations.

The actual glTF-to-Assets Flat workflow with 4,095 point draws and one triangle
succeeds at its original **2,883,584-byte** postprocess allowance. It emits
4,096 draws, 12,288 vertices, one normal-bearing draw, no losses and one selected
geometry reconstruction. The maximum completed postprocess invocation peak is
**1,409,724 bytes**, with **114,724 work actions**. The independent review's
2,982,180-byte old-source peak is historical, not a newly executed paired result.
Operation capacity is distinct from process RSS.

| Meshes | Output vertices | PositionOnly work | FrozenWeight work |
| ---: | ---: | ---: | ---: |
| 16 | 48 | 272 | 384 |
| 32 | 96 | 544 | 768 |
| 64 | 192 | 1,088 | 1,536 |
| 128 | 384 | 2,176 | 3,072 |
| 256 | 768 | 4,352 | 6,144 |

Every case checks complete output and draw order. This is 17N / 24N for this
fixture; the review's old PositionOnly totals were `2N² + 15N`. These are work
actions, not wall-clock measurements. The final consuming-growth implementation
also passes the workspace, including the actual 1-MiB GLB Exact/Hint/unknown
length entries, tight-headroom stale hints, early EOF and fault cleanup.

The first full workspace run passes 3,042 and fails three: two new Scene fixtures
use morph identity 7 despite one target; the new glTF truncation assertion
expects `InvalidDocument` instead of actual `InvalidAccessor`. Only the invalid
fixtures/assertion are corrected before the subsequent passing runs.

Assets initially fails on an existing short-component accessor guard. Adding
explicit stride 4 makes it pass, but a published glTF 2.0.1 / official Validator
/ Assimp audit establishes that packed UBYTE VEC4 is legal without the field.
The initial claim that the fixture was invalid is withdrawn. The production
guard now checks complete element size, keeping four-byte vertex alignment.
Core/glTF subsequently passes **1,343 / four skips**, including new packed-field
controls, and Assets again passes 156 tests with implicit and explicit strides.

Native's common triangle helper initially requires authored indices for both
OBJ and STL. Existing STL facet-domain tests require unindexed TriangleList
geometry. The helper now asserts STL indices absent and OBJ `[0,1,2]`, retaining
exact positions/counts; four facade tests and the full 39-test suite pass with
no production change. Initial strict checks identify exact F32 fixture literals
and a new test helper's large public error return. Identical `from_bits` values
and a narrow documented test-helper lint expectation address those findings.
Fresh strict/docs/fuzz checks retain separate receipts and the failed attempts.

The final serial quality run verifies the same 1,079 source inputs before and
after each step. All 13 steps pass: workspace/Assets/Renderer/Native formatting,
Core/glTF and Assets nextest, strict all-target/all-feature workspace and three
consumer Clippy checks, **32 workspace doctests**, **16 fuzz-library tests**, and
all fuzz-bin compilation. The receipts use
`target/review/format-depth-execution/refactor-follow-up-final3-20261119-`.
The earlier lint failures remain recorded; this passing source is the starting
point for the separate Validator/Assimp differential follow-up.

No fresh integrated package, full110/RSS, GPU readback or wall-clock claim is
made before those runs execute. The original parent goal remains open. The
subsequent [glTF differential execution](2026-11-19-gltf-validator-assimp-differential.md)
records the actual optional-texture and camera-precision corrections, complete
31-case before/after observations, and remaining quaternion/capability limits.

## Development sequence and superseded focused checks

The first Import development check finds stale test-only graph lookup calls and
private helper visibility after the new interfaces. The first focused test build
then finds that the direct geometry method fixed its source error type to
`Infallible`, preventing a mixed batch with a fallible numeric reader. No tests
execute in either failed attempt. The methods now infer the batch's error type
while returning a session-bound geometry attribute; no public raw storage result
or old alias remains.

The second focused nextest execution passes **9/9**, with 496 unrelated tests
filtered, run `da20f7ce-838a-452e-9136-b3c553722c80`. This covers the independent
producer's light limits, affordable/stale/growing streaming hints and early EOF,
negative-cache reuse under a tight node allowance, and actual geometry backing,
storage class, session ownership, cancellation and first-cause behavior. A later
bounded review finds two untested defects in that first optional-hint design:
a stale allocation can consume the headroom needed to compact it, and optional
allocation failure rejects a valid stream. These findings are accepted. Both
optional paths are removed in favor of consuming, fallible growth of the unique
snapshot allocation. The integrated suite above covers the final replacement,
including tight-headroom stale hints and allocation/qualification cleanup. The
earlier 9/9 result is not used to qualify that replacement.

The existing all-feature2995-test result and source-work paired measurements
predate these repairs. No fresh integrated package, full110/RSS, GPU readback or
wall-clock claim is made here. The original parent goal remains open.

## Responsibility changes under verification

- Core's constant-time Scene envelope enforces canonical light definitions for
  every producer. glTF keeps the selected-source early check.
- Acquisition grows one unique byte allocation, resizing its existing admitted
  capacity before fallible Vec growth and qualifying the result. It does not
  retain a second full replacement buffer. Failure consumes and drops the
  snapshot, while reusable cache/table mutations keep their original atomic
  replacement path. Hints neither trigger speculative allocation nor require
  EOF shrinkage. Source-byte admission and progress describe observed input;
  owned capacity does not claim to bound allocator internals or process RSS.
- Parser-owned completed fields move directly into session-bound authoring
  rows. Physical scratch attribution and checked adoption retain their original
  owner and final allocation.
- A cached failed dependency is an existing negative result, not another
  potential resource node. References remain individually authorized and
  observed. Resource registration uses a local ID on the actual acquired
  snapshot; remaining label comparisons consume bounded work and cancellation.
- Core consumes the actual edit selection and checks its reservation against
  the receiving operation. Postprocess keeps compact target IDs and payload rows
  only for changed primitives. Unique normal selection is per primitive.
- OBJ resolves stable material spellings and first actual uses; material search
  order and within-library redefinition are separate decisions. Final retained
  opacity bindings participate in the effective alpha mode.
- glTF retains nonnegative thresholds above one and joint-associated prefixes
  of inverse-bind accessors. Supported signed orthographic projection is carried
  in the existing intrinsic axes; unsupported projection range is distinguished
  from invalid source values.
- The application owns mesh draw membership and shares effective-skin selection
  with device planning. Skin matrices are blended before points; cubic rotation
  cancellation preserves a representable residual.
- Opaque IO no longer requires a numerical pre-open billing query. The host
  observes one actual call and retains open-attempt, authority, byte, cancellation
  and native resolver limits. This deliberately retires a cumulative ceiling on
  backend-priced worst-case internal work; historical totals are not directly
  comparable. The native 23-texture regression and per-call error/panic coverage
  are part of integrated verification.

A second bounded review finds an overrestriction in the new F32 conversion
check: a concave polygon's auxiliary fixed-fan triangle can reverse after
rounding while the complete authored face and a valid triangulation retain
orientation. The concrete five-corner fixture has positive source/output face
areas `1795/16384` and `1099`. The correction compares the complete polygon's
signed area vector, with compensated accumulation of signed contributions.
Triangle topologies still check their actual triangles. A real Scene conversion
regression checks retained polygon topology and the three valid source/output
triangle areas. These regressions pass the full workspace and subsequent
Core/glTF suite; the original review receipt remains unchanged.

Source-only workers authored regressions for these changes and returned their
exact write sets. Their results are implementation evidence, not executed tests.
Main owns authoritative compilation, budget/output checks and performance.
