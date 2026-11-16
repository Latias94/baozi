# Current discovery-binding source: complete qualification

Current runtime `39bda1893919b835a3e24fff3a7410e8e4ec1e00`, normal executable
`ae5f1b8b03aa682f8ffeb237387d99d027ec586dd933c9d325f7d0cd087cea9f`,
passes every original model/precision oracle in two full 110-path rounds.
Three identities exceed 3x in both rounds: OBJ1 Prepare file/memory and STL1
Import memory. All five same-method whole-child RSS cases pass 3x. New actual
archives and public consumer rehearsals pass. The parent performance goal remains
unachieved; no threshold or product requirement changes.

## Original complete timing method

Use all fourteen cases and 110 paths, twenty fresh retained children per
engine/path after three excluded warmups, original engine alternation, endpoint
clocks, fields, normal policy, billion-unit work allowance and F32/F64 oracles.
Compiler/profile remains Rust 1.95.0 O3/ThinLTO/CGU1/System/unwind. Assimp remains
6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`. Source/binary hashes match
before/after both timing rounds and subsequent RSS. All builds, tests, package
jobs, native recorders and agents end before collection.

The [220-row export](2026-11-16-prepare-discovery-binding-complete.csv) keeps
absolute medians/IQRs and ratios for every original identity.

| Endpoint | Baozi us R1 / R2 | Assimp us R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare file | 35.3750 / 35.6665 | 5.7085 / 5.4795 | 6.197 / 6.509 |
| OBJ1 Prepare memory | 37.1040 / 34.5000 | 5.1870 / 4.9790 | 7.153 / 6.929 |
| STL1 Import memory | 71.0835 / 74.1040 | 15.5420 / 17.6455 | 4.574 / 4.200 |
| STL1 Pipeline memory | 101.7290 / 102.2920 | 36.6880 / 39.2920 | 2.773 / 2.603 |
| GLB32 Import memory | 316.4580 / 308.6455 | 169.7920 / 166.1245 | 1.864 / 1.858 |
| GLB32 Extract memory | 5.7915 / 5.9790 | 7.8955 / 7.8545 | 0.734 / 0.761 |
| Grid128 Pipeline memory | 10,243.9375 / 10,099.9375 | 8,581.2500 / 8,545.3125 | 1.194 / 1.182 |
| OBJ16384 Import memory | 2,355.8335 / 2,363.8745 | 2,441.0835 / 2,445.0210 | 0.965 / 0.967 |

Each round has three above 3x, all repeating. Above 1.2x there are 41/40 paths,
39 repeating. This is current absolute qualification, not source-to-source
attribution: do not subtract medians from a prior qualification collected at a
different time. The separate
[two-source comparison](2026-11-16-prepare-discovery-binding.md) has zero qualifying
gains/regressions and makes no latency or equivalence claim. The independently
justified discovery and alias simplifications remain distinct from a repair of
the principal cold-call gap.

## Whole-child memory

After timing, use the unchanged five-case Darwin pipeline/memory method with
three fresh children per engine/case and `/usr/bin/time -l` for both engines.
Every original oracle passes. The
[five-row export](2026-11-16-prepare-discovery-binding-rss.csv) retains byte
medians and IQRs; these are whole-child RSS, not ledger capacities or heap-only
stage peaks.

| Case | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.0625 | 25.6406 | 0.587 |
| Grid128 | 24.3750 | 36.2969 | 0.672 |
| GLB32 | 4.7969 | 2.9219 | 1.642 |
| PLY F64 neighbors | 3.6562 | 4.2344 | 0.863 |
| STL1024 | 3.7656 | 2.6875 | 1.401 |

All five are below 3x; GLB32 and STL1024 remain above 1.2x. No paired memory
improvement is attributed to either source simplification.

## Exact source, behavior and actual packages

All 936 qualification and 603 runtime inputs match committed `39bda189` blobs.
Its final private optional-discovery representation passes workspace 2,892/six
skips, strict workspace all-target/all-feature Clippy, Assets 145/one skip,
Scene ten, fuzz library sixteen/all bins and fmt. Twenty-nine doctests pass at
the preceding bespoke-result snapshot. The
[implementation report](2026-11-16-prepare-discovery-binding.md) preserves those
scopes and the actual compile/test corrections rather than relabelling old runs.
The numerical kernels and format producers remain unchanged.

Current offline package rehearsal creates ten real archives. Their member sets
and bytes match all 440 expected Rust source members. Twelve feature consumer
configurations build and execute, independent format tests pass eight against
the extracted artifacts, and direct glTF conformance passes eight with its
existing export-only ignore. No historical package bytes substitute for these
results. There is no registry upload, PR, push or package publication.

Existing product/extension completion audits still apply to unchanged format
producers. Current real tests/consumers cover source domains/precision, detached
results, final-generation navigation, dependency authority and failure/cancellation
preservation. The new operation handoff does not add a format or compatibility
backend. R10/U9 remains open on the explicitly recorded three timing failures,
and the 1.2x aspiration remains unmet on 39 repeated identities.

Local `prepare-discovery-binding-20261116-*` retains the normal executable/source
association, four source-comparison reports, two complete timing reports and RSS.
`prepare-discovery-binding-final-20261116-*` retains the committed source freeze,
new package rehearsal, exact archive check and combined qualification receipt.
All collection/package sessions are terminal and all agents are closed.

## Subsequent current-source native observation

Processor Trace is enabled and successfully records the same current `ae5f1b8b`
STL1 memory Import. Recorder and target exit zero, the original model/precision
oracle passes, image UUID and actual endpoint function range match, and the
endpoint has no exported trace gaps. It exports 102,848 user instructions,
65,445 main-image instructions including stubs, and 64,560 instructions mapped
inside actual main `__TEXT,__text` function ranges. There are 43 main code-page
faults, three constant-page faults and five zero fills. Page size is 16 KiB.

The materialization subtree includes 53,029 instructions; format selection
includes 11,769, the construction head 15,352 and tail 16,808. These trees overlap
and do not price removable work. This remains distributed first-use/construction
evidence rather than a newly dominant validation pass. Instrumented elapsed time
is ineligible for the ordinary table above. No production change or speedup
follows from these counts.

The subsequent current OBJ1 Prepare recording reaches target exit but stalls
during recorder finalization. The bounded attempt is terminated, has no accepted
export and is not retried. It supplies no current OBJ instruction or page result.
Local `current-discovery-binding-20261116-*` retains both recording outcomes,
the successful STL export, address-qualified self/subtree attribution and original
worker oracle. The preceding complete timing/package qualification stays valid.
