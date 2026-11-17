# Validate private triangulation results once

The shared polygon adapter repeated source admission and complete output validation
after its private kernel had already checked the same result. Remove that call.
The kernel retains every geometric and topology postcondition, bounded control and
source-corner mapping. This common change benefits OBJ and PLY polygon preparation.

Two reversed application comparisons show stable improvements on both many-polygon
inputs: 64 quads take 148/156 to 115.5/107 µs, and 64 concave rings take 489/488.5 to
320.5/317 µs. Original triangle controls do not enter this path. Their separate
GLB32 Extract regression and its native attribution remain explicit below.
The original first-use timing goal remains unmet.

The [plan](../plans/2026-11-18-single-polygon-postflight-plan.md) starts at accepted
`cbdb8a02`, normal binary `c5337688`. Candidate `9d69f8d3` uses the same ordinary
Rust 1.95/O3/ThinLTO/CGU1/System/unwind build and absolute isolated source directory.
The builder restores only that isolated overlay. No caller clock, allocator,
signing identity, field policy, normal policy or comparison input changes.

## Scope of the first-use investigation

Fresh source audits on accepted `cbdb8a02` find no complete repeated Node/Spatial
numeric proof and no repeated coordinate traversal for original OBJ1 Prepare.
That F32 Smooth/Preserve singleton evaluates one face and reads three position
tuples. A separate audit confirms that persistent physical accounts were already
removed; remaining synchronized storage enforces finite invocation budgets and
cleanup. None of those audits supplies a new deletion treatment.

One successful original STL1 memory Import trace per exact accepted executable
records 88,277 Baozi instructions versus 85,477 Assimp instructions, and 39 versus
three main-code fault pages. Original oracles, target exits, actual UUID/function
ranges and zero-gap checks pass. This is baseline `c5337688`, before the polygon
cut. Native counts and fault observations do not price ordinary elapsed time or
establish a complete cause of its remaining first-use difference. The concrete
polygon replay below is a separate shared responsibility exposed by those audits.

## The duplicate responsibility

`triangulate_polygon` projects and admits the ordered ring, clips it, then calls
`validate_projected_triangulation` from `finish`. That checker does not trust the
clipping links. It verifies triangle count, valid/distinct vertices, source winding
and nonzero area, complete corner coverage, area agreement, directed incidence,
Euler characteristic, output crossings/overlap/containment and disk connectivity.
Only afterward does the kernel translate validated ordinals to source identities.

The adapter immediately called `validate_polygon_triangulation` with those same
immutable positions, identities and unmodified triples. It projected and admitted
the same ring again, resolved each source identity back to its ordinal and called
the same complete output checker. The first admission already establishes that
identities are distinct, so the translation is an injective relabeling. Reversing
it establishes no new output fact.

Remove the adapter call/import. Make the standalone identity-resolving checker
private and `cfg(test)`: its hand-authored invalid candidates still exercise the
actual production postflight. No unchecked kernel, skip flag, inherited-proof
branch or compatibility entry is added. The kernel's math and checks are unchanged.
Adapter u32 narrowing, face offsets, Core origin/attribute qualification and atomic
publication remain. Scratch's final payload has no downstream consumer.

ADR 0013 now describes the current private-kernel boundary and one postflight.
The old external-backend admission record remains historical. The local Assimp
6.0.6 reference, `code/PostProcessing/TriangulateProcess.cpp`, is useful for
separating sizing and triangulation ownership; Baozi retains its stronger
conservative source and output contract.

An independent bounded correctness review finds zero defects in this cut. It
checks identity translation, every retained postcondition, scratch consumers,
work/control propagation and failed-edit atomicity. Its full source-only receipt
is separate from the parent's execution results. No tests are deleted or changed.
All Baozi-owned contracts stay `v1`; observed action totals shrink with actual work.

## Existing application endpoint and absolute results

Use the existing normal Assets application executable, with
`--normal-intent preserve --assume-standard-space`. Its unmodified
`postprocess_micros` clock includes preparation, reports and the unchanged space
conversion. These are whole application preparation values, not isolated kernel
latency or new Assimp comparisons.

