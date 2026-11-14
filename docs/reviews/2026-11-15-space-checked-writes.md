# Let actual checked Space writes own the conversion result

Space conversion previously performed a complete source preflight, wrote its
actual output, recomputed the same conversion over all six output domains and
compared every value, then ran Fresh construction's destination relation scan.
The last two traversals served an external-output validation protocol even
though the production constructor accepted no external output.

One private `SceneSpacePlan` borrows the exact immutable source and one concrete
conversion. The constructor owns all six writers; its private fields cannot be
replaced independently. Cancellation/progress hooks return control decisions,
not numerical values or replacement rows. Actual writers directly copy preserved
reference columns and qualify new converted values. The output is local until
the original operation completes and the public caller swaps its Scene.

Delete the full six-domain post-write recalculation/comparison, its exclusive
work quotes and helpers, the subsequent Fresh relation call and the edit-only
error mapper. Keep complete numeric/source preflight and current share/rebuild
decisions. Keep source/candidate binding, actual facts/evidence, cumulative Core
and Operation budgets, physical admission/release, cancellation and the final
publication gate. No trusted flag, skip mode, inherited proof, output cache or
alternative constructor replaces the deleted code. This is a common Scene-space
operation cut, independent of the import format.

## Actual owner of each retained obligation

| Obligation | Remaining owner |
| --- | --- |
| Exact source and conversion | Private source-bound plan, same-root check and actual facts derivation |
| Complete source projection and capability rejection | Existing six-domain preflight; unsupported semantics/topology still reject |
| Final-width finite tuples, overflow and nonzero underflow | Actual checked tuple writes and existing conversion helpers |
| Matrix/TRS and quaternion samples/derivatives | Actual node, deformation and animation writers, preserving authored representation |
| Rounded camera projection predicates | Actual camera conversion reconstructs the projection after final rounding; finite near/far alone is insufficient |
| Winding, Corner tuple mapping and sparse selector order/bounds | Actual topology and field writers, finite/index pools and final length/capacity checks |
| Cross-owner target preservation | Private writers copy original IDs/ranges and share unchanged target owners; no arbitrary output is accepted |
| New Fresh cross-owner references | Fresh final relations remain, including placement coverage, texture/material targets, palettes and animation target/width/uniqueness |
| Atomic success and failure recovery | Original consuming completion and report/root swap; errors preserve the original Scene |

The removed comparators could reject deliberately forged tables supplied by
tests. No corresponding production entry accepts such tables after the closed
writer. They also recomputed expected values with the same conversion helpers:
that duplication could catch some writer bugs, but could repeat the same helper
bug. Correct conversion remains a behavior contract verified through independent
literal outputs and full snapshots; it does not require executing the same
algorithm again on every successful request.

The completed public-caller experiment establishes repeated first-conversion
gains for five of six inputs, with no repeated regressions. Grid128 improves
52.70 / 53.19%; all eighteen complete input/output snapshot pairs match and
operation peak bytes remain unchanged. This result prices the complete redundant
Space treatment, not a particular subpass or the remaining ordinary small Import
and Prepare differences.

Assimp 6.0.6's coordinate-conversion and normal operations similarly work through
concrete owners rather than comparing a second complete output using the same
algorithm. Its mutable failure model is different, so Baozi retains its original
Scene on rejection. This precedent informs responsibility placement, not a claim
of equal conversion policy or an Assimp timing ratio.

## Deletion and test migration

The initial cut covers eighteen Core files. The actual numerical/materialization
functions remain byte-identical; only Geometry preflight's dead comparison-cost
accumulation changes. Its source shape/capability checks and tuple traversal
remain. The Space constructor keeps an O(1) actual consumed-work gate and the
original ledger's monotonic work limit. Deleted traversal actions and relation
scratch have no replacement charges. The literal preparation action contract
advances to v30 for current consumers.

Remove tests dedicated to forged-output comparison, omitted comparison actions,
comparison-only work quotes and comparison allocation totals. Preserve actual
output literals, F32/F64 widths, sparse defaults/selectors, Matrix/TRS, quaternion
key values and finite derivatives, camera rounding/subnormals, winding,
precision/extremes, source binding, shared owners, all writer interruption
prefixes, host unwind and failure-original behavior. The existing cumulative
limit test checks the actual original-ledger rejection one action short, without
fabricated work. No new validation test framework is added.

The first compiler observation also identifies three authored-bit comparison
helpers whose remaining consumers are actual tests, plus one now-unused light
forgery test helper. Compile the former only for tests and delete the latter.
This keeps useful exact-bit assertions while removing dead production support.

