# Keep glTF mutable decoding state in the active field

The [direct numerical source cut](2026-11-13-direct-numeric-sources.md), runtime `34e4748`,
removes complete transport-only value arrays and exposes a useful shared source boundary.
Its Unique256 case also identifies a cost: persistent readers and geometric growth replace
small ranges and two pre-reserved value pools. This follow-up changes only glTF's private state
lifetime; it changes no Core/Import/Operation interface, accounting vocabulary or production format.

## Actual cause and chosen lifetime

Unique256's 768 attribute bindings grow to 1,024 slots in nine allocations; index bindings grow
seven times and the temporary lookup nine times. The resulting 25 requests versus two old pool
reserves reconcile the observed +23. Replacement growth keeps both backings live. The bindings
also retain maximum-sized cursor alternatives, partial tuples, observed extrema and progress
through every field's construction. These are working values of one active extraction, rather
than immutable facts about every Accessor.

Assimp 6.0.6 keeps an immutable Accessor and extraction-local variables in
[ExtractData and Indexer](../../repo-ref/assimp/code/AssetLib/glTF2/glTF2Asset.inl), called
successively from its [mesh importer](../../repo-ref/assimp/code/AssetLib/glTF2/glTF2Importer.cpp).
This lifetime pattern informs Baozi's replacement. Assimp's full dense sparse-patching allocation
and weaker stored-value policies are not adopted.

The existing binding tables now retain checked immutable Bound/declaration/role values and a
reference to one outer stack-owned active cell. The buffer owners are created first, the cell
second, and normalized rows third. They share the original private byte lifetime; no additional
public lifetime or self-referential owner appears. The typed document is dropped at its existing
point before synchronous submission.

The active slot contains only the current typed iterator, advancing sparse position, partial
tuple, observed extrema and scalar offset. Reading offset zero initializes it from that field's
immutable description; a continuation uses the same identity and offset. The existing Core writer
drains actual fields sequentially. There is no completed-field proof, scheduling API, adapter
vector, decoded-value cache or second source interface. Reentry and wrong continuation retain
ordinary bounded format errors. A fresh iterator starts at zero, so the two reset calls and three
now-unused document-reader rewind helpers are removed.

Declared bounds and dynamic observed extrema are separated. Base attributes keep only the
checked declarations. The existing morph/influence bounds wrapper combines declarations with its
actual local observations, preserving those consumers' calls. Stored and decoded finite values,
signed normalized endpoints, implicit-zero exception, COLOR expansion, FLOAT normal/tangent
checks, quantized tangent W, sparse order, index restart/domain and final bound equality remain.
The original field factory still owns source-read/write work, cancellation and final storage.

## Qualification

Rust 1.95 library compilation, the existing ten normalized source tests, strict library Clippy
and formatting pass. The full 538-test glTF suite and all nine public facade control tests pass.
An independent bounded source review finds no confirmed P1/P2 or necessary P3 finding. It
checks the actual five source-file hashes and distinguishes its manual traces from execution.
These results remain distinct from the preceding runtime's complete workspace/package receipts.

The committed reference heap diagnostic reproduces all twelve original observations: GLB32
peak 161143 B/626 requests, Shared1024 peak 4143109 B/10561 requests, Unique256 peak 2472091 B/2916
requests and STL1 peak 26348 B/236 requests. It measures the existing full comparison call including
setup, preload, observation and Scene destruction. This is requested heap, not latency or RSS.
Candidate measurements retain all 24 original semantic and precision checks across four cases,
three repetitions and both executables:

| Input | Reference peak B | Candidate peak B | Requests before / after | Remaining after Scene drop B |
| --- | ---: | ---: | ---: | ---: |
| GLB32 | 161,143 | 160,599 | 626 / 626 | 3,808 / 3,808 |
| Shared1024 | 4,143,109 | 4,142,565 | 10,561 / 10,561 | 3,808 / 3,808 |
| Unique256 | 2,472,091 | 2,357,403 | 2,916 / 2,916 | 3,808 / 3,808 |
| STL1 | 26,348 | 26,348 | 236 / 236 | 3,349 / 3,349 |

Unique256 saves 114,688 peak bytes (112 KiB), while total requested bytes fall from 4,655,546 to
4,426,714. The large binding tables still grow through the same reservations; the 23 extra requests
relative to pre-source runtime `0352d29` remain. Its final peak is still 158,944 B above that earlier
runtime's 2,198,459 B. GLB32 and Shared1024 save 544 B; the STL control is unchanged. The existing
small descriptor layouts (AttributeStorage 88 B, PrimitiveStorage 536 B, GeometryStorage 640 B) do not
change. These figures price the complete call, not a guessed sum of individual state fields.

The ordinary source-matched 12-path comparison has zero repeated gains or regressions exceeding
both endpoint IQRs across two reversed-order rounds. Retain the concrete state-lifetime and heap
correction without a speedup claim. The final frozen source has these executed results:

