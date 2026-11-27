# Baozi and Assimp Comparison Protocol

This finite development benchmark compares public native-scene import, explicit geometry preparation, owned output extraction and the complete pipeline.
It does not measure parser-only work or establish general format compatibility.
The current protocol and generated corpus are v1; results bind their exact file digests and source revisions as well as these labels.

## Corpus and Builds

Generate the original, image-free corpus outside measured processes:

```text
python scripts/generate_asset_workloads.py --comparison --output-dir target/assimp-comparison/corpus
```

`tools/consumers/assets/fixtures/comparison-cases.json` owns the finite families and sizes.
The generated `comparison-cases.json` binds every input's bytes and SHA-256 to independent analytic expectations, not either importer's output.
Existing real-asset successes and named rejections from `expectations.json` remain a separate capability corpus until their requested work is matched on both sides.
Missing images/sidecars, skin evaluation and full material extraction cannot silently disappear from one engine's timed task.

Use optimized uninstrumented binaries for timing and ordinary RSS.
Primary Assimp is v6.0.6, commit `a79ff6bbce54d3e01186a918dc6374ed55317426`, with only OBJ/STL/PLY/glTF importers and no optional postprocess preset.
Build Assimp's double-precision variant separately for F64 PLY; record matching header/library precision, compiler, CPU flags, link mode, CRT/stdlib and allocator.
The clean `repo-ref/assimp` checkout at this exact release pin is eligible; do not alter reference source.
The maintained release file supplies the version and revision to CMake and the collector.
CMake uses it for both native executables. The collector retains the file and checks each
successful Assimp observation against the pin before admitting a pair.
On Darwin, it uses platform zlib and disables upstream warnings-as-errors for AppleClang while retaining the selected optimization profile.
Historical 6.0.5 reports remain attributed to their original source and host.

Retain ordinary and symbolized workers as distinct immutable files. An external build directory
can be overwritten by a later diagnostic build. Each supplied `--*-build-manifest` must contain
`binary.sha256` matching the selected executable; the collector checks this before launching any
comparison worker and records `build_manifest_binary_verified`. A mismatch or missing identity
fails collection with the retained report. Metadata without a supplied manifest remains explicitly
unattested. This binds the stated build to its bytes; compiler/flag/allocator claims still require
the retained build evidence. A disqualified comparison stays retained under its original name;
corrected collection uses a new artifact directory and does not overwrite B0 or raw outliers.

## Fixed Worker Interface

Both executables accept the same comparison arguments, while the Baozi executable keeps its independent full-asset workflow:

```text
PROBE ROOT RELATIVE_ASSET --comparison STAGE --io-mode MODE --fields FIELDS --normals POLICY --max-work-units N
```

- `STAGE`: `import`, `prepare`, `extract`, `pipeline`.
- `MODE`: `file` or `memory`. Memory mode preloads one complete single-file input before any stage clock; no sidecar fallback is allowed.
- `FIELDS`: `position`, `position-normal`, `position-normal-uv0`. No unrequested material/image/animation extraction occurs.
- `POLICY`: `preserve` or `missing`. The latter generates missing smooth normals with a 175° crease angle in both workers. Already authored normals are retained. The timed equivalence cases are planar.
- Geometry remains in the source coordinate space. No unit/basis conversion, welding, influence limiting, cache optimization or instance baking is enabled.
- The comparison API is private to these tools. It is not another public Scene or GPU ABI.

Assimp includes its built-in ScenePreprocessor even with zero optional flags.
The native Scenes also differ in layout, validation, retained source/evidence and resource-control
obligations. Import results compare the cost of each actual public contract on the same input;
they do not isolate parser cost or claim identical retained storage. The selected detached-output
task establishes its own shared semantics without suppressing either library's required work.
For glTF UV0, Assimp's native V convention is retained in import observations and restored to source convention as explicit preparation work for subsequent endpoints.
The initial corpus contains only triangle lists and points; point cases have no preparation endpoint.
Both workers reject unsupported topology or missing requested fields rather than fabricate values.
They also reject scenes that require image, skin, morph or animation work outside the fixed task.
The memory/file modes use the same bytes; their backend and security-policy differences are named in reports.

Original source labels, including their extensions, remain part of both public calls. Assimp 6.0.6
selects a unique extension claimant directly, tests shared claimants with `CanRead`, and uses
signature fallback only when no importer was selected. Baozi v2 gives each registered detector the
same bounded prefix and extension hint. The registry uses the highest confidence and reports a
tie at that confidence as ambiguous. Both comparison workers preserve the original labels and
use normal format detection. Wrong-extension recovery is covered outside this corpus.

## Timers and Ownership

