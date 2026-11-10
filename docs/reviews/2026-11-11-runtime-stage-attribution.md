# Runtime stage attribution after the concrete Scene cutover

This diagnoses the runtime committed as `33a93ec`. The
[concrete-runtime checkpoint](2026-11-11-concrete-scene-runtime.md) records ordinary performance
and correctness. The measurements below locate costs; they are instrumented diagnostics and do
not replace that checkpoint's uninstrumented fresh-process comparison.

## Method

An isolated copy adds 43 temporary caller spans around the existing public asset-consumer
pipeline, with actual dynamic nesting for exclusive-time subtraction. Six existing corpus cases
each run three discarded fresh children and 20 retained fresh children. No build, test or native
sampler runs concurrently. Only the diagnostic clock and thread-local marker are prewarmed.
The library operations themselves are not prewarmed in these stage captures.

The endpoint still imports the real bytes, prepares the selected primitives, copies the selected
arrays and placements, and drops the original Scene/report before pipeline timing ends. Format
parsers, authoring, actual table validation, work/storage limits, evidence and publication remain
active. Markers and temporary internal dependency edges exist only in the isolated diagnostic
source; no instrumentation enters the product commit.

Raw per-child records, executable hash and exact diagnostic source deltas are machine-local:
`target/review/format-depth-execution/current-stage-attribution-v2/` and
`.git/baozi-review/format-depth-execution/current-stage-attribution/v2-source-delta/`.
Each value below is a median in microseconds. Medians of children do not necessarily add exactly;
an inclusive parent must not be added to its children. Different code layout and marker overhead
mean endpoint totals must not be interpreted as new ordinary performance wins.

## Fresh import

The import endpoint excludes importer/plan creation and preloaded file acquisition.

| Disjoint import stage | STL, one triangle | GLB, one shared mesh |
| --- | ---: | ---: |
| Bootstrap | 11.5 | 11.2 |
| Entry, binding and session attachment | 31.5 | 30.8 |
| Primary snapshot binding | 8.7 | 8.6 |
| Format selection | 15.7 | 16.5 |
| Parser invocation, including authoring and construction | 124.0 | 370.1 |
| Terminal publication/evidence | 15.3 | 14.3 |
| Remaining endpoint work | 6.8 | 6.4 |
| **Inclusive import endpoint** | **212.9** | **459.5** |

The 21.0 / 20.3 us session-attachment calls are children of the entry row, not another stage.
Importer/plan setup outside this endpoint is 36.8 / 34.3 us.

The parser invocation contains the following separate paths:

| Parser/construction stage, exclusive where nested | STL | GLB |
| --- | ---: | ---: |
| Format work and parser/authoring-call setup not in named children | 27.8 | 32.8 |
| JSON structural admission | — | 42.7 |
| Document decoding | — | 41.7 |
| Document preflight, resource closure and buffers | — | 63.5 |
| Format normalization | — | 80.0 |
| Common authoring completion outside submission | 12.2 | 3.0 |
| Submission outside the four construction stages below | 19.8 | 19.1 |
| Source semantic preflight | 30.4 | 33.4 |
| Storage/validation planning | 3.3 | 3.2 |
| Actual typed table materialization | 25.1 | 30.2 |
| Actual retained-table central validation | 6.2 | 19.9 |

Inclusive authoring completion is 96.4 / 109.9 us, and inclusive Scene submission is
84.0 / 106.7 us. Neither is an additional cost to add to these exclusive rows.

STL's scalar decoder is not established as the dominant cost. Its complete parser invocation
already includes roughly 96 us of common authoring/construction. glTF additionally has about
228 us in the four named JSON/document/normalization paths. Calling all parser-inclusive time
"decoding" would misattribute the shared Scene/runtime work.

## A real changed selected operation

Both OBJ cases generate missing normals through the actual public preparation transaction.

| Preparation stage | One face | 1,024 repeated faces |
| --- | ---: | ---: |
| Read-only effect discovery | 1.5 | 1.6 |
| Runtime policy/plan | 2.9 | 3.0 |
| Startup binding | 7.8 | 7.6 |
| Input preparation and scratch outside the numeric kernel | 20.5 | 30.6 |
| **Actual normal numeric kernel** | **3.3** | **63.8** |
| Attach operation | 10.4 | 10.5 |
| Replacement staging | 2.8 | 2.8 |
| Publication assembly | 5.4 | 5.6 |
| Core build, inclusive | 71.6 | 88.8 |
| Publish, inclusive | 15.6 | 15.8 |
| Report and one Scene swap | 1.8 | 1.8 |
| Remaining endpoint work | 7.9 | 8.3 |
| **Preparation endpoint** | **151.4** | **241.5** |

The one-face core build further separates into source/edit planning 16.3 us; actual table
construction/sharing 26.0 us; actual table validation 11.8 us; evidence writes 8.5 us; evidence
closure 1.0 us; and 6.8 us of call/setup work. Retaining the edited profile accounts for
10.8 us inside the 26.0 us table stage. Final control/destination qualification costs 3.5 us and
commit costs 10.4 us inside publish. Generation reservation is below this capture's useful
resolution; it is not a measured hotspot.

