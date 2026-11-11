# Checked appearance writes and actual binding ownership

This implements the appearance domain of S3 in the
[ordinary Scene session plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md).
The preceding measured runtime is checked profile, `86fbf25`; Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Implementation verification and this domain's two-round
ordinary comparison are complete. Complete S3, S5 and final 110-path/RSS acceptance remain
open.

One `AppearanceConstruction` binds its immutable input and original resource snapshot table.
Measurement reads descriptor lengths, resolved byte lengths and present factor groups; it does
not build a directory of resolved image slices or validate unchanged scalar/text payloads in
advance. The same construction writes the two existing row/payload owners. Local image limits,
material and binding semantics, every present factor group and names qualify at actual writes.
Image bytes, native closed values, source identities, roles and complete-content digests retain
their existing meaning. Missing snapshots and present-empty snapshots remain distinct.

Final relations visit actual texture targets, material binding ranges and each owned binding,
then check complete tail coverage. They retain original row and material-local coordinates,
including duplicate/combined role conflicts. Relation work is `textures + materials + bindings + 1`;
it does not revisit images, samplers, strings, numeric pools or private generated layout. Local
checks and real payload copying remain bounded actions on the original operation. The preparation
action contract advances to `typed-scene-preparation-actions/v12`.

Ordinary construction retains actual appearance before geometry, then constructs profile against
all real non-profile tables. Central appearance counts, full validation work and count-equality
proof plumbing are removed. Relation rejection follows the real Validate event, preserves typed
detail and `DraftBuilt`, and releases the two unpublished owners without a generation. Local write
failure cannot claim complete tables. Selected and Space use the same relation implementation;
Space retains numeric qualification and exact source/result correspondence, including unchanged
bits and independent row/payload sharing.

The old validated batch/image wrapper, resolved-slice Vec/reservation, independent fresh
plan/input pairing, full central appearance validator and its post-writer corruption backdoor
are deleted together. Unique arbitrary-input, resource, numeric, role, budget, cancellation and
physical-lifetime obligations move to actual construction/writer/relation seams. No compatibility
validator, skip mode, parser-identity exemption or second budget/account backend is introduced.

## Verification

Core/Import all-target/all-feature compilation passes on Rust 1.95.0. Two newly unused test-only
helpers, a private lane-count corruption hook and the old traversal counter, are removed. The first
affected Core/Import/Postprocess run passes 1,507 of 1,509 tests, with six existing skips
(`957ee5df-179c-4118-b982-de545553f1a7`). Its two failures are test assumptions:

- A new Selected sharing test supplies empty geometry and no selected targets, which correctly
  cannot issue a changed profile. Its fixture now contains a real triangle, a selected normal
  addition, complete owner provenance and capacity for the actual mapping row. Two integration
  retries correct the triangle variant spelling and missing mapping capacity; production code is
  unchanged by those fixture corrections.
- A partial-budget test assumes the denied admission contains at most two actions. The changed
  real execution reaches a three-action admission: attempted 54, consumed 51, limit 51. The test
  now checks a positive denied request, consumed work within the limit, attempted work over it,
  an insufficient remaining allowance, Ledger classification, zero publication and final release.
  It no longer freezes the deleted internal schedule's request size.

Both focused regressions pass (`9c9c74ac-161f-4f92-bff0-9b21eff3f39c`). The full all-feature
workspace passes **3,714 tests with six existing skips**
(`4b9fb54f-e128-4199-8594-c315a42b96e3`). All 78 workspace doctests pass. Strict Clippy reports seven `result_large_err` lints in the real
physical harness and its two tests, all retaining the bounded 144-byte original rejection inline.
Three function-scoped, documented test-only exceptions preserve that evidence without a new
allocation; production behavior is unchanged. The strict workspace retry passes, as do Assets
(142 tests, one existing skip) and Scene (nine tests including the independent format). All fuzz binaries compile and fmt passes. The complete workspace/doc suite is not repeated solely
for those test-only lint attributes. The receipt is
`target/review/format-depth-execution/appearance-final-verification-1.json`.

One bounded source-only audit traces the original snapshots, complete local values, actual
relations, partial-owner attempted/consumed prefixes, late typed failures and Space correspondence.
It records zero additional confirmed reachable defects at its 23-path runtime sample. The report is
`.git/baozi-review/format-depth-execution/appearance-source-review.md`; it is not an executed test
or performance result. All implementation and review agents are closed.

## Ordinary performance comparison

The ordinary comparison uses two alternating rounds of all 55 maintained memory endpoints against
checked profile, in reference/candidate then candidate/reference order. Corpus, endpoint behavior,
semantic/precision checks, absolute build path and Assimp f32/f64 identities remain identical.
Each endpoint/engine retains twenty fresh children after three warmups. Rust 1.95.0, release
opt-level 3, thin LTO, one codegen unit, System allocation and unwind are unchanged; builds, tests
and collection run serially.

The result is **zero repeated gains and zero repeated regressions**, with **20/55 endpoints above
3x Assimp in each round**. A repeated change requires the same direction and a median difference
exceeding both Baozi binaries' IQRs in both rounds. Nominal differences and threshold crossings do
not meet that criterion. Representative medians are microseconds:

| Memory endpoint | Checked profile -> checked appearance, round 1 | Round 2 |
| --- | ---: | ---: |
| One-facet STL import | 136.708 -> 130.333 | 130.375 -> 129.646 |
| One-face OBJ preparation | 129.542 -> 123.375 | 124.250 -> 120.959 |
| One-face OBJ extraction | 2.937 -> 3.021 | 2.708 -> 2.938 |
| OBJ repeated 16,384 import | 3,612.146 -> 3,637.000 | 3,678.104 -> 3,623.104 |
| Shared GLB32 import | 526.812 -> 538.480 | 532.021 -> 530.229 |

The first two nominal decreases do not qualify as repeated gains; the extraction increase also
does not qualify as a repeated regression. The last two rows change direction between rounds.
STL import remains 8.38x/8.61x Assimp, one-face OBJ preparation 21.53x/22.08x, one-face OBJ
extraction 4.03x/3.71x and GLB32 import 3.52x/3.35x. Code deletion alone does not close the
performance goal.

All retained children and input/semantic/precision checks pass. The
[55-row export](2026-11-12-checked-appearance-memory-lanes.csv) records medians, IQRs and both
Assimp ratios. Machine-local artifacts under `target/review/format-depth-execution/` are
`appearance-checked-build-manifest.json`, `appearance-checked-source-inputs.json`,
`appearance-checked-ordinary-summary.json` and the four `appearance-checked-memory-*/report.json`
files. Binary SHA-256 is `19889aacd1d476f5f72899dbf469d9e29bf109b3b62205d0a567c40077f66137`;
all 1,675 captured source inputs match the main tree. The builder restores only the isolated
comparison source's original 1,666 inputs, never the working tree. The remaining deformation and
node/spatial domains, direct finite edit completion, final two complete 110-path rounds and five
same-method Darwin whole-process RSS comparisons remain open.
