# Preserve canonical profile order through the closed geometry edit

Status: implementation, focused behavior checks, actual consumer qualification
and ordinary comparisons complete. The reference is
`e42d70c288c26d84e93b0c58a14891dfd5f64ecf`, the fully qualified geometry-directory
unit. This is common Scene-edit logic, independent of input format.

## Redundant responsibility

Fresh authoring accepts arbitrary origin and metadata owner order. It must sort
origins by owner and metadata descriptors by `(owner, key.start)`, then check
duplicates and owner-local lexical key order.

`ProfileStateRewrite::build_state` consumes those already canonical records from
the exact validated source. Its closed Selection program filters records and
remaps attribute owners through disjoint primitive blocks in their original
order. Successful Normal/Tangent replacement has at most one old field of the
replaced semantic; ambiguous replacements are already rejected. Surviving owners
therefore map strictly increasingly and injectively. Other owner variants and
metadata source-object indices keep their positions.

Shared metadata keeps the original second keys. Actual removal compacts keys and
payloads in source descriptor order, assigning increasing new key offsets without
changing key text. Both cases preserve canonical owner-local key order. Space
conversion already shares profile state directly and does not use this rewrite.

The two heapsorts at the end of the source-order loops establish no new fact.
Delete both calls and their unused import. Keep the fresh producer's sorting,
duplicate/lexical checks, real owner mapping, metadata compaction, output-layout
membership, retained admission and destination closure. Narrow the remaining
sort helper's visibility to its fresh producer and tests. There is no `is_sorted`
prepass, skip flag, proof inheritance or replacement framework.

The preparation action contract advances to
`typed-scene-preparation-actions/v26`; real consumer and normative labels migrate.
Removed sort actions receive no compatibility charges. The edit state builder
uses actual prepared actions rather than the fresh plan's sort-inclusive work
estimate, so no second estimate or mode is introduced.

The preceding [native observation](2026-11-14-preparation-residual-cpu.md) located
heap-sift self samples at12.47/11.35% of many-mesh preparation. Those warm sample
shares selected this concrete deletion; they were not used to predict a cold
elapsed-time saving.

## Ordinary matched result

Both treatments retain the ordinary public caller, original clocks, Rust1.95,
O3/ThinLTO/one-codegen-unit/System/unwind profile and Assimp6.0.6 controls.
Each lane retains20 fresh children after three excluded warmups. Two rounds
reverse the reference/candidate order. All original analytic and precision
checks pass. No build, test or sampler overlaps collection.

Candidate SHA-256 is
`940e25bfcd462f4095d2a77ea153fdaa9b05aaeffb100fbfa94bf3a566a56d0e`,
6137680bytes. The ordinary build verifies its611 runtime/consumer input hashes
before and after compilation.

| Lane | Reference us, R1/R2 | Candidate us, R1/R2 | Candidate's Assimp us, R1/R2 |
| --- | ---: | ---: | ---: |
| Named-mesh GLB256 Prepare | 339.2710 / 336.3955 | 258.8125 / 267.2080 | 44.0415 / 44.3755 |
| Named-mesh GLB256 Pipeline | 1629.0005 / 1645.6250 | 1541.8750 / 1580.9375 | 511.0830 / 540.9580 |
| Named-mesh GLB32 Prepare | 81.3750 / 83.7295 | 71.5415 / 71.4370 | 10.4790 / 10.5630 |
| OBJ1 Prepare | 42.8130 / 44.7705 | 41.3960 / 42.0420 | 4.7705 / 4.8755 |
| OBJ16384 Prepare | 585.5000 / 582.3750 | 594.2085 / 594.6665 | 547.2710 / 539.3125 |

Only GLB256 Prepare has a repeated separated improvement:23.715/20.567% lower.
Its reference IQRs are14.40625/15.19775us and candidate IQRs
15.022/15.1145us; the80.4585/69.1875us differences exceed both.
The other nominal changes do not separate the treatments' IQRs in both rounds.
Across four original OBJ Prepare/Pipeline lanes and four supplementary
named-mesh lanes there is one repeated gain and zero repeated regressions.
The original fourteen-case corpus is unchanged.

The [eight original-lane rows](2026-11-14-edited-profile-order-lanes.csv) and
[eight supplementary rows](2026-11-14-edited-profile-order-meshes-lanes.csv)
retain both medians, both dispersions and contemporaneous controls.
This proves a performance root cause in many-mesh editing: reapplying fresh
normalization to ordered internal transformations. It does not explain small
OBJ first-use cost or remove the remaining Assimp gap.

## Verification and limits

All1075 Core/Postprocess all-feature tests pass, with six existing skips, in
run `11599b10-59ae-47db-9f3d-3c2a428ba249`. Existing tests cover shifted attribute
owners, replaced origins, actual metadata removal/compaction, source-object
metadata, mixed Normal domains, tangent dependencies, physical release,
failure/cancellation preservation and fresh producer ordering. No new test or
runtime guard duplicates the order-preservation argument.

Strict affected all-target/all-feature Clippy and root formatting pass.
The first six-step verification exits0, including ordinary build and both
completed comparisons. Assets145/one skip, independent Scene9, fuzz-library16
and strict Rust1.100 affected-library checks pass in the separate four-step
consumer run, which also exits0. The previous unit's full
2902-test/package/110-path/RSS receipts retain their original source identity;
they are not new runs of this change.

Machine-local `edited-profile-order-first-verification.json`,
`edited-profile-order-ordinary-summary.json` and
`edited-profile-order-meshes-summary.json`, together with
`edited-profile-order-consumers-verification.json`, retain the commands, build/source
association and original observations. The closed-edit source audit is
`.git/baozi-review/format-depth-execution/edited-profile-order-audit.md`.
The next concrete dense-F32 normal-reader experiment is separate and has no
implementation or timing result here.
