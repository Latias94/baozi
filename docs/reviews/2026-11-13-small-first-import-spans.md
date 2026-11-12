# Separate small-import first-use cost from steady computation

Current accepted runtime is `b7aa582`. Its normal first-import STL1 medians
are 115.333 / 114.645 us against Assimp 6.0.6 at 15.416 / 17.625 us. Hot
sampling cannot explain that gap: the public loop completes about 520,000
STL1 imports and drops in seven seconds. Add twelve coarse diagnostic spans
at current import boundaries and compare first versus repeated calls before
choosing another implementation change.

The instrumented source is isolated. It retains actual limits, control,
source/provenance, semantic checks, storage, publication and cleanup. There
are no per-row or per-item clocks, diagnostic work omissions or moved official
clocks. All builds use Rust 1.95.0, O3, ThinLTO, one codegen unit, System
allocation and unwind at the established absolute source path. Cargo, tests,
samples and collectors run serially. Nothing in this report qualifies as
ordinary latency or a production speedup.

## Fresh official-consumer imports

For STL1, OBJ1, GLB1 and GLB32, run two rounds of 23 fresh official-consumer
children per case, excluding the first three and retaining twenty. All **184
original output and precision validations pass**. Each successful child fires
all twelve expected boundaries exactly once. Subtract only immediate children
inside each observation, verify nonnegative residuals, then summarize them.
Do not subtract independently computed medians or add nested rows as savings.

Selected diagnostic STL1 medians in microseconds:

| Interval | Round 1 | Round 2 |
| --- | ---: | ---: |
| Bootstrap plus session roots | 87.043 | 91.645 |
| Session entry | 3.958 | 4.354 |
| Primary binding/hash | 5.751 | 6.229 |
| Detection/selection | 10.500 | 11.188 |
| Parser outside complete submission | 20.709 | 20.542 |
| Complete submission | 41.542 | 44.001 |
| Actual table construction | 31.167 | 33.375 |
| Remaining relation validation | 1.875 | 1.979 |
| Terminal completion | 1.583 | 1.625 |
| Report assembly | 0.875 | 0.834 |

Table construction includes checked domain construction, actual owner/profile
retention and scratch release. It is not just copying prevalidated rows. The
parser residual includes native parsing/normalization, complete-batch assembly,
context/dispatch/control and local destruction. It is not pure numeric decode.

The byte entry emits its diagnostic JSON after marked work but before returning
to the official consumer. The official stage therefore includes emitter and
first-use formatting costs outside both roots. That residual cannot be labeled
the unexplained production gap. Marked ancestors also include some descendant
clock/TLS recording overhead. These spans locate work; they are not additive
estimates of removable production time.

## Public same-process first and repeated imports

Build a separate diagnostic caller using the same twelve boundaries, with
automatic emission removed. It reads marker snapshots after each public
`read_bytes` returns, and emits observations afterward. For each case and round,
run nine fresh children, exclude three and retain six. Within each child,
observe one first import, exclude four repetitions, then retain 256 imports.
Verify all marker counts, nonnegative immediate-child residuals, and equality
of the complete public Scene snapshot digest for the first and final import.
All **72 fresh children, 18,792 imports and 72 complete-digest pairs pass**.

The table summarizes per-child medians, then their median across retained
children. Values are microseconds; first and repeated methods are diagnostic.

| Case / interval | First R1 / R2 | Repeated R1 / R2 |
| --- | ---: | ---: |
| STL1 library roots | 123.104 / 120.209 | 11.625 / 11.781 |
| STL1 table construction | 47.521 / 48.063 | 3.896 / 4.021 |
| STL1 parser outside submission | 23.875 / 24.000 | 2.146 / 2.188 |
| STL1 selection | 12.833 / 12.479 | 1.625 / 1.667 |
| STL1 remaining relations | 3.146 / 3.271 | 0.458 / 0.459 |
| OBJ1 library roots | 136.146 / 144.959 | 15.062 / 15.844 |
| GLB1 library roots | 263.104 / 259.709 | 48.792 / 48.980 |
| GLB32 library roots | 361.562 / 433.625 | 200.271 / 199.500 |

Different callers and inserted clocks change first-use behavior, so the
123-us public first root does not contradict the 87-us official diagnostic
root. The consistent large first/repeated difference establishes a fixed
first-use contribution across selection, construction and native parser paths.
It does not identify a single allocator, cache or lock as its cause. Warming
the official clock would change the target rather than solve it.