Four deterministic original OBJ inputs contain one mesh/draw/instance, distinct
source vertices and either one or 64 quad/concave faces. Independent expected
vertex counts and reflected/scaled bounds derive from the generated source
coordinates and the consumer's declared coordinate conversion. Each run checks
those facts, two changed operations, one geometry reconstruction and the existing
work contract. All exposed non-time/non-work summary fields agree across sources
and samples, including the reported maximum invocation peak. No complete-buffer
digest or isolated heap-saving claim is made; public domain/precision tests
separately exercise exact values and origins.

Round one runs reference then candidate. Round two reverses source and case order.
Each case/source/round retains twenty fresh children after three excluded warmups.
All 368 children succeed, including 320 retained samples. Agents, toolchains, tests
and recorders end before collection. The first characterization attempt used an
incorrect unqualified format ID; the preserved successful output identified the
actual registered `org.baozi.obj`, and all four corrected characterization calls
pass. That assertion mistake changes no source or input.

Microseconds, round one / round two:

| Application input | Reference | Candidate | Completed actions, reference → candidate |
| --- | ---: | ---: | ---: |
| One quad | 33.0 / 34.0 | 34.0 / 32.0 | 328 → 224 |
| 64 quads | 148.0 / 156.0 | 115.5 / 107.0 | 18,031 → 11,375 |
| One concave ring | 40.5 / 47.5 | 36.5 / 37.0 | 1,055 → 673 |
| 64 concave rings | 489.0 / 488.5 | 320.5 / 317.0 | 64,559 → 40,111 |

For 64 quads the reductions are 32.5/49 µs, 21.96/31.41%; respective reference IQRs
are 9.25/17.25 µs and candidate IQRs 12.5/10.75 µs. For 64 concave rings the reductions
are 168.5/171.5 µs, 34.46/35.11%; reference IQRs are 14/45.5 µs and candidate IQRs 24.5/18 µs.
Both changes exceed one microsecond and both sides' IQR in both rounds.
Neither single-face case qualifies in both rounds.

The action deltas are exactly 104 per quad and 382 per concave ring: 6,656 and 24,448
for their 64-face inputs. No substitute work charges are introduced.
The [eight-row export](2026-11-18-single-polygon-postflight-application.csv)
retains all medians, IQRs, percentages and action counts.

## Original control regression and actual attribution

Both reversed original 32 memory comparisons pass every original model/precision
oracle. They establish zero qualifying stable gains and one stable regression:
GLB32 Extract 5.5000/5.6665 to 6.7705/6.7705 µs, increases of 1.2705/1.1040 µs.
The [64-row export](2026-11-18-single-polygon-postflight-controls.csv) retains
all absolute values and spread. The polygon path is inactive in this endpoint.

Before retaining the cut, record one original GLB32 memory Extract per exact
normal executable using the existing bounded Processor Trace route. Both
recordings, original oracles, target exits, UUID/function-start qualification and
zero-gap checks pass. No retry, allocator flag, re-signing or layout treatment
is used.

| Diagnostic observation | Reference | Candidate |
| --- | ---: | ---: |
| Total instructions | 63,058 | 63,460 |
| Main-executable instructions, including stubs | 30,831 | 30,831 |
| Mapped main-text instructions | 30,525 | 30,525 |
| System allocator instructions | 32,175 | 32,577 |
| Main code faults | 0 | 0 |
| Zero Fill events | 2 | 2 |

Every mapped application function has identical self-instruction counts.
The net 402 additional instructions belong to the same
`libsystem_malloc.dylib` UUID, `22C6E10E-C6CC-3475-BDE0-270D72950E6A`.
Its actual current changes include `mfm_alloc` 9,809→10,621,
`_xzm_xzone_malloc_tiny` 4,117→3,772 and `__mfm_free_block` 2,800→3,000.
UUID/load-address matching permits reuse of the already verified host symbol map.
Other external-image instruction changes cancel.