Thus the one-face kernel is about 2.2% of preparation, compared with about 26.4% for 1,024 faces.
The small operation's principal cost lies outside numeric computation. Those other stages include
real ownership, copying, validation and cancellation obligations; the table does not establish
that all non-kernel work is redundant.

## First use versus subsequent actual operations

A separate diagnostic runs 33 complete public pipelines in each fresh child, creating new
importers, imports and operations each time. Four fresh children per case provide four first
observations and 128 subsequent observations. This does not clone or reuse an imported Scene.
The output is retained only for its real lifetime, then dropped before the next iteration.

| Actual operation | First-call median | Subsequent median |
| --- | ---: | ---: |
| STL import | 218.6 us | 40.6 us |
| GLB import | 554.4 us | 136.5 us |
| One-face OBJ preparation | 154.9 us | 18.1 us |
| Its numeric kernel | 3.4 us | 0.5 us |
| Its core build | 72.7 us | 8.9 us |
| Its publication | 16.8 us | 2.3 us |

These observations establish a large first-use effect across multiple stages. Earlier independent
import diagnostics observed first-call page faults and showed stack prewarming explained only a
small part. Together they justify investigating executable working set, generic code expansion,
first-touch state and allocation initialization. They do not isolate one of those mechanisms as
the complete remaining root cause. Subsequent-call times never replace the required fresh-child
performance qualification.

## Remaining read-only preparation and extraction

The same 43-span capture already contains coarse read-only attribution; no new target execution is
needed to recover it. These are medians in microseconds from that existing diagnostic source.

| Stage | STL1 | GLB1 | OBJ grid2 |
| --- | ---: | ---: | ---: |
| Read-only preparation endpoint | 3.146 | 3.105 | 3.125 |
| Effect discovery inside preparation | 1.063 | 1.063 | 1.063 |
| Preparation outside that child | 2.084 | 2.021 | 2.021 |
| Extraction endpoint | 2.021 | 2.688 | 2.917 |
| World-transform construction inside extraction | 0.480 | 0.563 | 0.458 |
| Placement output inside extraction | 0.146 | 0.188 | 0.146 |
| Extraction outside those children | 1.459 | 1.688 | 2.022 |

Preparation outside effect discovery includes caller target collection, control finalization,
report construction and release. The capture does not separate those costs, so it cannot identify
one as the dominant remaining cause. Extraction outside world transforms and placements contains
the actual draw readers, scalar copies and owned output allocation. For repeated OBJ1024 this
remainder grows to 20.292 us, while world transforms and placements remain 0.646 / 0.208 us.
Optimizing transform construction alone cannot be assumed to fix extraction generally. The small
endpoints are close enough to marker and timer overhead that narrower attribution needs an
explicit uncertainty check before another implementation experiment.

## Established cause and next decision

The large-OBJ regression has a stronger causal result: native samples located generic per-scalar
action admission/completion under typed materialization, and a controlled implementation change
removed most of its 25.286 ms regression. Two ordinary corrected rounds measured grid128 import
at 20.984 / 21.044 ms, about 2.63x Assimp. This cause is both located and experimentally repaired.

The remaining small-path investigation should target fixed runtime work across complete
operations. A fixed-layout numerical owner that survives real reservation, validation,
publication and output release is a concrete candidate; a startup-only rewrite would not test it.
The typed terminal's empty generic batch carriers are a separate, narrower candidate. Each still
needs an actual implementation comparison before claiming a gain. Semantic table validation,
original failure ownership, invocation/source identity, budget truthfulness and cancellation
frontiers remain required. Full 110-lane, RSS and package acceptance remain open.

Subsequent work qualified the [typed-terminal carrier deletion](2026-11-11-typed-terminal-carriers.md):
OBJ16384 preparation improves by about 61–82 us in both ordinary rounds, while tiny preparation
remains unchanged. The [complete fixed-backing experiment](2026-11-11-fixed-numerical-backing-experiment.md)
did not produce a repeatable latency win and was removed. The
[executable first-touch experiment](2026-11-11-executable-first-touch.md) then established that
code-page first touch contributes substantially to the remaining stage faults; its prefault
intervention is deliberately excluded from product startup and ordinary qualification. Smaller
caller code, a sealed published-reader shortcut and a boolean-control geometry-validator seam
were each tested and rejected rather than counted as improvements.

The subsequent KTD16 experiment changed central Selected validation itself. Selected shares
unchanged node, spatial, appearance, deformation and animation owners but presently re-executes
their full validators. The proposed central qualification inherits only source facts whose actual
owners and dependencies remain valid, while fully validating new geometry/profile and checking
actual cross-domain correspondence. The complete implementation retained a complete destination
proof and admitted only current residual work/scratch. It passed correctness qualification but
showed no repeated ordinary latency gain beyond both endpoint IQRs and was removed. The
[inheritance experiment receipt](2026-11-11-selected-validation-inheritance-experiment.md) records
both rounds and owned cleanup. Semantic inheritance is feasible; this candidate did not establish
progress toward the small-path target. Final full-lane, memory and archive acceptance remain open.