The first affected run executes 1066 tests: 1065 pass and one migrated
source-preservation assertion fails. It incorrectly expects a negative-zero
spot cone after `LightKind::spot`, whose existing constructor canonicalizes that
angle to positive zero. Compare against the independently captured original
light bits instead. All source-channel, interruption/unwind and physical-release
assertions remain; production conversion behavior is unchanged. Keep the first
failed receipt and rerun the affected checks on the corrected source.

## Complete public-caller comparison

Reference source is `d7a1ce764da6c72766d56a07192ee6730289cd44`. Its unchanged
public Space caller executable hashes to
`71e6b6f1c2122bbb731ebb84fd5f70125459bd0e4a4c0b11ad959c4c24484fa5`.
Rust 1.95 O3/ThinLTO/one codegen unit/System/unwind matches the existing profile.
Each fresh child performs three complete public conversions with new imports,
Scenes, plans, operations and reports. The clock includes conversion, resource
fact reads and report destruction; import, input assumptions and result
snapshots stay outside. Capture mode is explicitly timing-ineligible.

Six existing inputs cover OBJ1, Grid128, GLB32, STL1, STL1024 and F64 PLY. The
reference smoke completes twelve children and 36 conversions, retaining eighteen
complete input/output snapshot pairs. Known source declarations are preserved;
only unknown corpus conventions receive explicit standard assumptions. An
initial driver request incorrectly contradicted glTF's known positive-Z front
with a negative-Z assumption and was correctly rejected. Only the private caller
is corrected; that rejection is retained and needs no product fix.

The candidate caller hashes to
`7201a67d1e94a0cbf90c2863992b2e9289e4185fd0c4b4d36f70431910be1878`,
5,785,648 bytes versus the reference's 5,862,016. Its driver source, clock and
profile are identical. All eighteen candidate input/output snapshot pairs match
the reference exactly. Timed children disable snapshot capture entirely.

Two rounds reverse variant/input order. Each case/variant uses twenty retained
fresh children after three excluded children. The first complete conversion is
the main metric; each child's next two complete conversions are reported
separately. A repeated gain must have the same direction in both rounds, with
each difference exceeding both endpoint IQRs. The
[24-row export](2026-11-15-space-checked-writes-prices.csv) includes both metrics,
both rounds and all endpoint spreads. Times below are microseconds.

| First complete Space conversion | Reference R1 / R2 | Candidate R1 / R2 | Repeated gain |
| --- | ---: | ---: | --- |
| OBJ1 | 22.8540 / 26.6460 | 18.7710 / 25.5830 | No |
| Grid128 | 5705.7500 / 5732.6875 | 2698.8960 / 2683.6875 | Yes |
| GLB32 | 53.8545 / 54.4375 | 42.3340 / 43.9375 | Yes |
| STL1 | 23.4790 / 23.3125 | 18.7090 / 18.8965 | Yes |
| STL1024 | 193.6665 / 206.2290 | 131.0005 / 129.6255 | Yes |
| F64 PLY | 25.8545 / 22.7710 | 18.4585 / 18.7080 | Yes |

Five first-conversion paths improve repeatedly, and none regress repeatedly.
OBJ1's second-round difference is inside its IQRs; its direction alone is not a
confirmed gain. The separate subsequent-call metric improves repeatedly for all
six cases, including OBJ1 at 6.2085 / 6.7085 to 4.4165 / 4.6355 us. Those
subsequent observations do not replace the first-conversion result.

| Actual Space operation | Actions before → after | Peak bytes before → after |
| --- | ---: | ---: |
| OBJ1 | 72 → 35 | 1492 → 1492 |
| Grid128 | 770871 → 426526 | 2691948 → 2691948 |
| GLB32 | 1469 → 877 | 39292 → 39292 |
| STL1 | 89 → 42 | 1644 → 1644 |
| STL1024 | 18503 → 11295 | 66992 → 66992 |
| F64 PLY | 57 → 27 | 1371 → 1371 |

Every timed/capture call has zero remaining operation bytes and reservations,
with one actual Scene publication. These are accounted operation peaks, not
whole-process RSS or allocation-request counts. The experiment establishes the
benefit of deleting the combined redundant output comparison/relation treatment;
it does not separately price either deleted pass, or establish an Assimp Space
ratio with different transformation semantics.

## Verification and original workload controls

Current-source Core/Postprocess nextest passes all 1066 tests, with six existing
skips (run `dacc7a35-6a0c-4dd6-ad2c-dc50012fa1c3`). Strict all-target/all-feature
Clippy passes, and the independent-format Scene consumer passes all nine tests
(`808109e6-e68d-4982-9f2d-85c4a4e39ba0`). A bounded independent adversarial review
finds no new P1/P2. It checks actual production entry/ownership paths and retained
numerical predicates; deliberate test-only output forgery is not treated as an
external production input.

