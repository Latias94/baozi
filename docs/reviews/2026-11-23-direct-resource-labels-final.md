# Qualify the direct resource-label source

The ordinary worker for `8daa562d` represents runtime `75201171`. Its SHA-256
is `32cd7ca0b46c8c6cf2fdb3fb6fd07b091dc53e0882dc7c5ba46ada78ab04ad81`.
All 602 frozen build inputs match that commit. Rust 1.95.0 builds with O3,
ThinLTO, one codegen unit, the system allocator and unwind. The two Assimp
6.0.6 precision builds use `a79ff6bbce54d3e01186a918dc6374ed55317426`.

Both rounds run the original fourteen cases and all 110 paths with twenty
fresh successful children per engine and path after three warmups. All model
and precision checks pass. Baozi reaches the matched Assimp median on 73 paths
in each round and 1.2× on 81 and 79 paths. The 3× ceiling passes on 103 paths
in each round. Five timing breaches repeat. The isolated resource-label
comparison measures that change on a textured model through the same public
import call in both Baozi builds. [Resource-label measurements](2026-11-23-direct-resource-labels.md)

| Stage | Paths | At most 1.2×, round 1 / 2 | At most 3×, round 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 19 | 28 / 27 |
| Prepare | 26 | 22 / 22 | 24 / 24 |
| Extract | 28 | 16 / 16 | 23 / 24 |
| Pipeline | 28 | 24 / 22 | 28 / 28 |
| Total | 110 | 81 / 79 | 103 / 103 |

Medians are elapsed microseconds. The first five rows breach 3× in both
rounds. F64 PLY file and memory Extract breach it in round one, and STL1
memory Import and file Extract do so in round two.

| Path | Baozi, round 1 / 2 | Assimp, round 1 / 2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 24.7290 / 24.5625 | 5.2915 / 4.8545 | 4.673 / 5.060 |
| OBJ1 memory Prepare | 25.3745 / 25.1670 | 4.8335 / 5.1255 | 5.250 / 4.910 |
| STL1 memory Extract | 1.8120 / 1.9585 | 0.5210 / 0.5420 | 3.478 / 3.614 |
| PLY1 file Extract | 2.0415 / 2.0835 | 0.5830 / 0.6250 | 3.502 / 3.334 |
| PLY1 memory Extract | 2.1455 / 1.9585 | 0.6875 / 0.6040 | 3.121 / 3.243 |
| STL1 memory Import | 43.0205 / 48.5000 | 14.3750 / 15.9165 | 2.993 / 3.047 |
| OBJ1 memory Pipeline | 165.5205 / 167.3545 | 812.1670 / 798.0000 | 0.204 / 0.210 |
| Grid128 OBJ memory Pipeline | 10,247.3960 / 10,208.3125 | 8,613.8960 / 8,652.1875 | 1.190 / 1.180 |
| GLB32 memory Import | 250.4585 / 242.9375 | 147.2915 / 149.0620 | 1.700 / 1.630 |
| GLB32 memory Pipeline | 299.5620 / 287.3960 | 180.0830 / 183.8960 | 1.663 / 1.563 |
| OBJ16384 memory Extract | 42.4170 / 41.8125 | 174.4580 / 175.5005 | 0.243 / 0.238 |

[All 220 medians and IQRs](2026-11-23-direct-resource-labels-final-lanes.csv)

All five selected whole-process Darwin RSS medians pass. Each median uses
three fresh memory Pipeline children per engine under `/usr/bin/time -l`.

| Case | Baozi peak RSS, B | Assimp peak RSS, B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,500,992 | 26,869,760 | 0.465 |
| Grid128 OBJ | 29,081,600 | 38,076,416 | 0.764 |
| GLB32 | 4,816,896 | 3,014,656 | 1.598 |
| F64 PLY neighbors | 3,784,704 | 4,489,216 | 0.843 |
| STL1024 | 3,817,472 | 2,834,432 | 1.347 |

## Remaining causes and ownership

The earlier native OBJ1 Prepare captures identify 17,717 Baozi instructions
and 18 first-mapped text pages, versus 7,794 instructions and two pages in
Assimp. Baozi's normal kernel executes 3,279 instructions, versus 4,343 in
Assimp. Baozi also qualifies the generated field and its dependent owners,
installs it reversibly and completes the edit with the original budget and
control. The Assimp postprocess callback installs under its importer-owned
mesh and can destroy the Scene on failure. Reading the identified pages
before the call changes the diagnostic duration with identical computation.
[Trace and residency controls](2026-11-23-integrated-followups.md#attribution-and-trial-decisions)

The current Core generated-field input still accepts arbitrary metered
Normal and Tangent vectors. Its width-specific validation qualifies this
input before the original storage enters the Scene. A checked writer could
own those rules and cover scatter, repeated groups and unused rows. Removing
the scan by itself would let an unqualified buffer reach the Scene. The
latest comparison also includes small STL and PLY Extract delays. Those
workers each form independent F64 draws and placements, and the older PLY
capture counts 2,003 and 2,094 instructions with one and zero first-mapped
text pages. Extract attribution belongs to the geometry comparison consumer.
[Generated field owner](../../crates/baozi-core/src/canonical_scene/store/typed_storage/edit/generated.rs)
· [PLY trace](2026-11-20-ply-single-triangle-extraction.md)

## Public acceptance

Rust 1.95 workspace nextest passes 3,128 tests with six skips in
`31751836-026d-4516-a611-cfdc937de177`. All 31 doctests, workspace formatting,
Git diff checks and strict all-target, all-feature Workspace, Assets and
Renderer Clippy pass. The four-format Scene consumer passes ten. Assets
passes 182 with one skip, glTF conformance passes eight with one export-only
skip, and Renderer passes 53 with 32 explicit-adapter skips. The fuzz
library passes 16 and its executable targets compile.

Ten extracted archives contain the exact bytes of 616 Rust members and their
ten READMEs. Twelve offline installation configurations build and execute.
Eight independent-format tests and eight glTF conformance tests pass using
those archives, with one export-only conformance skip. Removing the completed
rehearsal's build cache releases 1.43 GiB and all ten archive hashes agree across
the cleanup. The local verification files use the
`direct-resource-labels-final-20261123` prefix.

The current acceptance mapping remains the original four formats and the
independent format. The qualified tests cover actual `Validate` cancellation
and the `DraftBuilt` fact, separate work and storage limits, typed failures,
atomic editing and detached consumer lifetimes. Archived crates contain the
same implementations. The evidence demonstrates U1–U8 and the package and
external-format parts of U9. The per-path timing ceiling in U9/R10 remains
open. [Original requirement and acceptance mapping](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)
