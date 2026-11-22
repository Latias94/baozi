# Keep geometry metadata with its field

`fe251c7b` keeps metadata with the retained Position, Normal, Tangent or
secondary field. The authoring writer resolves the submitted ordinal once.
Public metadata owners and v1 snapshots still resolve the current dense
ordinal. A generated Normal moves the UV from local slot 1 to 2 with the
original metadata descriptors, values and source declaration still in place.
A sole generated Tangent replacement retains metadata across the change
from Vertex to Corner. Actual Tangent deletion alone triggers lookup and
compaction of its owned entries and payloads. The selected edit still
publishes its changes and report atomically.
[Edit contract](../adr/0032-postprocess-remap-and-derived-data-contract.md) ·
[UV and rollback controls](../../crates/baozi-core/src/canonical_scene/store/construction/node_scene/edit/normals_tests.rs)

The initial regression checks the descriptor backing after adding a Normal.
It fails on the original runtime. The same geometry with 4,096 extra UV
entries reproduces a scaling cost in the old layout. Its final public
owner, metadata values, normal bits and unrelated primitive all agree.
The edit work counter and live capacity describe only this actual edit.

| Extra UV entries | Work actions before → after | Peak live bytes before → after |
| ---: | ---: | ---: |
| 0 | 15 → 6 | 400 → 256 |
| 4,096 | 12,314 → 6 | 295,312 → 256 |

On this target the stored metadata descriptor remains 72 B. The v1
snapshot displays the UV at the current slot and retains the existing
canonical owner order. The patch removes ordinal rewrite planning, the
surviving-owner scan, and the descriptor-only output branch.

## Original timing and RSS

The Rust 1.95.0 worker for `fe251c7b` has SHA-256
`8d9ac12e173c75ac55333380f7fd6c258a4ac7e76d90bf7b912b24885d928c07`.
All 602 frozen release inputs agree with the commit. Both rounds of the original fourteen cases retain twenty fresh samples after three warmups for each engine
and path. The two Assimp 6.0.6 precision builds use
`a79ff6bbce54d3e01186a918dc6374ed55317426`. All model and precision checks pass.
The original comparison cases put timing on the complete native endpoints.
The separate UV case above establishes the change in actual budget use.

| Stage | Paths | At most 1.2×, round 1 / 2 | At most 3×, round 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 19 | 28 / 27 |
| Prepare | 26 | 22 / 22 | 24 / 24 |
| Extract | 28 | 16 / 16 | 23 / 22 |
| Pipeline | 28 | 23 / 24 | 28 / 28 |
| Total | 110 | 80 / 81 | 103 / 101 |

Elapsed medians are microseconds. The first seven paths exceed 3× in
both rounds. The next two exceed 3× in the second round. Prior Baozi and
current Baozi were recorded in separate complete campaigns. Those values
describe the two committed executables and their runs.

| Path | Prior Baozi, round 1 / 2 | Current Baozi, round 1 / 2 | Current Assimp, round 1 / 2 |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 27.2080 / 24.2080 | 24.6455 / 25.2915 | 4.8960 / 5.2085 |
| OBJ1 memory Prepare | 27.3745 / 26.2915 | 24.1455 / 25.9790 | 4.7085 / 5.0000 |
| F64 PLY neighbors file Extract | 1.8960 / 1.6045 | 1.7915 / 1.7090 | 0.5830 / 0.5000 |
| F64 PLY neighbors memory Extract | 1.5830 / 1.7710 | 1.5830 / 1.6875 | 0.4580 / 0.5205 |
| PLY triangle1 memory Extract | 1.9580 / 1.8750 | 1.5415 / 1.6875 | 0.4585 / 0.5000 |
| STL1 file Extract | 1.7500 / 1.6460 | 1.7910 / 1.7915 | 0.4795 / 0.4790 |
| STL1 memory Extract | 1.6870 / 1.7500 | 1.6255 / 1.7295 | 0.4375 / 0.4585 |
| PLY triangle1 file Extract | 1.6250 / 1.7290 | 1.5415 / 1.7500 | 0.5830 / 0.5625 |
| STL1 memory Import | 47.2090 / 42.8540 | 41.7915 / 45.2705 | 14.0630 / 15.0835 |
| OBJ Grid128 memory Pipeline | 10213.2085 / 10118.4160 | 10158.2290 / 10034.4165 | 8551.9375 / 8510.4375 |
| GLB32 memory Pipeline | 269.5205 / 272.4375 | 265.8540 / 271.8335 | 182.0625 / 171.0415 |
| OBJ1 memory Pipeline | 172.2290 / 155.3330 | 162.8955 / 154.6040 | 844.8540 / 822.7500 |
| OBJ16384 memory Extract | 42.2915 / 41.9375 | 41.3125 / 42.9375 | 177.2500 / 178.6040 |

[All 220 medians and IQRs](2026-11-23-stable-field-metadata-lanes.csv)

All five RSS cases pass. Darwin `/usr/bin/time -l` observes three fresh
memory Pipeline processes per engine and case.

| Case | Baozi peak RSS, B | Assimp peak RSS, B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,517,376 | 26,886,144 | 0.466 |
| OBJ Grid128 | 29,097,984 | 38,092,800 | 0.764 |
| GLB32 | 4,800,512 | 3,047,424 | 1.575 |
| F64 PLY neighbors | 3,768,320 | 4,489,216 | 0.839 |
| STL1024 | 3,801,088 | 2,834,432 | 1.341 |

The preceding Processor Trace locates the single-triangle Prepare gap in
the work around normal generation, including edit admission, field
installation and first mappings of executable pages. The metadata
change addresses real unrelated-field work on the UV case. The small OBJ
timings remain near 24–26 µs. The original U9 timing criterion stays open.
[Prepare and Extract attribution](2026-11-23-borrowed-image-runtime.md#what-the-short-endpoints-execute)

## Verification

The isolated Core suite passes 788 tests with four skips. The affected
Core, Import and Postprocess suites pass 1,683 with six skips. The committed
source passes 3,129 workspace tests with six skips in
`ca5ba5c1-bca6-44f2-a668-7a1b44c5615b`, 31 doctests, strict Workspace,
Assets and Renderer Clippy, formatting and Git diff checks. Assets passes
182 with one skip, Scene passes ten, glTF conformance passes eight with
one export-only skip, and Renderer passes 53 with 32 explicit-adapter
skips. The fuzz library passes 16 and its binaries compile.

Ten actual archives match 616 Rust members and all ten READMEs byte for
byte. Twelve offline configurations build and execute. The installed
independent format and glTF conformance suites pass eight tests each,
with one export-only conformance skip. The stored observations, exact
patch, source freezes and full samples use the `stable-field-metadata-20261123`
and `stable-field-metadata-final-20261123` prefixes under
`target/review/format-depth-execution`.
