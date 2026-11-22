# Qualify the borrowed-image source

The ordinary worker built from `c852553f` represents runtime `15a56b75`.
Its SHA-256 is `e472a71208f17ee432cee4fb396665cad37ba13e8d4a03d092a9282297a50f7b`.
All 602 frozen build inputs match the commit. The Rust 1.95.0 release uses
O3, ThinLTO, one codegen unit, the system allocator and unwind. The pinned
Assimp 6.0.6 F32 and F64 builds use
`a79ff6bbce54d3e01186a918dc6374ed55317426`.

Both original fourteen-case rounds pass all 110 model and precision checks.
Each path retains twenty fresh processes per engine after three warmups.
Baozi reaches the matched Assimp median on 74 and 72 paths. It reaches 1.2×
on 81 and 80 paths, and 3× on 101 and 103 paths. Seven timing breaches
repeat. The separate glTF image experiment measures a memory reduction on
textured inputs. The full matrix below uses its existing geometry cases.
[Image and URI measurements](2026-11-23-gltf-borrowed-images.md)

| Stage | Paths | At most 1.2×, round 1 / 2 | At most 3×, round 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 19 | 27 / 28 |
| Prepare | 26 | 22 / 22 | 24 / 24 |
| Extract | 28 | 16 / 15 | 22 / 23 |
| Pipeline | 28 | 24 / 24 | 28 / 28 |
| Total | 110 | 81 / 80 | 101 / 103 |

Elapsed medians are microseconds. The first seven paths exceed 3× in
both rounds. The next two exceed it in round one.

| Path | Baozi, round 1 / 2 | Assimp, round 1 / 2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 27.2080 / 24.2080 | 5.0620 / 4.9585 | 5.375 / 4.882 |
| OBJ1 memory Prepare | 27.3745 / 26.2915 | 5.3330 / 5.2085 | 5.133 / 5.048 |
| F64 PLY neighbors memory Extract | 1.5830 / 1.7710 | 0.4375 / 0.5625 | 3.618 / 3.148 |
| PLY triangle1 file Extract | 1.6250 / 1.7290 | 0.5000 / 0.4795 | 3.250 / 3.606 |
| PLY triangle1 memory Extract | 1.9580 / 1.8750 | 0.5205 / 0.5205 | 3.762 / 3.602 |
| STL1 file Extract | 1.7500 / 1.6460 | 0.5830 / 0.4795 | 3.002 / 3.433 |
| STL1 memory Extract | 1.6870 / 1.7500 | 0.3960 / 0.3750 | 4.260 / 4.667 |
| F64 PLY neighbors file Extract | 1.8960 / 1.6045 | 0.5625 / 0.5630 | 3.371 / 2.850 |
| STL1 memory Import | 47.2090 / 42.8540 | 14.8335 / 14.5835 | 3.183 / 2.939 |
| OBJ1 memory Pipeline | 172.2290 / 155.3330 | 836.6250 / 813.2915 | 0.206 / 0.191 |
| OBJ Grid128 memory Pipeline | 10213.2085 / 10118.4160 | 8614.4585 / 8540.7090 | 1.186 / 1.185 |
| GLB32 memory Import | 245.3335 / 239.2500 | 150.4585 / 155.8335 | 1.631 / 1.535 |
| GLB32 memory Pipeline | 269.5205 / 272.4375 | 190.5415 / 179.4790 | 1.414 / 1.518 |
| OBJ16384 memory Extract | 42.2915 / 41.9375 | 178.4585 / 180.0415 | 0.237 / 0.233 |

[All 220 medians and IQRs](2026-11-23-borrowed-image-runtime-lanes.csv)

All five memory Pipeline cases pass the whole-process RSS ceiling. Each
median uses three fresh children per engine under Darwin `/usr/bin/time -l`.

| Path | Baozi peak RSS, B | Assimp peak RSS, B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,500,992 | 26,886,144 | 0.465 |
| OBJ Grid128 | 29,065,216 | 38,060,032 | 0.764 |
| GLB32 | 4,816,896 | 3,031,040 | 1.589 |
| F64 PLY neighbors | 3,751,936 | 4,489,216 | 0.836 |
| STL1024 | 3,784,704 | 2,850,816 | 1.328 |

