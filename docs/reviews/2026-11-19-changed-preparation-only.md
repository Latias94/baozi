# Preparation retains only actual geometry edits

Baseline is the [qualified integrated runtime](2026-11-19-current-format-depth-qualification.md)
`1a2b82f9`. A sparse edit of 4,095 unchanged Point primitives and one Triangle
still stores all selected IDs, replays the unchanged prefix and captures full
Core edit rows for every unchanged target. Earlier compact Postprocess payloads
solve only part of that problem. The public report needs the observed selection
count; generation-wide resolution does not require those intermediate rows.

The [implementation](../plans/2026-11-19-changed-preparation-only-plan.md)
keeps that count at its actual Postprocess preparation owner and sends only
changed replacements to the existing Core transaction. There is no Core count
override, new trust mode, validation framework or parallel edit implementation.
The full selected count, exact fields, final IDs and unchanged sibling reads
retain their public meaning. An initial revision also retains Core's old
selection-count scalar; the source audit finds its only remaining readers are
two internal assertions. The final ownership cleanup removes that duplicate
scalar/getter, leaving one actual count owner in the Postprocess report.

## Executed capacity regression

The same public operation at the original **2,883,584-byte** storage budget:

| Actual operation fact | Baseline | Changed-only preparation |
| --- | ---: | ---: |
| Peak live bytes | 1,409,724 | 1,020 |
| Peak staging bytes | 1,409,444 | 740 |
| Observed selected targets | 4,096 | 4,096 |
| Reconstructed primitives | 1 | 1 |
| Normal writes | 1 | 1 |

The operation admits **1,408,704 fewer peak live bytes**, a **99.93%** reduction
on this fixture. A new 128 KiB regression fails on the baseline with a real
ScratchBytes request for 1,409,444 bytes and succeeds after the change. The
original fixed-budget regression still reads every unchanged Point's position,
checks the generated Face Normal, resolves every original primitive in the final
generation and verifies that a second preserve request is unchanged with zero
staging. These are admitted-capacity observations, not whole-process RSS or
elapsed-time measurements.

The complete Assets workflow retains its own coordinate-conversion budget and
checks. Its metric is the maximum across different Postprocess invocations;
that maximum must not be substituted for this one Normal operation's peak.

## Deleted responsibilities and retained contracts

The removed state is `PreparedSelection.targets`, the prefix cursor and backfill,
the discovery first-index counter, the cloned starting Scene iterator, and the
dedicated backfill fault hook/test. Payload rows now iterate directly into Core.
The report stores the selection count that preparation already observed. Normal
generation, generated-buffer transfer, storage budgets and atomic publication
use their existing implementations.

All explicit targets still resolve in caller order before duplicate/topology
checks. Canonical processing and the first changed spatial binding remain.
The revised internal test uses two consecutive actual changes and checks
ordered, reverse and whole-Scene calls, the full selection count and every
unchanged field. Surviving cleanup tests observe actual changed backing,
origins and generated normals through capacity denial, cancellation, transfer
and final rejection. They no longer recreate the deleted ID-backfill protocol.

Source/test workers are closed before main's toolchain runs. The initial
affected qualification passes Operation **244** and Postprocess **366/two
existing skips**, plus both public capacity tests. A separate correctness
repair makes a classified storage release inert after its contribution has
already retired. Two deterministic old-source tests reproduce subtraction
underflow before that repair; it changes no first-cause precedence or active
refund arithmetic. The [current native attribution](2026-11-19-integrated-primary-attribution.md)
records how both the unnecessary directory and this boundary were found.

Frozen full-workspace nextest passes **3,059/six existing skips**, run
`7d3f65b8-fdb5-4de4-a82f-8bfbde0a40a3`. All ten final steps pass: both capacity
regressions, workspace tests, **32 doctests**, strict workspace and Assets Clippy,
Assets **159/one skip**, Scene **10**, fuzz library **16**, all fuzz-bin checks
and formatting. All 1,080 frozen inputs remain unchanged. These broad checks
precede the three-file Core count deletion, which has its own affected
qualification below. Parent U9 and the original timing goal stay active.

