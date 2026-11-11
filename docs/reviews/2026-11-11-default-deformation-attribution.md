# Default deformation cost attribution

KTD27 confirms that imports with no skin, influences or morph values still build three
geometry-aligned default authoring tables and three preflight scratch backings. They are real
temporary allocations. The measured complete deformation envelope is small on the current
lanes; it does not justify a standalone change to the canonical deformation representation.

The isolated Rust 1.95 release worker is built from `350823c` (production `e5660d1`) with
ThinLTO and one codegen unit. Its 12 diagnostic overlays record actual nonempty backing counts,
capacity bytes and completed preflight work. All 1,666 source inputs are hashed before and
verified after building. Six existing memory-import lanes run three discarded warmups and 20
retained fresh children each. All 138 children pass the analytic observation and width checks.
No build, test or profiler runs concurrently. These times locate work and are ineligible for
ordinary qualification.

Times below are medians (IQR), in microseconds. OBJ fills its own three authoring tables;
the format marker measures their reserve calls and excludes their later writes. Other cases
fill the defaults in Import completion. The scratch span is a child of Core preflight.

| Case | Default authoring / OBJ reserve | Core preflight | Preflight scratch | Core retention | Central deformation |
| --- | ---: | ---: | ---: | ---: | ---: |
| STL1 | 1.750 (0.699) | 4.312 (1.614) | 0.979 (0.469) | 2.250 (0.886) | 0.771 (0.510) |
| STL1024 | 1.625 (0.531) | 4.354 (1.479) | 0.896 (0.260) | 2.458 (0.448) | 0.688 (0.281) |
| OBJ1 | 2.833 (0.469) | 4.625 (2.427) | 1.500 (0.364) | 2.042 (1.197) | 0.563 (0.531) |
| F64 PLY | 2.208 (0.937) | 5.083 (2.855) | 1.604 (0.605) | 2.437 (0.916) | 0.709 (0.541) |
| GLB1 | 1.667 (0.823) | 4.812 (2.374) | 1.500 (0.427) | 2.251 (1.000) | 0.625 (0.521) |
| GLB32 | 2.021 (0.709) | 6.458 (2.104) | 1.750 (0.416) | 2.875 (0.583) | 1.375 (0.521) |

STL1, STL1024, OBJ1 and F64 PLY each have one logical mesh, primitive and placement. Their
default authoring backings total 384 capacity bytes and their preflight scratch totals 48 bytes;
each stage uses three backings. Preflight completes five actual actions. The three retained
vectors total 120 backing bytes and three planned write actions. GLB32 has 35 aligned rows:
one logical mesh, 32 primitives and two instances. Its authoring, scratch and retained backings
total 1,728 / 308 / 1,888 bytes. It completes 37 preflight actions and plans 35 write actions.
These are observed capacities/work, not process RSS or proof that each action can disappear.

The per-child sum of the disjoint spans has medians of 9.042 µs for STL1, 9.918 µs for OBJ1
and 12.709 µs for GLB32. Those sums still include retained writes, plan setup and the central
validator. Treating complete absence as an authoring input could derive the three alignments
from prepared geometry and avoid the temporary default rows and scratch plans. It would
retain the same canonical rows, instance cardinality, zero morph width, explicit rich-input
checks and central validation. Deleting retained default rows as well would affect readers,
space and selected edits, snapshots and correspondence checks. The measured upper spans do
not support either as the next standalone performance change.

Profile is a different domain: STL's Mesh source and OBJ's object sources and metadata remain
real data. Their work is excluded from this estimate. No production file, ledger policy,
public cancellation boundary or error precedence changes.

The diagnostic executable SHA-256 is
`5b8a10241619d5221089d8c57528440674fc1c8854427a7ceedf9d62da338a98`.
The frozen source, Cargo and build manifest, raw children and summary are under
`target/review/format-depth-execution/deformation-absence-attribution*`; the adjacent
`collect_deformation_absence.py` uses the existing corpus validator.