| Endpoint | Before clock | Timed work | State at stop |
| --- | --- | --- | --- |
| Import | Input/IO, importer and request/properties exist | One public native-scene import | Scene and import report alive, before preparation |
| Prepare | Fresh import complete | Target collection and explicit normals/topology/UV work, including Baozi's final pipeline validation | Prepared Scene and import report alive |
| Extract | Fresh import and preparation complete | Construct only selected owned fields and draw placements | Scene and output alive together |
| Pipeline | Arguments and optional single-file preload complete | IO/importer/request setup, import, preparation, extraction and destruction of native objects | Detached output and preloaded input remain |
| Parent wall | Before child launch | Complete child lifetime | Includes startup, semantic checks and JSON serialization |

Use monotonic nanosecond clocks.
Semantic comparison checks run outside the stage timer. The Pipeline endpoint checks detached
output after native cleanup. Baozi's structural scene validation is part of timed preparation.
Do not sum stage clocks to invent complete-pipeline time.
Stage-specific peak RSS is not available: even an extraction worker's process peak includes setup, prior import/preparation and final checking.
The full asset consumer's source-tracing and snapshot work are absent from this comparison path.

## Observation and Semantic Evidence

Each worker writes one JSON object on stdout, with diagnostics on stderr:

```json
{
  "schema": "baozi-assimp-observation/v1",
  "engine": "baozi",
  "status": "success",
  "stage": "extract",
  "io_mode": "memory",
  "fields": "position-normal",
  "normal_policy": "missing",
  "scalar_bytes": 4,
  "computation_scalar_bytes": null,
  "observation_scalar_bytes": 8,
  "output_scalar_bytes": 8,
  "stage_ns": 1000,
  "observation": {
    "draws": 1,
    "placements": 1,
    "tuples": 3,
    "bounds": [[0, 0, 0], [1, 1, 0]],
    "area": 0.5,
    "normal_bounds": [[0, 0, 1], [0, 0, 1]],
    "uv0_bounds": null,
    "translation_x_sum": 0
  },
  "output": {"logical_bytes": 280, "capacity_bytes": 384}
}
```

