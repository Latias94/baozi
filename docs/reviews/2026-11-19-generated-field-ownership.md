# Move generated field backing into canonical storage

Generated normals and tangents previously remained in an accounted scratch Vec
while Core allocated another scalar Vec and copied the complete field. The
producer and consumer already agreed on the numeric width and field domain;
the second allocation implemented an ownership boundary rather than a different
model representation.

The consuming replacement now carries the real Vec and original scratch
reservation. Core qualifies finite values, unit length and tangent sign in the
existing bounded batches, safely flattens that same allocation and installs it
in its private finite scalar pool. There is no borrowed generated-payload copy
route, unchecked scalar cast, second numerical algorithm or compatibility mode.
Actual metadata mapping facts remain available after generated values move.

The actual output root admits the shared field header before adoption. Under
one original ledger guard, it checks the destination limit, moves scratch bytes
to output bytes and merges the original token. Aggregate live bytes and peak
do not increase during that attribution change. The builder reports zero new
backing bytes because it already owns those bytes; the shared header remains
a real allocation. Every fallible step keeps payload before its reservation in
destruction order. Publication, generation, first trusted failure and final
control still belong to the original consuming operation.

Temporary selection rows carry the actual owner/dimension types; persistent
Scene tables do not. The common reconstruction-work measurement now includes
metadata planning performed after geometry retention. Initial selection
planning and detached evidence remain outside that window. The public comments
describe this actual boundary instead of adding a counter to preserve an old
internal placement. All unpublished contracts remain v1.

## Assimp reference

At pinned Assimp 6.0.6 revision
`a79ff6bbce54d3e01186a918dc6374ed55317426`,
`GenVertexNormalsProcess.cpp:227` assigns the completed smooth-normal allocation
to the mesh. `CalcTangentsProcess.cpp:136` allocates output through mesh-owned
tangent/bitangent arrays. The separate `GenFaceNormalsProcess.cpp:225` still
allocates and copies its temporary vector. These are specific responsibility
references, not a claim that every Assimp field is produced without a copy.
Baozi retains its existing precision, numerical policies, source domains and
transactional failure behavior.

## Executed behavior

The first all-feature library check passed. Test compilation found one old
selection-remap call still passing a copyable plan; it now borrows the consuming
plan. The unused tangent borrowed-output accessor is removed. The first
nextest run stopped after 1,125 passing tests because an existing final-cancel
test still required normals to drop as scratch before publication. It now
checks their actual capture into the candidate; temporary scratch cleanup,
original error ownership and unchanged input Scene assertions remain.

The subsequent Core/Operation/Postprocess all-feature run passes all 1,355
tests, with six existing skips, run
`416499ee-0f28-4d0f-b357-d63c4f721b4a`. Existing F32/F64 normal/tangent cases
check original allocation addresses, exact bits and domains. The physical
transition cases check unchanged aggregate peak, exact-limit success,
destination denial before mutation, foreign ownership, sticky failure,
payload-before-refund cleanup, final cancellation and generation rejection.

A separate bounded read-only review examines twenty named files for consumed
field mapping, atomic admission and failure lifetime. It finds no actionable
issue within that scope; all reviewed working-file blobs match after review,
and the reviewer is closed. It runs no toolchain or measurement and does not
replace the executed checks.

The complete workspace passes all 2,970 tests with six existing skips across
168 binaries, run `4080c03e-13cc-4ae1-8dc6-6f52587a66ee`; all thirty doctests
pass. Strict lint then identifies sixteen needless test borrows and one explicit
drop of a non-Drop borrowed plan. The final follow-up removes those seventeen
test-only statements without allowances. Reconstructing the original bytes
matches the prior freeze exactly: only three test files change, all other 1,068
qualification inputs stay unchanged. The original failure and passing receipts
remain separate. Strict checks and the real retention-cancellation test run
against the final test sources.

Final strict workspace/Assets all-target/all-feature Clippy passes with
`-D warnings`. The real retention-cancellation test passes after lint cleanup.
Assets passes 146 tests/one existing skip; Scene passes ten including its
independent format; fuzz passes sixteen library tests and all binary checks.
Workspace/Assets formatting passes. The normal release caller has 603 frozen
inputs, SHA-256
`357c7a20e0aedb1cd054359bd8843deb2cc804eff397ba5f918cabd82d4610f7`.
Its build restores only the established isolated build source, never the
production checkout. All agents/toolchains finish before collection.

## Actual public-workflow storage

The existing Assets CLI reads two fixed models with 16,384 repeated triangles
and three shared vertices: F32 OBJ and double-position F64 PLY. Both request
Flat normals and the same space assumptions. Three fresh successful children
per model/binary produce identical output model observations and identical
storage/work counters. The measured field is the maximum of the workflow's
independent postprocess-operation peaks; it includes later space conversion.
It is neither process RSS nor an isolated preparation peak or latency value.

| Input | Reference bytes | Adopted backing bytes | Reduction bytes |
| --- | ---: | ---: | ---: |
| F32 OBJ | 1,639,280 | 1,049,248 | 590,032 (35.993%) |
| F64 PLY | 3,277,680 | 2,097,855 | 1,179,825 (35.996%) |

