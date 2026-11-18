# Keep exact source index errors through Scene edits

U3.5's completion audit finds a concrete detail loss at the checked edit-index
writer. `append_indices` already checks the receiving vertex domain before
appending. It previously merged an invalid index with an inconsistent capacity
plan into `Invariant`, unlike initial authored construction's precise error.
No reachable malformed public request has been established; the original
precise-error acceptance remains in force.

## One existing check and its actual owner coordinates

The private index writer distinguishes an out-of-range index from storage and
control errors at the same admitted write action. The selected triangulation
and space winding iterators carry the source corner they already used to look
up each value. The error retains source flat primitive row, original source
corner, actual index and receiving vertex count. Neither the output corner nor
a fabricated document source ID substitutes for the original coordinate.

Both actual topology writers return those Copy facts through the existing
`StoreOutputStorageBuildError::Rejected` channel. Nested changed-field retention
preserves the same error. The concrete transaction maps it once to
`SceneEditCompileError::VertexIndexOutOfRange`; the existing public
`PostProcessCause::Compile` and `Error::source` retain its full typed value.
Its text now describes construction, since the error can arise during retained
writes. Capacity inconsistency remains a construction invariant. No extra index
scan, validation, source wrapper, proof object or compatibility path is added.

## Keep the original terminal cause

The old invalid-index path was a trusted construction failure. Returning detail
must not turn it into provisional Requested or allow a later cancellation to
replace it. `reject_construction(detail)` records the original
`ConstructionInvariantUnverified` through the existing execution owner and
returns the same typed rejection. It adds no work action or control checkpoint
and changes no global Requested/first-trusted precedence rule.

Actual compilation identifies one interface restriction: prepared builders could
only return a runtime error, although their construction callback already admitted
typed rejection. Inline/shared/unique preparation now uses that same existing
error type. All real callers migrate in place; four old geometry `Ok(Err(...))`
transport adapters disappear. There is no second builder API or detail side slot.
Runtime errors still record their original cause; a rejected preparation never
enters its construction callback.

## Verification checkpoint

Core all-feature library check passes. Operation/Core/Postprocess all-feature
test-target check passes after migrating the actual private error assertions.
The initial compile failures and successful checks are retained separately,
including the compiler evidence for the four nested prepared-builder restrictions.

The existing synthetic receiving-domain tests now assert exact coordinates,
offending values and retained output prefixes. The reflected-index test identifies
source corner five even though it is the fifth output visit. Initial authored
index detail, capacity and cancellation assertions remain. The public source-chain
test checks the complete new variant and exact detailed message. One real
prepared-output regression asserts typed detail, two completed actions, no extra
poll on rejection, no output or generation and original ProductGraph classification
with late cancellation as supplemental.

All-feature workspace nextest now passes **2,965 tests with six existing skips**,
run `0382924c-ca8d-4c6d-8954-72664d6b6b09`. That includes the exact-index/prefix
assertions, the prepared rejection/late cancellation regression, public source
downcasts and the existing original-Scene recovery, first-cause, capacity and
control suites. Formatting passes and all 1,070 qualification inputs remain
frozen. All thirty doctests pass. G1's actual error path and its named behavioral
checks are closed. Strict all-target/all-feature workspace Clippy passes with
`-D warnings`. Assets all-feature nextest passes 146 tests with one existing
skip, run `ac85b91f-6e4c-40a5-a455-91f23b73a34f`; its strict lint and the
ordinary release build also pass. The resulting SHA-256 is
`289745e774bc83e3170319fb47c6edab1f7befcc087ed15e659bad0183410fc7`.
Scene's ten tests and fuzz library's sixteen tests pass; all fuzz bins check.
Consumer formatting passes. Three existing native-RSS unit tests execute the
native-byte parser, missing/invalid-unavailable result and named platform/tool
selection. Actual 6.0.5 preflight members from Git
`392a658f9c271be965271f45e7521a1b80ea4392` are rejected by both the 6.0.6
version and declared-revision guards. Only those three real source members are
used for the negative preflight, not a complete old-release build or timing.
The comparator/reference checkout is unchanged.

A bounded independent review of all nineteen changed runtime/test paths finds
zero actionable issues. Its diff SHA-256
`76d2556fb52609f53c33842e9c9385706805a11dcc3da3e3a852db0295bc2530`
matches the frozen source; its 26-line report is read in full and the reviewer
is closed. It is static review, separate from the executed behavior checks.
All task agents are closed.

## Paired ordinary result

Two reversed original32-memory comparisons retain twenty successful fresh
children after three excluded children for every engine/path. All original
model and precision oracles pass. No agent, build, test or competing collector
runs during timing. The reference is accepted `f73714ab`, binary `82a4a3d1`;
the candidate is `289745e7` above, with unchanged compiler, allocator, flags,
fields, precision, input and clock.

There are **zero repeated gains and zero repeated regressions** under the
existing two-round delta-versus-both-IQR rule. The
[64-row export](2026-11-19-edit-index-errors-paired.csv) includes every median,
IQR and same-round Assimp value. The detail correction is retained for its
required error behavior, without a latency-repair claim.

Microseconds, round one / round two; Assimp is the candidate's same-round control:

