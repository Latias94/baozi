# Read canonical list fields directly in the comparison consumer

The comparison consumer already accepts only Points and TriangleList. Its generic
`ListVertices`/`ListAttribute` expansion is unnecessary for that task. Read the public
`PrimitiveRef` indices and `AttributeRef` fields directly instead. Two complete ordinary
comparisons establish a repeatable improvement for GLB8 extraction in both IO modes,
with no repeatable regressions. This is a consumer improvement; parser and library
source are unchanged from `0da911d2783dc2e746f54e2e466204932f0bfe03`.

The remaining small first-import gap is still open. The current STL1 memory-import
medians are 88.583 / 89.3545 us against Assimp 14.5005 / 14.063 us. Neither this cleanup
nor the previous warm floating-write result resolves that fixed first-use cost.

## Locate the extraction work

An isolated diagnostic from `0da911d` clocks six coarse boundaries of the original
extraction body. A separate worker repeats that exact complete extraction on the same
immutable Scene, retaining independent owned outputs and destroying them normally.
Each child checks the first and last analytic observations, logical bytes and capacity
bytes. These checks are not a complete bit digest. Seven cases, three discarded and
twenty retained fresh children per worker produce 322 successful children. No system
CPU sampling was run for this extraction investigation.

Values are medians in microseconds. The clocks affect layout and execution. Their
medians must not be subtracted from the separate repetition worker to estimate an
exclusive removable cost.

| Case | Coarse-clock complete extraction | Directory | Reader selection | Draw allocation | Copy | World transforms | Placements | Separate-worker first | Separate-worker warm child median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| OBJ1 | 2.750 | 0.917 | 0.375 | 0.250 | 0.250 | 0.416 | 0.167 | 2.000 | 0.125 |
| Grid2 | 3.813 | 1.042 | 1.250 | 0.354 | 0.292 | 0.500 | 0.125 | 2.5205 | 0.167 |
| GLB1 | 3.687 | 1.000 | 1.229 | 0.271 | 0.292 | 0.417 | 0.166 | 2.4585 | 0.167 |
| GLB32 | 12.0625 | 1.167 | 2.313 | 3.270 | 1.187 | 0.396 | 1.042 | 8.9375 | 2.6665 |
| STL1 | 3.625 | 1.000 | 1.333 | 0.146 | 0.438 | 0.458 | 0.125 | 2.750 | 0.125 |
| PLY triangle1 | 3.6665 | 1.041 | 1.292 | 0.145 | 0.292 | 0.375 | 0.125 | 2.250 | 0.125 |
| F64 PLY | 3.292 | 0.959 | 1.230 | 0.145 | 0.229 | 0.416 | 0.167 | 2.250 | 0.125 |

The current public attribute view borrows stored rows; it does not replay central
validation. Small warm extraction is only 0.125–0.167 us in this worker. Its first-use
difference does not establish that a particular getter or world-query algorithm
accounts for the ordinary cold gap. The GLB family has one logical mesh with several
primitives and two instances; it does not exercise the multi-mesh `first_draw` HashMap.

## Scope and retained behavior

Only `tools/consumers/assets/src/comparison.rs` changes executable behavior. Field
selection borrows final `AttributeRef` values. Vertex sampling uses original indices
or corner ordinals, Corner sampling uses the corner ordinal, and Face sampling repeats
each face value for its actual list corners. Dense copying uses the public final
slice; sparse and default-backed attributes keep the public element access path.

The existing topology restriction, missing and ambiguous field errors, F32/F64
precision, detached output allocations and lifetime, source-width metadata, world
queries, placements, and clock endpoints remain. There is no fixture specialization,
cached output, format-specific parser route, prewarming, or omitted output. The
independent full-asset-buffer consumer is unchanged.

All 145 assets tests pass, with one existing skip. Strict Rust 1.95 all-target,
all-feature assets Clippy, consumer formatting and `git diff --check` pass. Existing
tests cover native bits, sparse/default fields, Face/Corner domains, multiple meshes,
output lifetime and error precedence. No implementation-mirroring test was added.

## Ordinary comparison