Extract's entry address and 6,956-byte function range match, but its byte hashes
differ. This is not a claim that these are identical-machine-code programs.
The [prior signature-only control](2026-11-16-allocator-code-identity.md) already
establishes an allocator identity confound on this host. Current evidence
independently locates changed allocation execution without added extraction
algorithm work or new code faults. It supports that explanation; one native pair
does not price the full ordinary 1.2705/1.104 µs difference or prove equivalence.
Keep the ordinary regression visible.

Retain the complete redundancy deletion for its verified intended-workload gains
and simpler ownership, with this bounded control attribution. No allocator
workaround or favorable executable identity is selected.

## Final current-source qualification

Rust 1.95 passes PostProcess 361/two existing skips, both public facade domain tests,
workspace 2,934/six existing skips, 29 doctests, strict workspace all-target/
all-feature Clippy, fmt/diff, Assets 145/one existing skip, Scene ten and fuzz 16/all
binaries. Actual package rehearsal passes twelve extracted-package configurations,
independent-format eight and direct glTF eight/one existing export-only ignore.
Ten actual archives match 616 Rust members and ten README files. No new sanitizer,
external official-validator, other-platform or release qualification is claimed.

Both subsequent original 14-case/110-path rounds pass all oracles. These are current
absolute performance observations, separate from the treatment's paired gains:

| Original endpoint, microseconds R1 / R2 | Baozi | Assimp 6.0.6 |
| --- | ---: | ---: |
| OBJ1 Prepare, file | 31.2080 / 30.7705 | 5.4580 / 4.8540 |
| OBJ1 Prepare, memory | 33.8755 / 32.1040 | 5.5625 / 4.6670 |
| STL1 Import, memory | 67.4995 / 62.5625 | 15.0205 / 14.2705 |
| GLB32 Import, memory | 283.6045 / 291.7710 | 160.1040 / 163.6460 |
| GLB32 Extract, memory | 6.5420 / 6.6035 | 7.8540 / 7.8335 |
| Grid128 Pipeline, memory | 10,554.7500 / 10,515.6045 | 8,516.4160 / 8,440.7705 |
| OBJ16384 Extract, memory | 42.0415 / 42.1045 | 179.7290 / 183.5005 |

Rounds one/two have 58/56 paths faster than Assimp and 43/44 above 1.2, with 43 repeated.
The same three exceed 3 in both: OBJ1 Prepare file/memory and STL1 memory Import.
The [220-row export](2026-11-18-single-polygon-postflight-complete-lanes.csv)
retains all medians, IQRs and ratios. No first-use timing-goal completion follows.

The unchanged five-case Darwin whole-child peak method retains three successful
children per engine, no warmups and the original Pipeline endpoint. MiB:

| Input | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.969 | 25.641 | 0.584 |
| Grid128 | 24.281 | 36.297 | 0.669 |
| GLB32 | 4.656 | 2.906 | 1.602 |
| PLY F64 neighbors | 3.578 | 4.266 | 0.839 |
| STL1024 | 3.672 | 2.688 | 1.366 |

All five pass 3x; GLB32 and STL1024 remain above 1.2.
The [RSS export](2026-11-18-single-polygon-postflight-rss.csv) retains bytes.
These peaks do not attribute a process-memory saving to deleting a geometric pass.

| Exact ordinary executable | SHA-256 |
| --- | --- |
| Reference | `c5337688611ada36fa61f2dd81c56af111c587069ce377c4afd2b46a3045f77b` |
| Candidate | `9d69f8d3fdfddfc3f31c87444043d9b3d851162f8351d8afb305639f0b4afbb5` |

Machine-local `actual-actions-stl-native-20261118-*`,
`single-polygon-postflight-20261118-*` and
`polygon-extract-native-20261118-*` retain frozen inputs, actual build/restoration,
failed/corrected characterization, review, all executions and native attribution.
All 605 runtime/1,070 qualification inputs remain unchanged through final checks.
Parent U9 and the original timing goal remain active. No push, PR or upload occurs.
