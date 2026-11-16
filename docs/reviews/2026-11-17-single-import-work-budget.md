# One work allowance across the actual Import stages

The application's `max_work_units` now bounds combined detector, parser,
dependency-cache/resource-graph and host/Core work on the original operation.
Remove four independent work policies and their public vocabulary rather than
keeping aliases or a second total. The two reversed original 32-memory-path
comparisons establish **zero qualifying repeated gains and zero qualifying
repeated regressions**. Retain this as a deliberate simplification of the
pre-release resource contract, not a repair of the remaining small-call latency.

## Contract and ownership

The [consumer audit](2026-11-17-resource-contract-consumers.md) found that the
application's general allowance did not include the independently admitted
DetectionWork, DecodeWork, GraphWork or ResourceGraphWork. Those were real
policies with real producers, not redundant counters. This change deliberately
withdraws their independent ceilings. The same total allowance now covers their
combined work and can reject an input that fit the previous independent limits.
The default remains 200,000,000; it is not raised to conceal that policy change.

Remove those four ImportDimension variants, four ResourceLimits and overlay
fields, and the DecodeWork/GraphWork parser vocabulary. The catalog falls from
43 to **39 active dimensions** and ResourceLimits from 52 to **48 fields**.
All original production amounts, chunks, control checks and effect ordering
remain. LineBytes and TokenBytes retain their local length policies and admit
their original byte amounts to WorkUnits. Multiple entries in one batch use
the existing caller-order arithmetic on that same row.

Parser declarations record attempted work. Original detector/IO/Core callbacks
and cache/resource traversal record their actual completed prefixes. Work
observations are neither CPU instructions nor stable per-file prices:
randomized cache probe costs can differ between invocations. There is no new
executor, sum cache, permit, frame, alternate backend or compatibility mode.
Core and Operation production code are unchanged.

Entity, logical-cell, input, text-length, depth, IO-count, evidence and physical
storage policies remain independent. DependencyAcquisitionWork remains the
cache-miss acquisition-count policy with its real pre-IO completion admission.
Semantic quantities are not automatically interpreted as execution work.
Source precision, complete source projection, dependency authorization/cache,
cancellation, first cause and atomic publication keep their existing owners.

All four built-in formats and the independent format fixture use the single
work vocabulary. The ordinary third-party interface remains Format,
ParseContext services and data authoring; no new integration protocol is
required.

## Actual failures and repaired tests

Five focused composition/text-frontier tests initially pass. They cover exact
and one-short detector/parser/host work, caller-order repeated pairs, actual
parser entry before a denied text scan, and no decoding or suffix-size work
growth after the shared overlong-record boundary. A further original-host test
combines detector completion, parser attempts and a real resource-graph lookup.

The first affected run executes 1,396 tests: **1,393 pass and three fail**.
Keep the failures and their repairs explicit:

- The cache-completion fixture's old graph-only quota now also pays for IO.
  Admit the actual backend open bound and payload/EOF read calls, then refuse
  the original cache-completion probe. Typed class/dimension/value/limit,
  required/optional first cause, completed input and zero publication remain.
- OBJ's source-growth assertion now includes real text work. Different source
  sizes put its segments in different UTF-8 scan windows. Align the segment
  start in the fixture, then compare the signed source-versus-padding
  interaction while keeping the original one-unit tolerance. The first repair
  correctly exposes that replacing padding can reduce total work; its failed
  unsigned-delta assertion is also retained.
- The resource-reuse fixture compared work from independent randomized caches.
  Retain exact opens, acquired identities and request counts, which establish
  snapshot reuse without asserting identical unrelated probe totals.

The two non-OBJ repairs pass together, followed by the corrected OBJ test.
No production workaround is introduced for these failures.

Tests for retired independent decode/graph allowances no longer describe
available policy. Their remaining source, geometry, cancellation, size,
first-cause and ownership assertions are migrated. Sparse shared-accessor
equivalence and external-buffer/GLB source observations remain, but those tests
no longer claim an independently isolated decode-work count or prove absence
of copying solely from that retired counter.

Final frozen-source verification passes **2,911 workspace tests/six existing
skips**, 29 doctests, strict all-target/all-feature workspace Clippy, Assets
145/one skip, Scene ten with all four expected formats and the independent
fixture, fuzz-library sixteen, every fuzz binary check, strict fuzz Clippy,
formatting and diff checks. The separate address-sanitized registry target
completes **512 runs** from nine existing explicit seeds. No sanitizer binary
is used for ordinary timing.

## Ordinary comparison

Reference runtime is accepted `4491346b`, preserved normal executable SHA-256
`0041225c40aa39b9f3408a5943a11aeb5830d9ca65ec47b797d81bdf050a7876`.
Candidate SHA-256 is
`66336865a2344eb0aa43ea8879d6825202e8a724a60bd8155cea6496d6f9d2f7`,
**5,408,992 bytes**, 32 bytes smaller. Its 1,014 ordinary build inputs are
frozen separately from the 944 integrated-check inputs. Build in the same
absolute isolated source directory with Rust 1.95.0/O3/ThinLTO/CGU1/System/unwind,
reuse the root target, and restore only the 1,011 original isolated inputs.
The production tree is never restored by the builder.

All agents and toolchain jobs end before collection. Compare reference then
candidate, followed by candidate then reference, with the original eight cases
and four memory endpoints: **32 paths per campaign**. Keep twenty retained
fresh children after three exclusions, the original fields, normal policies,
endpoint clocks, billion-unit allowance and Assimp 6.0.6 F32/F64 probes. All
original model and precision oracles pass. Changed work observations are
intentional; no model/precision oracle is relaxed.

Selected medians, microseconds:

| Memory endpoint | Round | Baozi reference | Baozi candidate | Assimp with candidate |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare | 1 | 34.6045 | 32.3125 | 4.9165 |
| OBJ1 Prepare | 2 | 32.2710 | 34.1875 | 5.2290 |
| STL1 Import | 1 | 62.4375 | 59.9790 | 14.8330 |
| STL1 Import | 2 | 64.0000 | 61.6460 | 15.6460 |
| GLB32 Import | 1 | 312.0625 | 291.5210 | 162.4585 |
| GLB32 Import | 2 | 308.5630 | 298.9375 | 169.8540 |
| Grid128 Pipeline | 1 | 10,254.8130 | 10,234.9580 | 8,607.2915 |
| Grid128 Pipeline | 2 | 10,258.2500 | 10,125.4580 | 8,484.5210 |
| OBJ16384 Extract | 1 | 41.6665 | 41.6670 | 184.5835 |
| OBJ16384 Extract | 2 | 41.4795 | 41.4170 | 178.6250 |

The [64-row export](2026-11-17-single-import-work-budget.csv) preserves every
median, IQR, ratio and delta. The established practical screen requires at
least one microsecond and a difference beyond both source IQRs in both rounds.
No path qualifies in either direction. IQR is sample dispersion, not a
confidence interval. Nominal reductions, four fewer rows and a smaller
executable are not established speedups.

This result does not explain or close OBJ1 Prepare's independent edit cost or
STL1's remaining first-use cost. The subsequent
[complete qualification](2026-11-17-single-import-work-qualification.md)
associates this same checked/measured source with accepted `01e64d42`,
including two complete110 rounds, five RSS cases and actual archives.
The original goal and 1.2x aspiration remain unmet. No push, PR or package
publication occurs.

Machine-local `single-import-work-20261117-*` preserves the initial red runs,
repairs, source freezes, checks, build identity/restoration and four ordinary
reports. Historical measurements retain their original contracts and source.
