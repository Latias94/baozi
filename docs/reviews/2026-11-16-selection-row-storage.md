# Combined selection-row storage: measured and withdrawn

The complete combined-row implementation removes the second descriptor allocation and
passes concrete behavior/consumer qualification. It has zero qualifying ordinary
improvements and one repeated GLB32 Extract increase, so it fails the predeclared
retention gate. Reverse only its saved 34-path patch; all 603 runtime and 936
qualification inputs again match accepted `cf5c0ab3`. No combined-row implementation,
v35 vocabulary, alternate backend or compatibility path remains in production.

## Implemented responsibility cut

The [plan](../plans/2026-11-16-selection-row-storage-plan.md) uses one Core-owned
selection allocation. Each row stores a captured borrowed `SceneGeometryReplacement`
and its `LocalMapping`. Postprocess projects the already completed numerical/origin
owners once into that allocation. Core's dependency checks, shape planning, final
writes, profile remapping and detached evidence read that same stored descriptor.
The iterator is consumed before preflight and never retained: this is not a lazy
provider with a new purity precondition. A changing mapper cannot change a request
between morph checks and writes. Inconsistent declared lengths reject without an
unadmitted push or Vec growth and preserve actual returned action prefixes.

Actual mapping and numerical owners, independent evidence, source relationships,
precision, final cancellation, generation and failed-edit source preservation stay.
Only the second borrowed-descriptor Vec, separate append region, mapping-only
initialization, their allocation/admission/drop lifecycle and synthetic historical
counts disappear. The proposed v35 vocabulary names the changed real work. Normal,
Tangent, triangulation and combined preparation share this common edit transport;
no format parser or numerical kernel changes. `SceneGeometryPlanStorage` uses
ordinary Vec-then-reservation field destruction after a final RAII cleanup, removing
its now unnecessary optional fields and custom take/drop protocol too.

Assimp 6.0.6 `GenVertexNormalsProcess::Execute` walks real mesh pointers and its
mesh routine fills the Normal buffer directly. Baozi's preservation on failed edits
and detached reports require staging and mappings, but not two separate transport
allocations. This source-level simplification was historically identified. The
new complete implementation and execution check do not make it a newly discovered
major latency cause.

## Ordinary comparison

Keep the original eight cases/four memory endpoints, twenty retained fresh children
per engine/path after three excluded warmups, source reference then candidate and
then candidate then reference. All four 32-path reports pass all original model/
precision oracles. Assimp stays pinned to 6.0.6, separate F32/F64 probes; Rust stays
1.95.0 O3/ThinLTO/CGU1/System/unwind. No clock, workload, selected fields, normal
policy or billion-unit work allowance changes. All agents/builds/tests/recorders
had ended before collection.

| Memory endpoint | Reference us R1 / R2 | Candidate us R1 / R2 | Candidate-side Assimp us R1 / R2 |
| --- | ---: | ---: | ---: |
| obj-repeated-1 prepare | 34.0205 / 32.6040 | 34.0000 / 33.1460 | 5.3335 / 5.4790 |
| stl-repeated-1 import | 69.2290 / 73.1250 | 80.2915 / 74.2295 | 16.4795 / 14.9790 |
| gltf-shared-32 import | 319.4375 / 325.5625 | 327.7290 / 312.8125 | 166.0835 / 167.7290 |
| gltf-shared-32 extract | 5.3125 / 5.1455 | 6.9375 / 6.8335 | 7.9580 / 7.8540 |
| obj-grid-128 pipeline | 10,298.6665 / 10,259.6665 | 10,235.2290 / 10,262.6870 | 8,631.8960 / 8,593.9795 |

The [64-row paired export](2026-11-16-selection-row-storage-paired.csv) retains all
medians/IQRs and each same-campaign Assimp value. The screening rule recorded before
collection retains a real architectural deletion only if no repeated increase of
at least 1 us exceeds both IQRs in both rounds. It permits a neutral latency result
without a speedup claim. It is descriptive, not a confidence interval.

There are zero qualifying gains and one qualifying increase: GLB32 Extract rises
1.6250/1.6880 us. Reference IQRs are 0.61425/0.66650 us; candidate IQRs are
0.52100/0.85475 us. OBJ1 Prepare is essentially unchanged; its deltas are -0.0205/
+0.5420 us within both IQRs. Other nominal differences do not pass the repeated
screen. The candidate `__text` shrinks 7,044 bytes, from 4,029,240 to 4,022,196;
its ordinary file grows 144 bytes. Static text reduction does not override the
observed regression or establish a speedup.

## Native follow-up: locate the unchanged Extract increase