## First paired timing and final count cleanup

Both timing endpoints contain the independently verified `b51dbf85` Operation
repair, isolating preparation from that correctness change. Reference
`71273f836a38f78f84294c58236e72c58fdce8c5989f7978c6b0903ce258e911`
and initial candidate `ae7eae8a` /
`41da9186c9e0d91fb0b0fb34a12962ccda621bf79c2ddec8dbe75c52d3d42cd8`
run the original32 memory paths in reversed order, twenty retained fresh
children after three warmups. All original model/precision oracles pass.
There are **zero repeated gains and one repeated regression** beyond both
endpoint IQRs. The [64-row export](2026-11-19-changed-preparation-only-paired.csv)
preserves every absolute value, IQR and same-round Assimp result.

| Original memory endpoint | Reference us, R1 / R2 | Initial candidate us, R1 / R2 |
| --- | ---: | ---: |
| OBJ1 Prepare | 27.6665 / 27.3335 | 24.8125 / 30.0005 |
| OBJ16384 Prepare | 588.6040 / 583.7705 | 584.2085 / 573.2505 |
| Grid128 Prepare, unchanged | 1.5840 / 1.6250 | 2.1665 / 2.1460 |

The original tiny changed call has no separated improvement. Grid128's no-op
regresses by 0.5825/0.5210 us beyond IQRs of 0.13625/0.1870 us on the reference
and 0.33275/0.3130 us on the candidate. This is not discarded for remaining
faster than Assimp, whose same-round medians are approximately31 us.

Source inspection confirms this Grid path returns from the existing summary;
it does not execute changed preparation. One bounded Processor Trace attempt
successfully launches the original reference and passes its oracle, but interval
export exceeds50 seconds. The export is incomplete; no candidate capture or
native instruction-count claim follows, and no retry is made. Static disassembly
finds entry size8,868→8,540 bytes and stack subtraction0xb60→0xa30; these
changes do not explain the elapsed regression by themselves.

The final cleanup removes the redundant Core selection-count scalar and its
getter, without changing Core's real field, reconstruction, metadata or remap
facts. Final Core/Postprocess nextest passes **1,154/six existing skips**, run
`34ea2f3c-7311-452e-878d-c5d446ab43d2`; strict all-target/all-feature Core/
Postprocess Clippy and formatting pass. Only those three Rust files differ from
the broad qualified source. Final runtime is `a667a919`, executable
`05cf908cdc65425b249578cb38194cc85a51fc956dc6f335e50f571718439981`.
The [final reversed pair](2026-11-19-changed-preparation-final-paired.csv) again
has **zero repeated gains and one repeated regression**. OBJ1 Prepare measures
reference27.6045/29.1045 versus candidate27.6460/31.1040 us; neither difference
exceeds both IQRs. Grid128 no-op is reference1.6670/1.6250 versus
candidate2.0625/2.0830 us, still beyond both IQRs. Deleting the duplicate count
does not remove that regression. Its cause remains unresolved after the bounded
export failure; no inline/layout/PGO rescue is introduced. The retained change
removes demonstrated unnecessary storage, with that latency cost explicit.

### Bounded unchanged-summary follow-up

The same summary branch can be observed on the existing Grid2 fixture without
exporting the preceding large Grid128 import. One separate recording per exact
reference/final binary runs Grid2 memory Prepare with its own unchanged model/
precision oracle. Both targets and recorders exit zero, both exports complete,
and actual UUID/function-start membership has no endpoint gap. This is a
locating workload, not replacement Grid128 elapsed evidence.

The reference executes 404 instructions (310 main-image self); the final
candidate executes 369 (293 main-image self). Both fault one 16,384-byte main
text page. The named Prepare entry accounts for 307/290 self instructions;
unmapped main-image instructions remain explicit. The branch runs no normal
kernel, retained storage or edit transaction. Its candidate does not execute
more instructions or another edit/validation pass in this observation.

