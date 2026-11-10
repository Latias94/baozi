# Existing-format planning baseline against Assimp 6.0.6

Measured on 2026-11-10 on this checkout's Apple ARM64 host.
This is an exploratory planning baseline, not completion of the historical Windows/GNU campaigns or release qualification.

## Source and build boundary

- Baozi HEAD: `7baa112657b75550ced932ce515f85150a930153`; runtime source: `6203ce29850e18e71834f5010803f12e9cda2d52`.
- Assimp: official `v6.0.6`, `a79ff6bbce54d3e01186a918dc6374ed55317426`; the reference checkout remained clean.
- Host: Apple M4 Pro, 14 logical CPUs, 48 GiB RAM, Darwin 27.0.0 / ARM64.
- Baozi: Rust/Cargo 1.95.0, ordinary Cargo release optimization, System allocator, existing `target`; default build parallelism.
- Assimp: AppleClang 21.0.0, Release/O3, ARM64, static F32 library, only OBJ/STL/PLY/glTF importers; CMake parallel build.
- Preparation and binary hashes: `target/review/depth-plan-20261110T121336/preparation.json`, `baozi-build-manifest.json`, `assimp-build-manifest.json`.

The tracked comparator still pins 6.0.5.
For these measurements it was copied under `target/review/depth-plan-20261110T121336/assimp-comparator-606` and its expected source/runtime identities were changed to 6.0.6.
Its geometry task and semantic checks were unchanged.
No Baozi runtime, Assimp release source, tracked comparator source, or historical result was edited.
The retained patch is `target/review/depth-plan-20261110T121336/assimp-606-identity.patch`.

Two build adaptations were required: bundled zlib's `TARGET_OS_MAC` branch conflicted with the current SDK's `fdopen` declaration, so this build links platform zlib; upstream warnings-as-errors was disabled for AppleClang 21 warnings.
These are explicit build-policy differences from the older bundled-zlib protocol.
The collector's copied protocol document still names 6.0.5; this record and preparation manifest own the version override for this exploratory run.
Ten comparator semantic tests passed before timing.

## Ordinary timing

The existing generated comparison corpus and `scripts/run_asset_profile.py` were used with prebuilt probes.
There were no concurrent builds, tests, memory wrappers or profilers during retained timing.
Each lane alternated engine order, used three warmup pairs and retained twenty fresh-process pairs.
The first run completed 28 lanes: seven cases, import/pipeline, file/memory.
All 1,288 comparison observations succeeded; the two source-state commands also succeeded.

`stage_ns` is the worker's declared endpoint timing, not parent process elapsed time.
Import, preparation, extraction and pipeline endpoints are independently measured and are not additive components.
The ratio below is Baozi median divided by Assimp median; it is not the collector's opposite-direction paired-ratio statistic.

| Case | Endpoint, memory IO | Baozi ms | Assimp ms | Baozi / Assimp | IQR ms, Baozi / Assimp |
| --- | --- | ---: | ---: | ---: | ---: |
| obj-repeated-16384 | import | 16.7425 | 2.6338 | 6.36x | 0.5708 / 0.1296 |
| obj-repeated-16384 | pipeline | 29.5620 | 3.4409 | 8.59x | 0.3816 / 0.1313 |
| obj-grid-128 | import | 75.7577 | 7.8731 | 9.62x | 0.4445 / 0.2355 |
| obj-grid-128 | pipeline | 77.0930 | 8.8033 | 8.76x | 0.8117 / 0.4790 |
| gltf-shared-1 | import | 0.7277 | 0.1103 | 6.60x | 0.1488 / 0.0180 |
| gltf-shared-1 | pipeline | 0.8018 | 0.1269 | 6.32x | 0.1980 / 0.0261 |
| gltf-shared-32 | import | 1.5368 | 0.1409 | 10.91x | 0.1479 / 0.0217 |
| gltf-shared-32 | pipeline | 1.7101 | 0.1778 | 9.62x | 0.1267 / 0.0253 |
| stl-repeated-1024 | import | 0.6424 | 0.0418 | 15.36x | 0.1071 / 0.0065 |
| stl-repeated-1024 | pipeline | 0.7956 | 0.0956 | 8.32x | 0.0657 / 0.0100 |
| ply-points-1024 | import | 0.5676 | 0.2464 | 2.30x | 0.0976 / 0.0137 |
| ply-points-1024 | pipeline | 0.6639 | 0.2806 | 2.37x | 0.1019 / 0.0205 |
| ply-triangle-1 | import | 0.3968 | 0.1447 | 2.74x | 0.1034 / 0.0088 |
| ply-triangle-1 | pipeline | 0.4971 | 0.1679 | 2.96x | 0.1071 / 0.0176 |