The asset consumer passes all 145 tests with one existing skip
(`93aa6a89-bbf5-4f70-ba77-2bbfd2cfc65f`). All fuzz targets check and formatting
passes. The corrected-source serial receipt has seven successful groups; the
initial failed receipt remains separate.

The ordinary original-task consumer is built separately, hashing to
`50cd58824eab9bd87157676338ae321d8f03298b01f80a5f8ead1c600e5edd7a`,
6,060,912 bytes. Its reference is the qualified Profile-cut ordinary executable
`cc7799e6745ae08ac76b485eedb1b318bb9442d8b23c9c0a92bab8f7b0e28eb3`.
All 611 ordinary runtime/consumer hashes stay fixed through build and pricing.
Two reversed-order 24-path rounds cover original Import, Prepare and Pipeline
tasks on eight inputs. Every existing analytic/precision oracle passes for both
engines, with zero repeated gains and zero repeated regressions. The
[48-row control export](2026-11-15-space-checked-writes-controls.csv) retains
both endpoint spreads and contemporary Assimp values.

OBJ1 Prepare is 43.6875 / 42.5000 → 45.7505 / 44.0830 us, with candidate-round
Assimp 5.0630 / 4.8745 us. STL1 Import is 80.6460 / 86.5000 →
79.4165 / 75.4375 us, with Assimp 14.9795 / 15.1665 us. Neither direction
exceeds both endpoint IQRs in both rounds. The Space repair does not explain
these remaining first-use differences.

## Final integrated qualification

The serial campaign completes on 2026-11-15 at 02:39 +08:00. Workspace nextest
passes all 2895 tests with six existing skips
(`6ab2cc8c-f2f9-473f-b80f-54a172350c87`), and all 29 documentation tests pass.
Strict workspace/all-target/all-feature and assets Clippy, stable 1.100
workspace-library Clippy, all fuzz binaries and all four format checks pass.
The fuzz library passes 16 workflows (`b0b07b37-f2ce-4062-814d-df753b859970`).
The byte-identical successful assets145/one-skip and Scene9 receipts are reused.
Offline package rehearsal passes twelve feature consumers, eight independent
format consumers and eight glTF conformance tests/one existing skip. Ten actual
archives contain 446 exact Rust members. All 948 integrated source inputs and
611 ordinary runtime/consumer inputs retain their hashes through final collection.

Both original fourteen-case/110-path rounds pass every analytic and precision
oracle. They use the same ordinary candidate above and twenty retained fresh
children after three exclusions per path. This is current-source qualification,
not another matched before/after treatment. The
[220-row export](2026-11-15-space-checked-writes-complete.csv) includes both
medians, both IQRs and the ratio for every path. Times are microseconds.

| Memory-input endpoint | Baozi R1 / R2 | Assimp R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 42.8545 / 42.7710 | 5.2505 / 5.1255 | 8.162 / 8.345 |
| STL1 Import | 76.1665 / 84.3330 | 15.0420 / 16.8545 | 5.064 / 5.004 |
| STL1024 Import | 101.2710 / 101.0620 | 39.0000 / 38.2710 | 2.597 / 2.641 |
| Grid128 Import | 11470.5835 / 11547.0000 | 7640.8125 / 7661.2295 | 1.501 / 1.507 |
| GLB32 Import | 324.5210 / 306.3330 | 161.4375 / 147.6460 | 2.010 / 2.075 |
| OBJ16384 Pipeline | 3309.8330 / 3252.8335 | 3347.6465 / 3333.4375 | 0.989 / 0.976 |
| F64 PLY Pipeline | 165.8960 / 157.6250 | 151.6665 / 137.7290 | 1.094 / 1.144 |

Each round has 47 paths above 1.2x, with 45 common identities. Both retain the
same sixteen historical paths above 3x: OBJ1 Prepare and six small Extract cases
in both IO modes, plus memory STL1 Import and Pipeline. The overall goal remains
open; no original small first-use repair is inferred from the Space experiment.

Five existing cases retain the same Darwin whole-fresh-child maximum-RSS method,
System allocator and complete endpoint lifetimes. Values below are medians in
MiB, distinct from the operation peaks above.

| Whole process | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.390625 | 25.625000 | 0.601 |
| Grid128 | 24.031250 | 36.265625 | 0.663 |
| GLB32 | 5.031250 | 2.906250 | 1.731 |
| F64 PLY | 3.875000 | 4.265625 | 0.908 |
| STL1024 | 3.968750 | 2.687500 | 1.477 |

The final receipt contains eight successful groups, and no runtime changes follow
this frozen qualification. The additional Space caller has its own declared
task and results; it never substitutes for these original paths.