Actual combined workflow work remains 205,129/205,711 for the two respective
inputs in both versions. Do not infer a precise backing capacity or two separate
scratch/final savings by subtracting maxima from independent operations.

The prospectively fixed preparation budgets are logical generated bytes plus
262,144. At 851,968 bytes, F32 reference is denied and the candidate succeeds.
At 1,441,792 bytes, **both F64 versions are denied**: the actual generating
ScratchBytes attempt is 1,572,864 before ownership transfer. The original
script's candidate-success assertion fails; its exact receipt and fixed values
remain unchanged. This expected-outcome failure is not a library regression.

A separately declared exploratory F64 follow-up uses 2,097,152 bytes (2 MiB),
after observing those actual capacities. Reference is denied at SceneOutput
2,097,432; the candidate succeeds with the same returned model. This is a
secondary observation, not a passed original fixed F64 budget. The CLI bound
constrains preparation; its later space conversion retains independent limits.

## Matched ordinary time

Two original32-memory comparisons use twenty retained fresh children after
three excluded children per engine/path. The second round reverses binary order.
Every original model/precision oracle passes. Source, caller, normal policies,
fields, settings and clocks remain unchanged. All task agents, builds, tests and
other collectors end before timing. Rust remains 1.95/O3/ThinLTO/CGU1/System/unwind;
Assimp remains pinned 6.0.6 with its original precision-specific controls.

There are **zero stable gains and zero stable regressions**: no same-direction
difference exceeds both endpoint IQRs in both rounds. The
[64-row paired export](2026-11-19-generated-field-ownership-paired.csv) retains
every absolute median, IQR and same-round Assimp value. Microseconds below are
round one / round two for the candidate and its actual Assimp controls:

| Memory endpoint | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ1 Prepare | 28.1040 / 25.1255 | 4.8125 / 4.8130 |
| STL1 Import | 64.5830 / 61.1455 | 14.5420 / 14.1460 |
| GLB32 Import | 292.3335 / 278.9170 | 167.3540 / 171.1250 |
| Grid128 Pipeline | 10,476.7710 / 10,414.3130 | 8,500.8130 / 8,515.1250 |
| OBJ16384 Extract | 43.1670 / 43.8955 | 176.1250 / 177.6045 |

Retain the complete ownership cut for its same-allocation output, measured
storage reduction and passing behavior without a stable ordinary regression.
No ordinary speedup or principal small-model latency repair is established.

## Complete current-source qualification

Ten actual offline archives match 615 Rust members and ten READMEs byte-for-byte.
All twelve feature configurations, independent-format eight and direct glTF
eight/one existing ignore pass. The 1,071 qualification inputs and 603 ordinary
inputs remain unchanged through packages and collection. No production format,
dependency, compatibility version, push or PR is introduced.

Both original fourteen-model/110-path rounds pass every original model and
precision oracle. Baozi is faster on 56/59 paths and within 1.2x on 66/68.
There are 44/42 paths above 1.2x, 42 repeating; nine paths exceed 3x in each
round, seven repeating. The
[220-row complete export](2026-11-19-generated-field-ownership-complete-lanes.csv)
keeps every absolute median and both IQRs. These complete observations do not
replace the paired old/new result above or establish a speedup from nominal
changes between complete campaigns.

Current complete memory endpoints, microseconds, round one / round two:

| Endpoint | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ1 Prepare | 27.4790 / 24.5000 | 5.1460 / 4.9165 |
| STL1 Import | 58.4580 / 59.4165 | 14.3330 / 13.7705 |
| GLB32 Import | 256.8545 / 281.1875 | 160.3540 / 165.5420 |
| Grid128 Pipeline | 10,458.4165 / 10,509.7915 | 8,544.8540 / 8,505.8955 |
| OBJ16384 Extract | 43.7085 / 43.7705 | 176.4380 / 174.5210 |

The seven repeated above-3x paths remain: OBJ1 Prepare file/memory, STL1
Import memory, STL1 Extract memory, PLY1 Extract file and F64 PLY Extract
file/memory. Other per-round failures remain in the complete export. The
principal small-call gap is unresolved.

All five same-method Darwin whole-child Pipeline RSS median ratios pass 3x.
These are separate three-fresh-child observations, not the operation-local
storage comparison. The [exact-byte export](2026-11-19-generated-field-ownership-rss.csv)
preserves their original units:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,613,952 | 26,886,144 | 0.581 |
| Grid128 | 25,477,120 | 38,060,032 | 0.669 |
| GLB32 | 4,898,816 | 3,047,424 | 1.608 |
| F64 PLY | 3,768,320 | 4,472,832 | 0.842 |
| STL1024 | 3,899,392 | 2,818,048 | 1.384 |

Current source qualification is complete for this ownership cut. The parent
timing goal remains active with the failures above; the 1.2x aspiration also
remains visible. Machine-local `generated-field-owner-20261119-*` receipts
retain initial failed checks, exact source associations, raw children, ordinary
binaries, storage observations, packages and all complete results.