`scalar_bytes` identifies retained/source geometry width where the worker can establish it; mixed/unknown widths require an explicit diagnostic rather than claiming F64 based on its destination.
All copied comparison geometry/instance transforms use F64, and each report records computation/output widths separately.
An engine without one global native arithmetic width reports it as null and explains the scope;
F64 observation or output storage does not imply F64 native parsing or preparation.
`draws` counts primitive definitions (Assimp's primitive meshes), and `placements` counts draw placements; no count is multiplied into the unique draw payload.
`tuples` counts expanded triangle corners or points.
Draw positions remain mesh-local; separate column-major F64 world transforms identify placements.
`area` sums mesh-local triangle areas using a compensated difference of products for each cross component.
Independent precision tests check the analytic area at every cyclic start of a cancellation-sensitive triangle.
`translation_x_sum` sums each draw placement's world X translation.
UV0 bounds after preparation use the source convention; import observations label the native convention.
If selected fields are absent before preparation, import observation reports null for those fields; that absence is not filled by an unmeasured generation pass.
No copied comparison output is constructed for import/prepare; their `output` is null and observations stream public native data outside the stage clock.

The private output consists of per-draw position arrays, optional normal/UV0 arrays and separate draw-placement references/transforms.
Report logical selected payload bytes and actual allocated capacities separately, including placement matrices/references.
Output lifetime tests read these arrays after every native object is destroyed.
Do not substitute the larger indexed ApplicationAsset or copy its materials into this task.

Aggregate observations above are sanity checks, not a general proof of semantic equality.
Before a case contributes ratios, both probes' independent tests verify complete small-case tuples, face winding/coverage, UV convention, normal policy, shared placement transforms and owned output lifetime.
Grid triangles use the same generated diagonal; small-grid tests verify every tuple against the construction formula.
F64-neighbor tests preserve adjacent values that collide in F32.
Large cases use the already characterized family plus bounded streaming observations, input hashes and deterministic operation contracts.
Hash equality proves repeatability, not universal equivalence across arbitrary meshes.

Statuses are `success`, `policy_rejected`, `unsupported`, `semantic_mismatch`, `timeout`, or `crash`.
Workers return a nonzero exit code for failures; the collector retains their object/logs, preserves partial results and continues other cases.
Only two successes with the same admitted case/stage/IO/precision/fields/normal policy can supply a ratio.
The collector checks analytic source facts with a documented tolerance appropriate to the source width; F64-neighbor checks use width-sensitive tuples in semantic tests, not a loose aggregate tolerance.

## Repetitions and Memory

Use three untimed warm-up observations and twenty retained fresh-process observations, serially alternating AB/BA engine order.
Caches are warm; fresh processes do not establish cold filesystem caches.
Retain every sample, median, interquartile range, min/max, timer-resolution limitations, case order and host load.
Do not put builds, fixture generation, downloads, profiler injection or global cache flushing inside timed workers.

AB/BA pairs produce the sequence A B B A A B B A. Within a lane using the same two executables,
after the initial pair a first-position child follows the same comparison executable and a
second-position child follows the other. Precision or executable changes at lane boundaries
must be read from the actual binary identities.
Launch position is therefore not an independent observation of scheduling or core placement.
Keep the pooled ordinary results and preserve signed binaries and launch order. Earlier local
diagnostics observed timing shifts from changing the executable file identity or its code
signature. Rebuild both sources at the same absolute path when attributing a small change to
source. An IQR describes dispersion within an observed lane. Replicate the campaign before
attributing a small shift to the implementation.

Linux `/usr/bin/time -f %M` supplies each child's whole-lifetime peak RSS in KiB, converted to bytes.
On Darwin, ordinary timing launches probes directly. Run a separate collection with
`--darwin-memory --stage pipeline --io-mode memory --warmups 0 --repetitions 3`
and a fresh artifact directory for memory observations. Both engines use `/usr/bin/time -l`;
its `maximum resident set size` is already in bytes. The collector records
`rss_method: "darwin-time-l"`, `measurement_mode: "darwin-memory"` and
`timing_eligible: false`. These instrumented times do not qualify speed results.
The peak covers the whole child, including setup, checks and serialization, and is neither
a stage-local measurement nor a heap-only peak. Missing tools or invalid output leave nulls
with an explicit reason. Compare only observations made by the same named native method.
On Windows, the collector opens a `PROCESS_QUERY_LIMITED_INFORMATION` handle immediately after
launch and retains it through termination. `K32GetProcessMemoryInfo` supplies
`windows_peak_working_set_bytes` (`PeakWorkingSetSize`) and `windows_peak_commit_bytes`
(`PeakPagefileUsage`, the lifetime peak commit charge). A touched-buffer child test checks
that both peaks survive exit; current post-exit working set/private usage are not reported as peaks.
These are whole-child metrics, including setup, checking and serialization. Failed queries leave
nulls with an explicit reason. Windows leaves `peak_rss_bytes` null.
The API and field meanings follow Microsoft's [process memory query](https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo)
and [counter definitions](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex).
Never subtract idle RSS or consecutive high-water marks to invent stage peaks.
Linux, Darwin and Windows values are separate series.

Heaptrack is a separate instrumented campaign on both native executables with debug symbols.
Verify Rust System/malloc/realloc/alignment/C++ new/thread/dependency interception first.
Do not use profiled timings as speed results or the profiler process's RSS as the ordinary worker RSS.
Unverified/unavailable heap metrics are null with a reason.
Baozi ledgers, Rust-only allocation-counter requests and Assimp Scene-size estimates remain differently scoped diagnostics.

Capture B0 before any production semantics change and B1 using the same case/protocol/build policy after the cutover.
For a causal Baozi before/after comparison, also build both sources at the same absolute path.
Two builds of identical runtime sources at different paths can produce different linked code and
small endpoint timings. Keep earlier observations; use a same-path baseline to resolve that
confound when it affects the decision.
The historical [frozen per-lane budget](assimp-b0-budget.json) uses each Baozi B0 median plus the larger of three B0 interquartile ranges and the measurement floor (1 microsecond for time and 4 KiB for GNU time RSS).
Its stored `b1_median_limit` is the integer ceiling of that result in nanoseconds or bytes; this rounding can add less than one nanosecond to a time limit.
Compare the B1 median for the unchanged lane and build policy to this limit; Assimp supplies the external comparison and host control, rather than the regression target.
Retain every observation, including outliers. A baseline time IQR greater than 25% of its median makes that lane descriptive: repeat the same lane before attributing a breach, and retain the original B0.
A breach requires investigation and an explicit semantic-cost disposition; the budget does not authorize deleting data, weakening correctness or requiring Baozi to beat Assimp.
Report individual case/capability results instead of an aggregate winner or assumed superiority.

## v2 Reset Results

On an Apple M4 Pro running macOS 27.2.1, Baozi `42830ef5` and Assimp 6.0.6 completed
110 case/stage/IO combinations with 2,200 retained pairs. All 5,060 observations, including
warm-ups, passed the case checks. The ordinary campaign used warm caches and a fresh process
per observation. A separate `/usr/bin/time -l` campaign collected five pairs per memory-mode
Pipeline case. The reports record binary hashes and the Assimp revision. No external build
manifests were supplied to the collector.

| Memory-mode workload | Metric | Baozi | Assimp |
| --- | --- | ---: | ---: |
| STL, 1 triangle, Import | Median | 7.96 µs | 13.63 µs |
| OBJ, 1 triangle, Prepare | Median | 4.58 µs | 4.31 µs |
| OBJ, 16,384 repeated faces, Import | Median | 0.834 ms | 2.339 ms |
| OBJ, 16,384 repeated faces, Prepare | Median | 0.312 ms | 0.529 ms |
| OBJ, 16,384 repeated faces, Pipeline | Median | 1.347 ms | 3.343 ms |
| OBJ, 16,384 repeated faces, Pipeline | Median peak RSS | 6.88 MiB | 25.63 MiB |
| OBJ, 128 × 128 grid, Pipeline | Median | 6.21 ms | 8.36 ms |
| OBJ, 128 × 128 grid, Pipeline | Median peak RSS | 15.11 MiB | 36.31 MiB |
| GLB, 32 primitives and 64 placements, Pipeline | Median peak RSS | 2.92 MiB | 2.89 MiB |

The OBJ1 Prepare difference of 0.27 µs is smaller than either engine's IQR. The earlier
`bcef2088` campaign measured 2.282 ms for Baozi on the repeated-face Prepare case. The final
worker skips smoothing's corner sort when all nondegenerate faces already share one direction.

Four Xcode 27.2 Processor Trace recordings used byte-identical copies of the final campaign's
workers and inputs. Each worker exited successfully and passed the same case checks. The
disassembled clock call sites bound each measured interval within 0.17 µs of the worker clock,
with no trace gaps in those intervals. Counts below include distinct 16 KiB VM Page Cache Hit
pages wholly inside the main executable's `__TEXT,__text`, using its verified Mach-O UUID and
trace load address.

| Memory-mode workload | Pre-reset Baozi | v2 Baozi | Assimp 6.0.6 |
| --- | ---: | ---: | ---: |
| `stl-repeated-1` Import | 45 | 5 | 3 |
| `obj-repeated-1` Prepare | 24 | 5 | 2 |

The pre-reset column comes from earlier single captures of Baozi `1beb6119` and its superseded
public calls. The v2 captures show fewer first-touch code pages on both paths, with Assimp still
faulting fewer. These counts describe one trace per worker and workload. The ordinary timing
campaign above supplies the latency results. Raw timing and RSS reports are under
`target/assimp-v2-final-timing/` and `target/assimp-v2-final-memory/`. The trace directory is
recorded in `target/baozi-v2-final-trace-location.txt`.

## Aligned Wave 1 Results

On November 27, 2026, Baozi `d63a0de6` (Rust 1.100.0) and Assimp 6.0.6
(`a79ff6bbce54d3e01186a918dc6374ed55317426`) ran the fixed corpus on an Apple M4 Pro
with macOS 27.2.1. All 5,060 ordinary observations passed semantic checks, including warm-ups.
The 110 case/stage/IO combinations retained 2,200 matched pairs. The separate Darwin RSS
campaign retained five pairs for each of 14 memory-mode Pipeline cases.

| Memory-mode workload | Metric | Baozi | Assimp |
| --- | --- | ---: | ---: |
| STL, 1 triangle, Import | Median | 14.31 µs | 22.21 µs |
| OBJ, 1 triangle, Prepare | Median | 8.02 µs | 5.50 µs |
| OBJ, 16,384 repeated faces, Prepare | Median | 0.359 ms | 0.539 ms |
| OBJ, 16,384 repeated faces, Pipeline | Median | 1.468 ms | 3.566 ms |
| OBJ, 16,384 repeated faces, Pipeline | Median peak RSS | 6.97 MiB | 25.66 MiB |
| OBJ, 128 × 128 grid, Prepare | Median | 100.35 µs | 31.56 µs |
| OBJ, 128 × 128 grid, Pipeline | Median | 6.906 ms | 9.258 ms |
| OBJ, 128 × 128 grid, Pipeline | Median peak RSS | 15.89 MiB | 36.39 MiB |
| GLB, 32 primitives and 64 placements, Pipeline | Median | 119.52 µs | 208.83 µs |
| GLB, 32 primitives and 64 placements, Pipeline | Median peak RSS | 2.98 MiB | 2.88 MiB |

Baozi's timed Prepare work now includes `Scene::validate()` inside `Pipeline`. Both workers use
175° for missing normals, and geometry outside the fixed profile is rejected rather than silently
reducing the task. In this run Assimp was faster on the Prepare endpoint for the single OBJ
triangle and the grid. Baozi was faster on the complete Pipeline for the two listed OBJ workloads.
These medians report one campaign on one host. The changed preparation contract and the different
Baozi executable path prevent attributing differences from the historical reset run to an isolated
code change. The RSS campaign measures whole-process peaks, not heap usage or stage speed.

The collector retained the corpus digest and all three binary hashes. The two Assimp executables
match the previous campaign's hashes. No separate build manifests were supplied. The only
untracked path at measurement time was the local planning document, which was not a build input.
Raw observations are in `target/assimp-wave1-20261127/timing/report.json` and
`target/assimp-wave1-20261127/memory/report.json`.