Two different treatments now retain the same unchanged-source GLB32 Extract
regression; the [common-stage experiment](2026-11-16-borrowed-scene-construction.md)
had one too. Record exactly the existing accepted and rejected ordinary executables
on that original GLB32 memory endpoint. Do not rebuild them, change the source clock,
add a warmup or select another output. Each five-second Processor Trace recording
and target exits zero. Both original full/precision oracles pass; executable UUIDs
and actual function-start endpoint membership match, and both endpoint regions have
zero exported gaps. The rejected binary is historical treatment evidence, not
current production.

| Native single execution | Accepted reference | Rejected candidate |
| --- | ---: | ---: |
| Total user instructions | 58,771 | 64,896 |
| Main-image user instructions | 30,847 | 30,847 |
| System allocator-image instructions | 27,889 | 34,014 |
| Other system-image instructions | 35 | 35 |
| Code Page Cache Hits | 0 | 0 |
| Non-code Zero Fills | 1 | 3 |

All 6,125 additional instructions are in the same `libsystem_malloc` UUID. Every
main-image function's self instruction count is equal; original extract itself
has 11,438, DrawReader construction 7,104 and selected-stream copying 6,080 in
both. Most allocator work is below actual RawVec allocation entries. Main function
ranges retain their sizes/addresses, but contain changed linked bytes; do not
claim they are byte-identical. UUID/real addresses, rather than unresolved display
names, own these observations. Inclusive subtree counts overlap.

This locates the difference to actual allocator execution rather than new geometry
checks, descriptors or copy loops. It does not prove which earlier state or address
choice changed that allocator path, whether those extra two page fills account for
the ordinary delta, or that a different allocation policy improves the library.
Single instrumented durations/cycles are not ordinary latency distributions and
cannot be subtracted from them. Do not rerun the already closed MallocNanoZone
option experiment or add a benchmark-specific allocator warmup. The exact cause
of the allocator-state difference remains open. The retention decision is unchanged.

## Executed checks and source restoration

- Production all-feature Core/Import/Postprocess library check passes. Two earlier
  Postprocess borrow-check failures are preserved; a lexical candidate scope
  releases the selection before dropping prepared payloads and final completion.
- The first Core/Postprocess run has 1,084 passes and one newly added test failure:
  it queried a stopped execution after returning an error. Correct the test to
  inspect the actual returned prefix and re-admit the full scratch allowance
  before returning that error. The focused test passes. No production stop rule
  changes, and no pre-existing product test fails.
- Full workspace nextest passes 2,889/six existing skips; 29 doctests and strict
  workspace all-target/all-feature Clippy pass at freeze 1.
- After the one-file ordinary RAII cleanup, final Core/Postprocess nextest passes
  1,085/six skips and strict all-target/all-feature Clippy passes. Independent
  Assets passes 145/one skip, Scene passes ten including the external format,
  fuzz library passes sixteen, all fuzz bins check, and formatting passes.
- The bounded independent review finds zero concrete supported-path defects at
  freeze 1. Main's explicit one-file follow-up checks field-drop equivalence.
  Freeze 2 owns final behavior/consumer runs. Removing one unnecessary comment
  creates freeze 3 and rebuilds the **identical** `c1d30395` binary, with no
  executable change. All 936 final input hashes match before/after collection.

Before withdrawal, verify the original baseline HEAD, exact candidate hashes,
complete 34-path dirty set, empty index and saved patch SHA. Reverse only that
owned patch. All 603/936 accepted hashes and six previously deleted files match
again. Preserve every red receipt, all successful checks, the full candidate patch
and its executable as historical evidence. No candidate full 110-path/RSS/archive
qualification is claimed or required for a withdrawn treatment.

Accepted runtime remains `cf5c0ab3`, saved executable `33bbe7f1`; root target release
may still contain the rejected candidate and must not be used as current source.
Its [current complete qualification](2026-11-16-postprocess-outcomes-qualification.md)
retains three repeated over-3x identities and forty repeated over-1.2x identities.
The parent goal is active. A new source decision needs a causal question answered
by current execution; another marker deletion, static layout claim or pipeline
framework does not follow from this neutral construction result.

Machine-local `selection-row-storage-20261116-*` retains the exact complete patch,
all three source freezes and verification scopes, ordinary manifests/reports,
linked sizes, decision and restoration receipt. `selection-row-extract-cause-20261116-*`
retains actual trace/UUID/oracle/target-exit receipts, schema exports, endpoint and
per-function counts, caller range hashes and the allocator-image attribution.


## Subsequent decision with new identity evidence

The withdrawal above remains the historical decision under its recorded single-build
screen. The later [same-code control](2026-11-16-allocator-code-identity.md) and
[prespecified balanced source cohorts](2026-11-16-selection-row-identity-cohort.md)
add new evidence about executable-identity confounding. The explicit integration
plan reconsiders retention for the actual responsibility reduction, with no latency
or equivalence claim. It uses the original normal executable and preserves full
acceptance thresholds; it does not substitute a fast signed diagnostic worker.
