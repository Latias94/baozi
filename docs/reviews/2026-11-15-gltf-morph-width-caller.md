# Consume the existing morph width in source association

One format-local repeated responsibility exists in the current glTF path: source-origin
association recomputes a selected mesh's morph width after preflight has already established
and retained the same width. A precise child clock shows only about 0.167 us for GLB32.
This is not an explanation of its approximately 160-us ordinary Import difference.

Use the existing immutable `MorphContracts` entry at its original source-mesh index. Keep one
real admitted lookup and a typed format failure if an allegedly selected mesh has no prepared
contract. Retain the required pre-I/O checks, actual morph writes, every source-origin write,
selection order, final Core checks and terminal/control behavior. No cache, new representation,
shared-Core interface or persistent proof is added.

## What the current reader found

The independent bounded analysis follows the actual GLB32 input and current parser,
normalized descriptors, source inventory, association and submission. It compares pinned
Assimp 6.0.6 and searches existing reports before selecting this one local cut. It identifies
one unpriced duplicate, rather than attributing every preflight or source step to redundancy.
The parser already writes typed declarations directly; the old generic JSON index, source
closure expansion, whole numeric staging and persistent per-binding decoder state are absent.

Actual GLB32 has 32 primitives, two instances, four Accessors and 96 Attribute uses. Three
attribute bindings and one index binding are reused. Final numerical output still contains
768 F32 scalars and 96 U32 indices. It has no morph targets, names, extras, materials, sparse
streams, skins or animation; its implicit default material remains actual output.

`morph::preflight` checks selected target widths before dependency I/O and stores `Some(0)`
at the original mesh index. The morph writer already consumes this fact. Later association
calls `target_count` again to decide how many MorphDefinition origins to emit, repeating
all 32 width checks merely to emit zero such rows. It can read the existing width while
leaving all 32 Primitive origins and 96 direct Attribute origins intact.

Assimp also writes each primitive's final arrays despite shared Accessors. Its typed object
retrieval reuses already interpreted declarations; it supplies no reason to repeat this
specific source-shape check after private preparation. This observation does not make every
Baozi source check redundant or explain common OBJ/STL first-use costs.

## Price the exact second call

Starting from runtime `2ab9bbc`, add one coarse interval around the association call only,
not around the shared `target_count` helper or required preflight. Use an isolated source
overlay and the existing public Import caller, request, clock and analytical/precision
validator. No per-primitive clocks or production instrumentation remain.

Observe GLB1 and GLB32 in 23 fresh children each, with three complete imports per child.
Exclude the first three children per case and retain twenty, keeping first, second and third
imports separate in the same executable. The repeated caller prints calls in order `[1,2,0]`;
the collector maps that to actual call positions. All 138 complete import validations pass.
The [138-row export](2026-11-15-gltf-morph-width-caller.csv) retains excluded and retained
observations, child times and same-call enclosing residuals.

Microseconds; twenty retained observations per row:

| Case / actual call | Complete Import median | Second width scan median | Width scan IQR |
| --- | ---: | ---: | ---: |
| GLB1 / first | 172.4995 | 0.0420 | 0.00025 |
| GLB1 / second | 59.2915 | 0.0205 | 0.04125 |
| GLB1 / third | 50.6250 | 0.0410 | 0.04200 |
| GLB32 / first | 257.3330 | 0.1670 | 0.04200 |
| GLB32 / second | 143.1875 | 0.1670 | 0.04100 |
| GLB32 / third | 127.4795 | 0.1670 | 0.04100 |

Some one-primitive intervals observe zero at the clock's resolution. The first collector
incorrectly required a positive duration and stopped on the first child's third observation.
Retain its original raw output. Correct that assertion to allow zero, then collect a distinct
complete observation directory without overwriting the rejected attempt. No observation is
clamped, padded or dropped for being short.

The first diagnostic build also required an explicit `Result<comparison::Measurement>`
annotation after adding repeated calls; the compiler ambiguity and successful retry remain.
Every expected local artifact is actually rebuilt. Diagnostic executable SHA-256:
`87317b87a394328a1e937b7587463879abf92e086e5043ca963e3cf0e15ea0e4`.
All builds/collection run serially with agents closed; restore only the owned isolated overlay.

This child interval is an upper bound on a potential saving because one real contract lookup
and its admission remain. It is far smaller than the ordinary gap and its 73–81-us IQRs.
No new full timing campaign or speedup claim follows this local deletion. Use current
attribution before selecting another format or common architectural treatment.

## Qualified local deletion

The retained runtime change touches only `parser/morph.rs` and
`parser/source_profile.rs`. A format-private `selected_mesh_width(source_index)` projects
the existing immutable selected contract. Association admits one lookup and uses that
original source index; it does not silently default missing state to zero. Required
`target_count` calls in preflight and animation remain. There is no additional traversal,
storage, public API or changed source inventory.

All 540 glTF all-feature nextest tests pass, including malformed morphs before sidecar I/O,
unselected morph payloads, cancellation prefixes and direct origins across morph/skin/animation
domains. Strict all-target/all-feature glTF Clippy and workspace fmt pass. Six complete ordinary
caller observations for GLB1/8/32 match every non-time output against `2ab9bbc`, including
values, bounds, placements, source/output precision and consumed work.

The unchanged consumer reports consumed WorkUnits. Parser admission affects attempted work,
so the first characterization's expectation of fewer consumed units was incorrect. Preserve
that failed assertion and raw observations; correct the measurement interpretation, not the
runtime. Consumed values remain 363 / 689 / 1,806 for GLB1 / 8 / 32.

Then measure the public exact work-budget frontier for both executables, requiring every denial
to be an actual WorkUnits rejection. Recheck success at the minimum and rejection one unit
below. All 124 complete success/denial observations satisfy those conditions:

| Case | Before minimum WorkUnits | After minimum WorkUnits | Attempted admissions removed |
| --- | ---: | ---: | ---: |
| GLB1 | 1,430 | 1,430 | 0 |
| GLB8 | 2,902 | 2,895 | 7 |
| GLB32 | 8,044 | 8,013 | 31 |

These are actual observed boundaries, not synthetic completed-action reductions. Removing
obsolete attempts changes old interruption ordinals naturally; it preserves exact remaining
limits, control causes and actual source failure behavior. No dummy charges replace the scan.
The current characterization executable is
`d8b39dfb5e2f785acb2ec5ce0b5611b6209adb6cce767bd19d870aca33156e10`.
It is used for values and budget boundaries only, not an ordinary timing comparison.

The full 110-path/RSS and archive checkpoint remains the preceding primitive-local runtime.
This bounded deletion does not repeat those campaigns or claim a new complete qualification.
The original goal stays active. Machine-local `gltf-morph-width-caller-20261115-*` and
`gltf-morph-width-reuse-20261115-*` preserve source/build identities, all original failures,
138 locating observations, six matching outputs, exact frontier observations and test/lint/fmt
receipts. No compiler flags, dependency, public source-scope policy or package publication changes.