| Memory path | Reference Baozi | Candidate Baozi | Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 29.8955 / 27.6875 | 26.3340 / 27.7710 | 4.7495 / 4.9375 |
| STL1 Import | 56.9165 / 71.3120 | 62.7920 / 65.6460 | 14.3960 / 14.5000 |
| GLB32 Import | 281.4790 / 278.6250 | 286.1460 / 268.5840 | 169.9170 / 157.4165 |
| Grid128 Pipeline | 10,425.1665 / 10,516.9585 | 10,484.5420 / 10,727.7500 | 8,532.2085 / 8,639.4170 |

The [preceding single-pass comparison](2026-11-19-selected-source-single-pass.md)
is independently neutral.

## Current complete source qualification

Ten actual archives match all **614 Rust members and ten READMEs** against the
frozen working source. Twelve offline package feature configurations pass, as do
the independent-format eight tests and glTF conformance eight tests/one existing
ignore. This is actual extracted-package execution, not a source-only assertion.
The current source's 1,070 qualification and 602 ordinary inputs remain unchanged
through the completed campaigns. No competing agent/toolchain/collector runs
during measurement.

Both original fourteen-model/110-path rounds pass every model and precision
oracle, with twenty successful retained children per engine/path. Baozi is faster
on 58/57 paths and within 1.2x on 67/66. There are 43/44 paths above 1.2x, 42
repeating, and **11/10 above 3x, ten repeating**. The
[complete 220-row export](2026-11-19-edit-index-errors-complete-lanes.csv) retains
every median, IQR and comparison ratio. Crossing a threshold in another full
campaign does not establish an isolated regression: both matched32 comparisons
remain neutral. These current failures still count against the original goal.

Microseconds, round one / round two:

| Memory path | Current Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 29.4375 / 26.9790 | 5.1875 / 5.0835 | 5.675 / 5.307 |
| STL1 Import | 70.3540 / 58.3960 | 15.6665 / 14.6460 | 4.491 / 3.987 |
| GLB32 Import | 253.3955 / 290.9580 | 155.5625 / 162.7085 | 1.629 / 1.788 |
| Grid128 Pipeline | 10,701.9375 / 10,697.8125 | 8,676.4375 / 8,641.9375 | 1.233 / 1.238 |
| OBJ16384 Extract | 43.9790 / 44.6250 | 178.2710 / 176.2090 | 0.247 / 0.253 |

All ten repeated paths above 3x remain explicit:

| Case / stage / IO | Baozi microseconds, R1 / R2 | Assimp microseconds, R1 / R2 |
| --- | ---: | ---: |
| GLB1 Extract file | 2.7915 / 2.3750 | 0.7920 / 0.7705 |
| GLB1 Extract memory | 2.3540 / 2.2710 | 0.7500 / 0.6665 |
| OBJ1 Prepare file | 27.8750 / 27.8955 | 5.2500 / 5.3540 |
| OBJ1 Prepare memory | 29.4375 / 26.9790 | 5.1875 / 5.0835 |
| F64 PLY Extract memory | 1.7500 / 1.5000 | 0.5620 / 0.4795 |
| PLY1 Extract file | 2.0205 / 1.5210 | 0.6455 / 0.4790 |
| PLY1 Extract memory | 1.8330 / 1.6250 | 0.5420 / 0.5000 |
| STL1 Extract file | 1.8750 / 1.7085 | 0.5835 / 0.5625 |
| STL1 Extract memory | 1.6670 / 1.5415 | 0.5415 / 0.4795 |
| STL1 Import memory | 70.3540 / 58.3960 | 15.6665 / 14.6460 |

The additional first-round breach is F64 PLY file Extract, 1.8750 us versus
0.6045 us (3.102x); round two is 2.182x. It also remains in the complete export.

The same five Darwin whole-child peak-RSS cases use three successful children
per engine/case. All ratios pass 3x; GLB32 and STL1024 remain above 1.2x. The
[five-row export](2026-11-19-edit-index-errors-rss.csv) retains byte medians.

| Case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,646,720 | 26,886,144 | 0.582 |
| Grid128 | 25,477,120 | 38,060,032 | 0.669 |
| GLB32 | 4,898,816 | 3,047,424 | 1.608 |
| F64 PLY | 3,801,088 | 4,472,832 | 0.850 |
| STL1024 | 3,899,392 | 2,818,048 | 1.384 |

The actual edit-index acceptance gap is corrected, the complete source is
qualified, and U9's original timing acceptance remains unfinished. Do not treat
the removal of repeated passes or richer errors as a principal latency repair.
The next performance treatment needs a concrete removable responsibility and
new ordinary evidence, informed by the existing first-use/code-footprint and
native instruction attribution.

Local immutable receipts use prefix
`target/review/format-depth-execution/edit-index-errors-20261119-`:
`verification.json`, `consumer-verification.json`, source freezes, binary manifests,
`ordinary-summary.json`, `archive-source-verification.json`, both complete reports,
`complete-summary.json` and `final-rss-summary.json`. The comparison-admission
receipt uses `comparator-admission-20261119-verification.json`. All runners and
agents are terminal. The parent goal remains active.