These two instrumented captures do not identify the cause of the ordinary
Grid128 regression. They do not establish equivalent page-cache residency,
instruction placement, scheduling or memory access across the timing campaigns.
No instrumented duration is subtracted from ordinary medians. The final no-op
regression remains in both paired exports, and no new runtime change follows
from this negative locating result. Machine-local
`changed-only-summary-20261119-{native-receipt,native-summary}.json` and the
per-variant function files retain exact identities and observations.

## Final complete qualification

All1,080 qualification inputs and603 ordinary inputs match exact runtime commit
blobs. Ten current actual archives match618 Rust members and ten READMEs.
Twelve extracted-package configurations execute, independent-format tests pass
eight and direct glTF passes eight/one existing ignore. Final-source hashes
remain unchanged around the actual package, ordinary and RSS commands.

Both complete14-case/110-path rounds pass every original model/precision oracle,
twenty successful fresh retained children per engine/path after three excluded
warmups. All agents, builds and other task collectors are closed before timing.
Assimp6.0.6 remains pinned at `a79ff6bbce54d3e01186a918dc6374ed55317426`, with
its distinct F64 PLY control. The [220-row final export](2026-11-19-changed-preparation-final-complete.csv)
records absolute nanoseconds, IQRs and ratios for every path. These complete
campaigns are current-source observations, not additional before/after pairs.

| Original memory endpoint | Baozi us, R1 / R2 | Assimp us, R1 / R2 | Ratio, R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 28.0625 / 30.0420 | 4.7080 / 5.1880 | 5.961 / 5.791 |
| STL1 Import | 59.0205 / 59.7915 | 14.6250 / 15.2500 | 4.036 / 3.921 |
| GLB32 Import | 242.2505 / 250.4585 | 152.6040 / 157.7500 | 1.587 / 1.588 |
| Grid128 Pipeline | 10,040.4375 / 10,134.1040 | 8,526.4165 / 8,584.2495 | 1.178 / 1.181 |
| OBJ16384 Extract | 42.1045 / 40.7500 | 178.5835 / 172.8750 | 0.236 / 0.236 |

Baozi is faster on57/56 paths and within1.2x on65/66. Forty-five/44 paths exceed
1.2x,44 repeating; five exceed3x in each round, four repeating. Repeated
failures are OBJ1 Prepare file/memory, STL1 Import memory and F64 PLY Prepare
memory. OBJ1 file is28.8330/28.0830 versus4.5415/4.8540 us. The tiny F64 PLY
no-op is1.1460/1.0625 versus0.3750/0.3540 us, with ratios3.056/3.0014; it is
retained as a failure rather than rounded below the threshold. Grid2 Prepare
memory exceeds3x only in round one; its file path exceeds3x only in round two.

The five [same-method Darwin whole-child RSS medians](2026-11-19-changed-preparation-final-rss.csv)
all remain below3x, with three successful children per engine/case:

| Pipeline memory case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,646,720 | 26,886,144 | 0.582 |
| Grid128 | 25,526,272 | 38,076,416 | 0.670 |
| GLB32 | 4,882,432 | 3,047,424 | 1.602 |
| F64 PLY | 3,817,472 | 4,472,832 | 0.853 |
| STL1024 | 3,932,160 | 2,818,048 | 1.395 |

GLB32/STL1024 remain above the1.2x aspiration. These process observations do not
replace the independent sparse-edit capacity result. Product/extension and
current package qualification are present, but the original timing goal remains
active with the four repeated failures and unresolved no-op regression.

Machine-local evidence under `target/review/format-depth-execution` uses prefix
`changed-preparation-only-20261119`: `red.log`/`red.json`,
`storage-green.log`, `storage-summary.json`, `focused-verification.json`,
`integrated-source-freeze.json` and completed `final-verification.json`.
The independent retained-release red receipts use `retained-retirement-20261119-red`.
Final measurements/package/source receipts use `changed-preparation-final-20261119`,
including `qualification-sequence.json`, `committed-source-association.json`,
`ordinary-summary.json`, `complete-summary.json`, `final-rss-summary.json` and
`archive-source-verification.json`. The failed no-op trace export uses
`changed-only-noop-20261119-attempt.json`; its incomplete export is not timing
or native-instruction evidence.