## Footprint and emitted frame checks

A supplemental whole-child Darwin `/usr/bin/time -l` contrast uses the same
public diagnostic caller with setup only, one import plus snapshot, or the
full repetition/digest/output sequence. Two rounds each retain six of nine
fresh children per mode. These whole-process measurements include input,
importer/plan setup, snapshots and caller output as applicable.

| Mode | Page reclaims R1 / R2 | Peak RSS bytes R1 / R2 |
| --- | ---: | ---: |
| Setup only | 355.5 / 355.0 | 2,752,512 / 2,752,512 |
| First import plus snapshot | 425.0 / 424.0 | 3,891,200 / 3,883,008 |
| Repeated imports and caller output | 468.0 / 465.5 | 4,595,712 / 4,562,944 |

All report zero major page faults. The first-import mode touches substantially
more resident pages than setup, but snapshot and code/stack/data demand are
mixed. This does not prove that all first-use latency is page faults or assign
the extra pages to table construction.

Matching accepted release prologues reserve about 34 KiB in
`run_import_session`, 7.6 KiB in `build_scene_tables`, and 4.2 KiB in STL's
`scene_from_parsed`, including explicit stack probes. These are emitted frame
sizes, not measured first-use savings. Earlier frame-only changes did not earn
retention; do not repeat one without locating a new actual responsibility.

The current evidence deprioritizes deleting the remaining relation pass or
terminal completion as the main small-STL fix. Inspect actual construction
responsibilities, copying and code/data first-use paths. A useful candidate
must remove repeated or unnecessary work while retaining successful precision,
source meaning, actual bounds and final control. It must earn a gain in the
original fresh-child comparison, not only in the repeated-call diagnostic.

## Actual construction domains and the next candidate

A third isolated build keeps the twelve boundaries and adds eight whole-domain
spans inside actual table construction. There are no per-item clocks. Two
rounds each run the same four cases with 23 fresh official-consumer children,
excluding three and retaining twenty. All **184 original semantic and precision
checks pass**; all twenty marker counts equal one. Immediate-child residuals
remain nonnegative. These remain diagnostic timings, with the same first-use
and clock-overhead limits as the twelve-boundary capture.

Domain medians in microseconds:

| Actual domain | STL1 R1 / R2 | GLB32 R1 / R2 |
| --- | ---: | ---: |
| Node compilation | 4.250 / 4.292 | 4.292 / 4.333 |
| Spatial | 3.667 / 3.562 | 3.522 / 3.417 |
| Node retention | 1.000 / 1.020 | 0.959 / 0.834 |
| Appearance | 5.188 / 5.146 | 4.250 / 4.438 |
| Geometry | 4.708 / 4.938 | 30.625 / 30.688 |
| Deformation | 4.333 / 4.292 | 4.417 / 4.500 |
| Animation | 1.687 / 1.854 | 1.875 / 1.833 |
| Profile | 8.750 / 8.896 | 20.813 / 20.250 |

Source inspection identifies two concrete duplicated jobs. Import copies and
sorts sparse explicit owner provenance, enumerates every owner, then builds a
completed authoring table. Core subsequently enumerates those same owners and
writes the final dense table. Pass borrowed defaults to that final writer and
remove Import's intermediate owner table. Separately, the exact one-node,
root-zero, parentless shape can skip the five scratch buffers and traversal
of the general forest compiler while using the same retained node writer.
The inspected Assimp 6.0.6 STL loader directly constructs the known root and
mesh shape rather than executing either intermediate job.

These are implementation candidates, not measured savings. The first candidate
will be compiled, checked and compared in ordinary fresh-child endpoints before
the singleton candidate is integrated. Keep actual source provenance, retained
representations, finite checks, reference bounds, allocation/work admission and
cancellation. Delete obsolete internal work schedules rather than charging for
work that disappears.

The [520-row summary](2026-11-13-small-first-import-spans.csv) keeps fresh,
same-process and domain methods distinct. Exact source overlays, binary
identities, observations, residual checks, footprint counters and assembly
are under `target/review/format-depth-execution/small-first-*`,
`small-domain-construction-*` and `current-cold-prologue-*`. Accepted runtime
remains `b7aa582`; the at-most-1.2-times goal remains open.