| Scope | Result |
| --- | --- |
| Rust 1.95 workspace, all features | 2,871 passed, six existing skips, 167 binaries; run `4ce56972-562c-4796-8129-36610341e7f9` |
| Rust 1.95 workspace, all targets/features, strict Clippy | Pass |
| Workspace doctests, warnings denied | 29 passed |
| Independent assets consumer | 145 passed, one existing skip |
| Independent Scene consumer, all four formats and external parser | Nine passed |
| Fuzz library and all fuzz binaries | 16 passed; all binaries compile |
| Rust 1.100 workspace libraries, strict Clippy | Pass |
| Rust 1.100 independent Scene consumer | Nine passed |
| Workspace formatting | Pass |
| Actual offline archives | Ten crates and 445 exact Rust source members; all twelve feature consumers pass |
| Archive-based external format and direct glTF conformance | Eight passed each, one existing glTF exporter skip |

All 939 frozen Rust inputs and manifests remain unchanged through the final checks, builds and
collection. Archive member sets and bytes match the current source, including the actual changed
reader and declaration code; consumers resolve extracted archives rather than checkout product
dependencies. The qualification is for aarch64-apple-darwin. It adds no native-backend,
other-platform or publication claim. The unchanged Assimp controls retain their prior F32/F64
10/7 CTest receipts.

The existing normalized regressions keep cross-block, native-width, sparse/implicit-zero,
role/domain, shared-source and independent-final-owner assertions. The replay regression also
checks shared-cell reentry, wrong continuation after another activation, and a new zero-offset
start replacing a partial cursor. No test function or mirrored-layout test was added. Actual
cancellation, rejected source, Validate/DraftBuilt and final publication behavior are covered by
the full format, facade and workspace suites.

## Ordinary final-source comparisons

The ordinary reference is the committed direct-source runtime `34e4748`, binary SHA-256
`c3203f0636b092786bbe90f349bc40aaffd8a5662eed5eccc70379f19775ba98`.
The active-reader executable is
`ad3bfd1ff68736ea66af018cd569b749002a052fa3ab7461d9a65aeddfe0d5e2`.
Both use the same main source path, Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind, without
instrumentation, omitted services, priming or changed clocks. Each lane keeps 20 fresh children
following three excluded warmups. Reference/candidate order reverses in the second paired round.
The pinned Assimp 6.0.6 controls retain the separate F64 PLY build and unchanged semantic tasks.

[All 24 paired observations](2026-11-13-gltf-active-reader-lanes.csv) retain exact medians/IQRs
and contemporary Assimp values. Shared1024 import changes 3,092.333/3,138.166 us to
3,163.917/3,080.958 us. Unique256 changes 2,425.583/2,417.208 us to 2,289.333/2,454.229 us.
The signs differ between rounds, and no paired lane has a repeated change beyond both IQRs.
The requested-heap benefit is not relabeled as a latency gain.

The [complete 220-row export](2026-11-13-gltf-active-reader-full-lanes.csv) contains two full
14-case/110-path rounds. Every original analytic and precision check passes. Ratios above 1.2
are 55/58, with 55 repeated paths; ratios above 3 are 18/18, all 18 repeated. These are final-source
qualification values, not a paired estimate of this private lifetime change. The historical timing
ceiling and 1.2 aspiration are not achieved. Memory-import medians below are microseconds:

| Input | Baozi R1 / R2 | Assimp R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ repeated16384 | 2,564.501 / 2,539.292 | 2,491.834 / 2,494.396 | 1.029 / 1.018 |
| Grid128 | 10,694.479 / 10,799.625 | 7,271.875 / 7,401.021 | 1.471 / 1.459 |
| GLB32 | 343.833 / 332.854 | 158.146 / 151.625 | 2.174 / 2.195 |
| STL1 | 107.313 / 108.438 | 16.875 / 19.770 | 6.359 / 5.485 |
| STL1024 | 144.105 / 142.792 | 42.979 / 39.188 | 3.353 / 3.644 |
| PLY F64 neighbors | 122.730 / 132.145 | 137.625 / 139.042 | 0.892 / 0.950 |

Five separate Darwin whole-child pipeline/memory observations use three fresh children per
engine and zero warmups. They are not stage heap or a paired before/after experiment:

| Input | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ repeated16384 | 16,236,544 | 26,853,376 | 0.6046 |
| Grid128 | 25,313,280 | 38,060,032 | 0.6651 |
| GLB32 | 5,275,648 | 3,047,424 | 1.7312 |
| PLY F64 neighbors | 4,079,616 | 4,472,832 | 0.9121 |
| STL1024 | 4,374,528 | 2,818,048 | 1.5523 |

All five meet the existing 3x memory criterion. Their changes relative to earlier qualification
runs do not independently establish a heap or code-page cause. The ordinary executable's
machine-code section is 4,400,084 B, versus 4,401,976 B in the reference; no speed claim follows
from that small section-size difference.


Local `target/review/format-depth-execution/direct-numeric-active-reader-*` receipts retain
source hashes, the initial and final commands, review hashes, diagnostic patches, ordinary build
identity, paired/full collector reports, and actual archive/member identities. Diagnostic heap
executables are separately identified and never provide the ordinary latency observations.
No runtime source changes follow final qualification. The paired and full tracked CSVs above
retain the numerical evidence for sharing.