## What the short endpoints execute

The new Processor Trace run uses the saved `8daa562d` worker and its
matching Assimp 6.0.6 workers. The source changes since that probe are
limited to glTF code and its format documentation. All four traced
workers exit successfully and pass their original model and precision
checks. The verified function ranges have zero trace gaps. The first
recording exited its worker but stalled during trace save. The successful
retry has a separate receipt.

| Original memory endpoint | Engine | Instructions | Newly mapped main code pages |
| --- | --- | ---: | ---: |
| OBJ1 Prepare | Baozi | 17,682 | 19 |
| OBJ1 Prepare | Assimp | 7,794 | 2 |
| PLY triangle1 Extract | Baozi | 1,928 | 1 |
| PLY triangle1 Extract | Assimp | 2,094 | 0 |

Baozi’s normal generation subtree takes 3,277 instructions. Assimp’s
takes 4,343. Baozi’s Core materializer accounts for 4,441, including
2,768 in the retained field writer. The writer borrows the assembled
edit, validates the rounded results and moves the original vector
allocation into the Scene field. The operation also owns storage limits,
failure recovery and publication. Assimp directly installs the normal
array in its importer-owned mesh. In the older same-binary intervention,
touching eighteen trace-identified pages before Prepare reduced its
diagnostic duration from 16.85 / 14.98 µs to 5.56 / 6.71 µs. The new
trace counts describe the recorded invocations. The ordinary durations
use the untouched worker.
[Earlier residency intervention](2026-11-22-direct-profile-and-output-admission.md#cost-of-the-three-first-use-page-groups)

PLY Extract in the Baozi trace spends 1,092 instructions under vector
allocation and 207 under the world transform query. It executes fewer
instructions than the matched Assimp call and first maps one additional
code page. The timer encloses the application’s owned draws and placement
output after the parser has returned. The observed work belongs to the
detached output and its placement query.

## Assets detachment trial

The isolated consumer reused each tuple’s existing mapping when reading
selected Position, Normal, Tangent, color and UV fields. The initial
build exposed an unbound source lifetime in the read closure. Binding
that lifetime makes the three focused suites pass all 31 cases and strict
Assets library Clippy pass. The trial uses twenty fresh children per build
and case in each of two reversed rounds. Non-timing summaries agree.

| Asset | Before, µs | Trial, µs |
| --- | ---: | ---: |
| obj-grid-128.obj | 13622.5 / 13536.5 | 13396.0 / 13340.5 |
| stl-repeated-1024.stl | 648.0 / 641.5 | 633.0 / 640.5 |
| CesiumMan.gltf | 2080.5 / 2062.0 | 2008.0 / 2011.0 |

None of the changes exceeds both builds’ IQRs in the same direction in
both rounds. The trial is retired and its exact patch retained.

## Public and installed verification

Rust 1.95 workspace all-feature nextest passes 3,129 tests with six skips
in `7852fb6c-8266-400a-8b82-e4cf7123393c`. All 31 doctests, formatting,
Git diff checks and strict all-target Workspace, Assets and Renderer
Clippy pass. Assets passes 182 with one skip, Scene passes ten across the
four formats, glTF conformance passes eight with one export-only skip,
and Renderer passes 53 with 32 explicit-adapter skips. The fuzz library
passes 16 and its executable targets compile.

Ten actual archives match 616 Rust source members and their ten READMEs
byte for byte. All twelve offline configurations execute. The installed
independent format passes eight tests. Installed glTF conformance passes
eight with one export-only skip. The original public acceptance mapping
continues to cover precision, source identity, typed budgets, Validate
cancellation, reversible edits, and output lifetimes. The original 3×
timing criterion in U9 and R10 remains open.
[Public acceptance mapping](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)

The machine-local receipts use `borrowed-image-runtime-20261123`,
`direct-resource-labels-final-20261123-native-retry` and
`one-asset-corner-mapping-20261123-fixed` under
`target/review/format-depth-execution`.
