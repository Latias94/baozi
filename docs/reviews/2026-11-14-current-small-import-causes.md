# Current small-import cost attribution

The remaining STL1 gap is a combination of a broad first-use execution path and substantial
fixed construction work. It is not explained by normal generation, concurrency, or one expensive
central-validation pass. The investigation identifies actual stage costs and a causal contributor;
it does not finish attribution of every instruction or establish a production speedup.

Source is `0fdc330a51727070ea4a2879cf7e298837a373b7`. The current ordinary worker is
`784650cc877eb4adcd29c5c2ae86ff9f2c8654bee41768b937b9456c2ab2f595`, built with Rust 1.95,
ThinLTO, one codegen unit, System allocation and unwinding. Its latest ordinary STL1 memory-import
medians are 93.500 / 92.000 us, against contemporaneous Assimp 14.5625 / 14.833 us. Those ordinary
receipts remain unchanged. None of the diagnostic workers below replaces them.

## The measured endpoint

The import clock surrounds `ImportPlan::read_bytes`. Primary bytes are preloaded, and the importer
and compiled request are created before this clock. The endpoint includes its new account/session,
primary binding, detection, parser, real Scene construction and terminal report. Preparation,
normal generation, extraction, observation and destruction of the returned report are outside it.

One isolated source copy adds 30 coarse clocks around actual existing boundaries. There are no
per-scalar clocks, skipped services, reused reports, new caches or product changes. Each fresh child
performs three complete imports with new importers, plans, sessions, tables and reports; each report
is observed and dropped normally. Calls two and three are diagnostics of subsequent process use,
not substitutes for first-call qualification. Four cases have three discarded children and twenty
retained children each. All 276 observations pass the existing analytic and precision checks.

Values are medians in microseconds. Inclusive parents contain their children; table medians must
not be added or subtracted to invent exclusive costs. The accompanying CSV includes dispersion.

| Actual STL1 boundary | First import | Third import |
| --- | ---: | ---: |
| Complete import | 93.374 | 18.230 |
| Policy and direct-byte authority | 2.646 | 0.417 |
| Physical account creation | 0.208 | 0.125 |
| Operation/session storage startup | 4.542 | 0.459 |
| Primary binding | 6.042 | 0.916 |
| Detection | 11.937 | 2.416 |
| Parser, inclusive | 63.333 | 11.229 |
| STL binary decode | 7.604 | 0.855 |
| STL authoring descriptors | 5.500 | 0.980 |
| STL profile assembly | 3.250 | 0.583 |
| Core materialization, inclusive | 42.020 | 7.333 |
| Remaining destination relations | 2.812 | 0.500 |
| Terminal Scene finish | 1.688 | 0.750 |
| Report finish, including Scene finish | 2.729 | 1.250 |

The complete first-import IQR is 33.053 us. These are locating measurements, not exact predictions
of removable time. Per-observation residuals account for unnamed envelope work without subtracting
independent medians.

| Complete import | First | Third |
| --- | ---: | ---: |
| STL1 | 93.374 | 18.230 |
| STL1024 | 135.292 | 47.145 |
| OBJ1 | 126.125 | 25.312 |
| GLB1 | 228.104 | 51.874 |

The STL1024 geometry region remains 27.042 us on the third import versus 1.667 us for STL1. There
is therefore also real payload-dependent work. First-use costs do not explain every larger model.

## Construction, actual allocation, and accounting

STL1 materialization includes node compilation, spatial and node owners, appearance, geometry,
deformation, animation, profile and destination relations. First-call geometry is 12.646 us;
appearance is 5.833 us; profile is 5.542 us. There is no single 42-us validation routine to delete.

A second clock-only diagnostic instruments the real retained-storage factory's admission,
builder callback and finalization regions, preserving its preparation callback and all work.
Its 276 observations also pass. Within this worker's STL1 first import:

| Factory region, summed within each observation | Median us | IQR us |
| --- | ---: | ---: |
| Admission | 2.168 | 0.385 |
| Finalization | 3.647 | 0.428 |
| Admission plus finalization | 5.898 | 0.862 |
| Actual builder callbacks | 9.416 | 1.177 |
| Complete materialization, inclusive | 39.250 | 5.312 |

Admission includes capacity/header calculations, control, semantic-byte charging and real storage
reservation. Finalization includes pending-work resolution, actual backing reconciliation, physical
binding and attribution. The 9.416-us builder total is **not all Scene writing**: geometry writes its
directory in the factory's preparation callback and invokes child payload factories there. Counting
that inclusive preparation again would double-count child factories. Unnamed time also contains
descriptor measurement, geometry-directory construction, limits, control, relations and envelopes.
The earlier conversational phrase “actual table writing” was too broad for this metric.

A separate counter worker keeps allocation requests and Darwin `ru_minflt` at these same
boundaries. Its clocks are not used to price stages, because its counter calls add overhead. All
156 observations pass. For STL1, both the first and third import perform:

| Actual region | Allocation requests |
| --- | ---: |
| Parser including submission | 49 |
| Binary decode | 4 |
| Authoring descriptors | 7 |
| Profile assembly | 4 |
| Submission including sealing | 34 |
| Core materialization | 33 |
| Geometry within materialization | 10 |
| Profile within materialization | 7 |