Both ordinary workers use Rust 1.95, O3, ThinLTO, one codegen unit, System allocation
and unwinding. The candidate's 610 release-source inputs are checked before and after
build. Assimp remains pinned to 6.0.6, commit
`a79ff6bbce54d3e01186a918dc6374ed55317426`, including the matched F64 control.
Builds, tests, diagnostics and timing are serial.

Each complete round covers the same 14 cases and 110 stage/IO paths, with three
discarded fresh children and twenty retained alternating engine pairs per path.
Reference then candidate order is reversed for round two. All existing semantic
and precision checks pass. A repeatable change must exceed both endpoint IQRs in
both rounds under the existing decision rule.

| GLB8 extraction, us | Round 1 reference | Round 1 candidate | Round 1 Assimp | Round 2 reference | Round 2 candidate | Round 2 Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| File | 5.2705 | 3.6250 | 2.0835 | 4.9995 | 3.8330 | 2.1250 |
| Memory | 4.9790 | 3.3540 | 1.7710 | 4.8335 | 3.6040 | 2.1250 |

These are the two repeatable gains, with zero repeatable regressions. Other small
nominal changes do not meet that rule. The preceding 14-path memory-extraction
comparison independently shows one repeatable gain, also GLB8, and no regressions.
The [220 paired rows](2026-11-14-direct-list-consumer-lanes.csv) retain every ordinary
median, IQR, concurrent Assimp control and delta.

The current complete comparisons also show why the remaining work needs separate
causes. These are candidate/Assimp absolute memory-path times, not warm-loop results:

| Case and stage, us | Round 1 Baozi | Round 1 Assimp | Round 2 Baozi | Round 2 Assimp |
| --- | ---: | ---: | ---: | ---: |
| STL1 import | 88.5830 | 14.5005 | 89.3545 | 14.0630 |
| STL1024 import | 127.7915 | 37.7080 | 105.0210 | 36.4375 |
| OBJ1 preparation | 47.0205 | 5.3750 | 49.3330 | 4.8960 |
| OBJ16384 import | 2391.3745 | 2392.6455 | 2402.9580 | 2331.0210 |
| OBJ16384 preparation | 939.4790 | 533.7500 | 943.9580 | 527.5000 |
| Grid128 import | 11178.8540 | 7773.5205 | 11225.1875 | 7699.8120 |
| GLB32 import | 364.6665 | 161.7500 | 324.6245 | 156.8960 |
| GLB32 extraction | 8.2710 | 5.9580 | 8.1455 | 5.8540 |
| F64 PLY import | 109.6250 | 131.7705 | 107.0835 | 124.5000 |

There are 51 / 50 paths above the 1.2 aspiration, with 49 common to both rounds.
There are 17 / 16 above the older 3x guard, with 16 common to both. These counts
are accounting, not completion criteria substituted for the actual times.

## Whole-process memory and identity

The same five selected fresh-child Darwin RSS observations give the following
medians in bytes. They do not establish a heap or memory-saving claim.

| Case | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,056,320 | 26,853,376 | 0.598 |
| Grid128 | 25,182,208 | 38,043,648 | 0.662 |
| GLB32 | 5,226,496 | 3,047,424 | 1.715 |
| F64 PLY | 3,997,696 | 4,472,832 | 0.894 |
| STL1024 | 4,292,608 | 2,818,048 | 1.523 |

Machine-local evidence under `target/review/format-depth-execution/` includes
`current-extract-attribution-build-manifest.json`,
`current-extract-observations/summary.json`, `direct-list-consumer-verification.json`,
`direct-list-consumer-source-inputs.json`,
`direct-list-consumer-candidate-build-manifest.json`,
`direct-list-consumer-complete-ordinary-summary.json`, its four complete raw reports,
and `direct-list-consumer-final-rss-summary.json` with its raw report.

Reference worker SHA-256:
`2ddb0c03f9bf37539e652529d5d5e098ca7ce277805ad7b388752b31ef0f1f9f`.
Candidate worker SHA-256:
`eae9745829e46208a0bb3f173b027bc0deb0715e16d15dd0f1304ec0bc108d5d`.

Keep the simpler direct consumer. Next inspect the remaining fixed construction
work against its actual allocation and ownership obligations and Assimp's final-array
construction. The session state cell has an existing stack-size purpose; removing
it without pricing current execution would repeat a rejected owner/layout search.