Both IO modes and exact statistics are retained in [the lane export](2026-11-10-depth-assimp-606-lanes.csv).
Raw report: `target/review/depth-plan-20261110T121336/ordinary-1/report.json`.

A second run checked six memory-mode lanes, selected because the first run showed large gaps and appreciable short-endpoint dispersion.
All 276 comparison observations and two source-state commands succeeded.
It used the same immutable binaries, inputs, warmups and retained-pair count.

| Case | Endpoint, memory IO | Baozi ms | Assimp ms | Baozi / Assimp |
| --- | --- | ---: | ---: | ---: |
| obj-grid-128 | import | 75.5757 | 7.8305 | 9.65x |
| obj-grid-128 | pipeline | 76.7491 | 8.7663 | 8.75x |
| gltf-shared-32 | import | 1.5556 | 0.1381 | 11.27x |
| gltf-shared-32 | pipeline | 1.7086 | 0.1763 | 9.69x |
| stl-repeated-1024 | import | 0.6374 | 0.0413 | 15.44x |
| stl-repeated-1024 | pipeline | 0.7572 | 0.0978 | 7.74x |

Raw confirmation: `target/review/depth-plan-20261110T121336/ordinary-confirmation/report.json`.
The grid OBJ pipeline remains about 8.8x slower and GLB32 about 9.6–9.7x slower in these same-host runs.
Sub-millisecond endpoints retain their absolute times and dispersion; their ratios do not establish portable CPU costs.

## Separate whole-child memory observations

Darwin `/usr/bin/time -l` was run separately for the seven memory/pipeline cases, three fresh children per engine/case, with alternating engine order.
All 42 children succeeded.
Values below are the raw native `maximum resident set size` field; no conversion to Linux RSS, Windows working set, heap-only peaks or stage-local memory is claimed.
The same-host ratio is unit independent.

| Case | Baozi raw median | Assimp raw median | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 25608192 | 26804224 | 0.955x |
| obj-grid-128 | 48513024 | 38010880 | 1.276x |
| gltf-shared-1 | 8486912 | 2703360 | 3.139x |
| gltf-shared-32 | 9142272 | 2949120 | 3.100x |
| stl-repeated-1024 | 7094272 | 2752512 | 2.577x |
| ply-points-1024 | 6488064 | 4751360 | 1.366x |
| ply-triangle-1 | 6881280 | 4571136 | 1.505x |

The existing collector still reports macOS memory as unavailable; these observations do not overwrite that field.
Method, argv, raw logs and medians are retained in `target/review/depth-plan-20261110T121336/darwin-memory.json`.
The approximately 3.1x GLB whole-child ratio deserves investigation; this run does not provide heap attribution or explain the difference.

## Native sampling and its limits

A separate authored-normal/UV triangular OBJ grid with 512 cells per side imported successfully through the comparison import endpoint.
Its analytic result was 524,288 triangles, 1,572,864 draw tuples, bounds `(0,0,0)` to `(512,512,0)` and area 262,144.
Apple `sample` collected 993 main-thread stack samples; 973 were under import.
The flat leaf leaders include `ParseViews::preflight`, `ParserFrame::complete`, `StoreExecutionState::settle_caught_unwind`, `StoreInvocationParser::with_read_row`, token scanning and typed storage control.
This is dynamic evidence of costs in common execution machinery as well as format parsing, not an exact percentage attribution or a projection of removable time.
The profiled workload is larger than the admitted grid-128 case; no ratio is admitted for it.

Raw sample: `target/review/depth-plan-20261110T121336/obj-grid-import-native-sample.txt`.
Input identity and analytic counts: `profile-corpus/triangulated-grid-profile.json` under the same run root.

Two earlier profiling attempts used `static-quads-512` and are not successful measurements.
The first was rejected by the documented missing-normal consumer policy; with explicit Smooth intent the next attempt reached a canonical triangle-preparation rejection whose CLI cause was not specific.
Import-work and postprocess/canonical budgets are different scopes, so no parser bug or particular exhausted dimension is inferred.
Their logs remain under the run root, including `profile-success-worker.stderr.log`.
This observation motivates concrete failure projection in the new plan; it is not added to the 28 successful lanes.

## Planning consequences

1. Simplify the common parser execution/context path and authoring completion rather than add more public role/guard layers.
2. Use source-shaped domains and resource linkage to deepen current formats; preserve source meaning and make geometry conversion explicit.
3. Keep the local timing and memory identity separate from all historical 6.0.5 and Windows/GNU records.
4. Judge a refactor on same-task ordinary pipeline time and memory, not only a local instruction reduction.

Raw build/profiling/measurement artifacts are machine-local under ignored `target`; the lane CSV and this report transfer through Git.
A normal clone cannot reproduce the original raw observations without separately transferring that run directory.