These are allocator requests, including reallocations, not simultaneous live allocations. Children
overlap their inclusive parents. Actual request counts persist after faults disappear. The library
still performs fixed temporary/descriptor/owner work for a one-triangle input. Removing all accounting
is not supported by a measured 5.9-us factory-administration envelope and would also remove useful
budget, cancellation and physical-lifetime behavior.

## First-use executable footprint: a causal intervention

A third diagnostic uses one binary with four modes: no intervention, reading one byte per page
of its own readable executable `__TEXT` segment, touching 128 KiB of stack, or both. Every mode
locates the segment and initializes counter facilities equally. All interventions finish before
import; they do not execute Baozi or prime an importer. STL1 and GLB1 have three discarded and twenty
retained fresh children per mode, each with three complete imports. All 552 observations pass.

Faults below are the sum of disjoint coarse root regions inside import, not process startup faults
or an assertion that every fault was an instruction fault.

| First import | Mode | Root-region minor faults | Import us |
| --- | --- | ---: | ---: |
| STL1 | none | 60.0 | 102.480 |
| STL1 | text | 4.5 | 67.709 |
| STL1 | stack | 58.0 | 97.667 |
| STL1 | both | 3.0 | 65.501 |
| GLB1 | none | 117.0 | 198.792 |
| GLB1 | text | 8.0 | 124.980 |
| GLB1 | stack | 113.0 | 189.688 |
| GLB1 | both | 4.0 | 127.271 |

Reading executable pages causally removes most recorded first-import faults; stack touching
removes far fewer. It establishes that the executable working set contributes to the first-use
behavior. It does not isolate instruction-cache, branch-predictor, allocator and other data effects.
Timing dispersion remains substantial: STL text-mode IQR is 42.489 us. The median timing difference
is not a stable removable-time estimate or a candidate performance win. The pretouch work itself
has a real cost; it must not become product startup or move outside a qualification endpoint.

## What Assimp does differently

The pinned 6.0.6 source picks a unique extension handler before content-based fallback in
`code/Common/Importer.cpp`. It does not invoke all enabled format detectors for a normal `.stl`.
The matched worker imports with flags zero. `ValidateDSProcess` is conditional on
`aiProcess_ValidateDataStructure`; regular scene preprocessing still runs.

`code/AssetLib/STL/STLLoader.cpp` directly allocates the final mesh, position/normal arrays, faces,
nodes and default material. Baozi instead builds metered parser arrays, authoring descriptors and
profile input, then compiles several independent final storage domains. Baozi also preserves source
domains, bounded work/storage, source observations and independent retained-owner lifetimes. These
are concrete differences in executed responsibilities, not evidence that Rust is intrinsically
slower or that adding async/threads fixes a one-triangle import.

A diagnostic wrapper around the same pinned static Assimp library repeats complete operations and
reads `getrusage` outside each import clock. All 276 observations pass. STL1 first/third import
medians are 13.854 / 8.521 us with 6 / 2 minor faults. Its binary and instrumentation differ from
Baozi's stage workers, so no new cross-worker speed ratio is qualified from these values.

## Implementation decision

The first bounded common change should remove detector work that cannot affect selection. A
preferred candidate reporting the maximum `Certain` confidence has already won. In Automatic mode,
a sole registered extension candidate reporting `Certain` also cannot be displaced by another
detector under the existing confidence and extension tie rules. Other situations still require
content-based comparison. This follows Assimp's extension routing while retaining actual content
confirmation; it is not an STL-specific shortcut. Work, callbacks and failure evidence must describe
only detectors actually invoked, with real cancellation and failure precedence preserved.

The larger common design problem remains the fixed construction path and its intermediate
representations. The measurements justify reviewing direct destination writing and absent-domain
representation as architecture, rather than another error-layout or owner-layout experiment.
They do not yet justify deleting a particular semantic check or promise a 1.2x result. Further
construction changes must identify the actual obligation they eliminate or move, retain real
destination validity, and demonstrate ordinary complete-endpoint behavior.

The isolated topology-summary draft remains unapplied. No runtime change is accepted by this report.
The complete matrix, source-depth work and final acceptance remain open.

## Evidence identity

Machine-local receipts under `target/review/format-depth-execution/` retain source hashes, exact
overlays, compiler-artifact builds, raw successful observations, per-observation residuals and
semantic validation. The isolated source copy never modifies the main tree.

| Diagnostic | Binary SHA-256 | Observations |
| --- | --- | ---: |
| Current import stages | `4462be83b39f3899b0a3564cd66dd9abed6e951c3768b79efed6c2335b488702` | 276 |
| Retention regions | `85bdc79415689acc66c3256af7945b906d31baeb45ac029f8757414b06bbc126` | 276 |
| Allocation/fault counters | `dd3d5f8016b16fdb313aec116f5953fba51456e719a4447ab4c36eafeea7c9b1` | 156 |
| First-touch intervention | `1e03f2fceae26b2a11135b09a8737e23aaeb41812b1a0abb438ddf65a30c294b` | 552 |
| Assimp wrapper | `ff8fb6581691520b9fe0d9a52d1d0bd270d0ef3f8972441c5330347b34ec4cb8` | 276 |

Artifact prefixes are `current-import-attribution`, `current-retention-attribution`,
`current-import-counters`/`current-import-counter-observations`, `current-import-first-touch` and
`current-assimp-import-attribution`. These source-specific results supersede no historical receipt.
