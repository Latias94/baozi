# Borrowed common Scene construction: rejected ordinary experiment

The complete common-stage borrowing replacement passed its concrete behavior checks,
but it failed its predeclared ordinary retention gate. There are zero qualifying
Import/Pipeline improvements and one repeated GLB32 Extract regression. The exact
five-file source patch is withdrawn; all 603 runtime inputs and all 936 qualification
inputs again match accepted runtime `cf5c0ab3a39eaf976755e7e68ae807a573d8ba48`.
No candidate implementation, compatibility route or empty-domain initializer remains.

## Actual scope and decision

The [bounded plan](../plans/2026-11-16-borrowed-scene-construction-plan.md) replaced
owned `SceneHead`/`SceneGeometryOutput` interchange with one opaque pending construction.
The two existing source-error-independent Import forwards borrowed that same object
and returned unit. Plain final fields preceded the single optional real node compiler
in destruction order; the original pending-output reservation remained outside the
callback. Domain order, original numerical source error, factories, budgets, control,
semantic detail, Validate/DraftBuilt, central relations and consuming publication
were unchanged. No new executor, allocation arena, per-domain readiness flags or
alternate writer was introduced.

Assimp `code/Common/BaseImporter.cpp:123` owns one fresh `aiScene` while its loader
fills fields. That is an architectural precedent for the candidate, not evidence
that the same representation makes Rust output smaller or faster. The Rust candidate
needed private empty fields and replacement cleanup. Its empty initializer adds
maintenance; the plan therefore required an affected Import/Pipeline reduction of
at least 1 us beyond both endpoint IQRs in both reversed rounds, with no equally
qualifying repeated increase. This descriptive screen is not a confidence interval.
The gate was recorded before collection.

## Ordinary results

Use the original eight cases and four memory endpoints, twenty retained fresh children
per engine/path after three excluded warmups. Run reference then candidate, followed
by candidate then reference. Retain the original model/precision oracles, F32/F64
Assimp 6.0.6 controls, workload, fields, normal policy, billion-unit work allowance,
clock and Rust 1.95.0 O3/ThinLTO/CGU1/System/unwind profile. All agents, builds, tests
and native recorders had ended. All four 32-path reports pass every original oracle.

| Memory endpoint | Reference us R1 / R2 | Candidate us R1 / R2 | Candidate-side Assimp us R1 / R2 |
| --- | ---: | ---: | ---: |
| obj-repeated-1 prepare | 33.4380 / 30.8120 | 30.7085 / 30.5625 | 4.8540 / 5.6245 |
| stl-repeated-1 import | 88.3330 / 72.1665 | 70.8330 / 72.5620 | 15.8535 / 15.6465 |
| gltf-shared-32 import | 297.1040 / 310.4790 | 299.7295 / 320.1040 | 160.7500 / 159.7920 |
| gltf-shared-32 extract | 4.8545 / 5.0835 | 6.3130 / 6.6250 | 7.8750 / 7.9790 |
| obj-grid-128 pipeline | 9,685.9790 / 10,241.8335 | 9,613.4585 / 10,247.0000 | 8,150.6250 / 8,689.3125 |

The [64-row paired export](2026-11-16-borrowed-scene-construction-paired.csv) retains
all medians, IQRs, same-campaign Assimp values, deltas and descriptive flags. Zero
paths improve under the declared screen; GLB32 Extract is the sole qualifying
increase. Its reference IQRs are 0.6452 / 0.7290 us;
candidate IQRs are 0.4790 / 0.6460 us. Its extraction implementation was unchanged.
The mechanism of that increase is unassigned; it is retained as an observed candidate
regression, not attributed to an invented copy or destructor. STL1's first-round
nominal reduction neither exceeds both IQRs nor repeats in the second round. It
cannot support a speedup claim. No added native capture or layout/inlining treatment
was used to rescue this experiment.

## Linked output, behavior and cleanup

Ordinary `__text` grows from 4,029,240 to 4,033,084 bytes (+3,844). The concrete
head grows from 11,276 to 11,508 bytes; the tail shrinks from 14,016 to 13,072.
The three same-symbol materialize instances each grow from 26,260 to 27,460 bytes.
These static ranges include compiler transformations and are not executed cost or
additive time savings. Aggregate return destinations and stack traffic in baseline
ARM64 output do not establish avoidable copying; changing their source signatures
did not compact the whole emitted construction route.

Core/Import all-target/all-feature check passes; their full nextest run passes
1,193 tests with four existing skips. Strict all-target/all-feature Core/Import
Clippy, formatting and the ordinary release build pass. A bounded independent
correctness review found no actionable supported-path defect after tracing actual
dependencies, failure cleanup, compiler lifetime, source errors and publication.
Its evidence is static; actual command receipts provide the executed checks. No
candidate full-workspace, full 110-path, RSS or archive qualification is claimed.

Before withdrawing, verify the exact owned patch hash, unchanged baseline HEAD,
all candidate inputs and the complete five-path dirty set. Reverse only that patch,
then verify all original 603/936 accepted hashes and the six already removed legacy
files. The working production tree is identical to the accepted source. Consequently
the [existing complete qualification](2026-11-16-postprocess-outcomes-qualification.md)
remains current: three repeated paths exceed 3x; forty repeat above 1.2x. The parent
goal is active. Root `target/release` may contain the retired candidate; use the
saved accepted `33bbe7f1` probe for subsequent evidence.

## Design lesson and next bounded question

A source-level move or a mature project's mutation style is not itself a priced
redundancy. Preserve Rust's efficient owned return where the alternative needs
empty fields and adds emitted cleanup without an ordinary benefit. This trial
closes this particular common-stage mutable-root replacement; marker deletion,
extra inline/cold controls and a broader service-object framework do not follow.

The separately completed replacement-table audit identifies an existing unpriced
transport seam: prepared rows already own their payloads, while a second Vec holds
only borrowed descriptors. It also demonstrates that an unrestricted stateful lazy
mapper could change choices between dependency checks and writes. A future complete
cut must preserve one stable checked selection, rather than silently adding callback
purity as a hidden precondition. No implementation or performance conclusion for
that separate question is included here.

Machine-local `borrowed-scene-construction-20261116-*` records the exact owned patch,
603 frozen inputs, build manifests/SHAs, verification, linked ranges, all four ordinary
reports, decision and restored-source check. The independent static reports remain
under `.git/baozi-review/format-depth-execution/`.
