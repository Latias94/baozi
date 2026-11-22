# Preserve sparse morphs and reuse fixed-capacity geometry

The import path keeps sparse glTF morph overrides through Core and Assets.
The renderer preserves vertex sharing when a MASK material's cutoff determines
coverage for every fragment. Smooth normal generation limits exact replay to
the incident faces of uncertain vertices. The independent storage and
evaluation review reproduced these costs on `c54a98e3`.

## Public behavior

| Case | Previous observation | Integrated observation on `4ee40df8` |
| --- | ---: | ---: |
| 12,288 vertices, 32 one-row glTF morphs, peak live Import ledger | 13,323,481 B | 221,625 B |
| Same GLB, retained Core morph indices and values | 4,718,592 B | 512 B |
| Same GLB, detached Assets morph capacity | 4,718,592 B | 2,048 B |
| 256 × 256 textured MASK grid at cutoff zero, U16 chunks | 130,818 vertices across 2 chunks | 65,536 vertices in 1 chunk |
| Same grid, packed GPU geometry | 10,199,260 B | 5,498,924 B |
| 683 triangulated quads with F64 Corner colors, Scene output allowance | 281,456 B | 167,000 B |

The original 157,680 B GLB now loads under a 2 MiB live allowance. Its 32
explicit rows occupy 128 B of Core indices and 384 B of Core values. Assets
counts the actual capacities of both Vecs. Seam splits preserve each explicit
row with its exact bits, and absent rows read as zero. The dense control is
still dense. Both fixtures reproduce all positions and the same 12,397,
24,717 and 405,645 work units at zero, one and 32 active targets. Frame-wide
active-stream scratch is reused between draws and instances. Assimp's
`aiAnimMesh` exposes a dense stream when present. The existing sparse Scene
reader lets Baozi retain the same logical values without requiring that
physical representation. [Assimp 6.0.6 target representation](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/include/assimp/mesh.h#L478)

The two MASK grid orderings keep all 390,150 source corner mappings at the
one-chunk and 65,536-vertex limits. Chromium 158.0.8127.18 reads back the
production WGSL and packed buffers on SwiftShader and Metal. All four
images cover 2,304 pixels, with zero diagnostic pixels. The complete RGBA16F
bytes match the review's original control on each backend. Materials with
variable coverage still use their per-triangle alpha intervals.

The 683-quad edit rejects at 166,999 B and preserves the original Scene and
generation. It succeeds at 167,000 B with 4,098 output corners, area 683,
84,706 work actions and F64 color hash `eb2b21e66f1f39c5`. The temporary peak
in this case is 19,496 B. The terrain regression compares every generated
normal with independently accumulated integer cross products. It preserves
the smooth face order and finishes under the original 4,096-action limit.

Two release rounds alternate the `f8d46ad8` and `4ee40df8` workers on the same
32 × 32 cell terrain. Each variant keeps 20 fresh children per round after
three warmups, with matching geometry and normal observations. Median
memory Prepare times are in microseconds.

| Raised vertex height | `f8d46ad8` | `4ee40df8` |
| --- | ---: | ---: |
| 0.125 | 117.9380 / 109.0830 | 121.0625 / 115.8960 |
| Next F32 after 0.125 | 257.3330 / 251.4170 | 129.4790 / 125.8955 |
| 0.1 converted to F32 | 257.5420 / 246.2080 | 125.0625 / 125.6870 |

Import distinguishes a refused 416 B final deformation allocation from
a refused 4,093 B metadata allocation and a panic in a numeric-source
callback. The two allocator refusals yield `SceneAllocation(AllocationFailed)`
and `SceneAllocation(BatchAllocationFailed)`. A separate 4,000 B output
limit retains `CanonicalOutputBytes` with attempted value 4,468. Final
observer cancellation is supplemental when the deformation allocation has
already failed. The probe traces allocation ordinals separately with and
without the observer.

glTF now uses the common session resource registration also used by
independent formats. Repeated declarations share the acquired snapshot ID
and retain each original source locator. At 513 bytes the actual path remains
in the resource report with a generated Scene label. Selected animation
names enforce the caller's UTF-8 limit before dependency IO. The cumulative
string budget and selected-scene omission policy still apply.

## Ordinary comparison

The Rust 1.95.0 worker for `4ee40df8` has SHA-256
`26f440aafa7676556518aa0b82d61bedbd79c7b91843b36b4a020106e67b5f56`.
The original 14 cases and 110 paths run twice with 20 fresh children per
engine and path, after three excluded warmups. Assimp is 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Both rounds pass the original
model, field and precision checks. Baozi is faster on 61 and 59 paths,
within 1.2× on 70 and 69, and within 3× on 105 and 108. Selected absolute
medians are microseconds, round one followed by round two.

| Path | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 23.6040 / 22.4785 | 5.1460 / 4.6045 | 4.587 / 4.882 |
| OBJ1 memory Prepare | 21.2290 / 19.8335 | 4.6660 / 4.2090 | 4.550 / 4.712 |
| OBJ1 memory Pipeline | 165.8125 / 150.9585 | 811.9375 / 775.4995 | 0.204 / 0.195 |
| STL1 memory Import | 52.2705 / 41.3335 | 17.8330 / 14.1245 | 2.931 / 2.926 |
| STL1 memory Extract | 2.0210 / 1.2500 | 0.6040 / 0.4375 | 3.346 / 2.857 |
| PLY triangle1 file Extract | 1.7080 / 1.4375 | 0.5005 / 0.6040 | 3.413 / 2.380 |
| PLY triangle1 memory Extract | 1.7495 / 1.5840 | 0.5215 / 0.5630 | 3.355 / 2.813 |
| OBJ Grid128 memory Pipeline | 10,107.4170 / 10,000.7705 | 8,542.6665 / 8,546.7080 | 1.183 / 1.170 |
| GLB32 memory Import | 204.8335 / 210.2500 | 138.4165 / 134.0210 | 1.480 / 1.569 |
| OBJ16384 memory Extract | 41.6460 / 41.5835 | 177.7295 / 178.4165 | 0.234 / 0.233 |

OBJ1 Prepare still exceeds 3× in both I/O modes and rounds. Three small
Extract paths exceed it in round one. The previous integrated source had
81 and 80 paths within 1.2×. Both campaigns use the same clocks and compare
their integrated sources against matched Assimp runs.
[All 220 medians and IQRs](2026-11-23-storage-and-evaluation-lanes.csv)

All five selected Darwin `/usr/bin/time -l` whole-process peak RSS medians
pass, using three fresh memory Pipeline processes per engine and case.

| Case | Baozi bytes | Assimp bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,500,992 | 26,853,376 | 0.466 |
| OBJ Grid128 | 29,130,752 | 38,092,800 | 0.765 |
| GLB32 | 4,767,744 | 3,031,040 | 1.573 |
| PLY F64 neighbors | 3,735,552 | 4,489,216 | 0.832 |
| STL1024 | 3,784,704 | 2,834,432 | 1.335 |

## Prepare attribution and retired grouping trial

The current `4ee40df8` worker's first OBJ1 memory Prepare captures 17,717
instructions and 18 main-image code page mappings, all page-cache hits.
The normal generation subtree accounts for 3,279 instructions, Core edit
materialization for 4,440 and retained field writing for 2,768. The latter
two subtrees overlap. The worker passes the original model and precision
oracle and the trace has no gaps in the verified endpoint. The fixed
Assimp capture has 7,794 instructions and two main-image code mappings.

On `f8d46ad8`, the native trace records 17,935 Baozi instructions and
7,794 Assimp instructions for the matched first Prepare call. Their normal
generation subtrees contain 3,479 and 4,343 instructions. The entire calls
first map 18 and 2 main code pages. Reading the previously identified Baozi
pages earlier in the same binary moves the instrumented interval from
16.8540 / 14.9790 µs to 5.5625 / 6.7085 µs. This prices page residency under
the diagnostic clock. The ordinary comparison uses the existing clock and
fresh process without that intervention.
[Native attribution and residency experiment](2026-11-22-direct-profile-and-output-admission.md#cost-of-the-three-first-use-page-groups)

Assimp's worker applies `aiProcess_GenSmoothNormals` with a 175° maximum
smoothing angle. Its normal process installs a new array in the importer-owned
mesh, and its caught postprocess exception releases that Scene. Baozi transfers
the generated backing into the original Scene edit and qualifies field
dependencies, capacity, cancellation and publication while the original
Scene can still be recovered. An isolated Face append trial removed the
placeholder writes. Its two ordinary comparisons found zero repeated timing
gains. [Matched Assimp worker](../../tools/consumers/assimp/src/main.cpp)
· [Face append trial](2026-11-22-display-and-placements-qualification.md#three-isolated-source-trials)

The bounded direction binding trial grouped spatial-field discovery and
selected edit checks. Both reversed 24-path campaigns pass the original
oracles. No timing difference exceeds both Baozi IQRs and one microsecond
in the same direction twice. Two focused test failures also show altered
work and cancellation prefixes. The isolated patch is retired.

| Path | Reference Baozi µs | Trial Baozi µs | Assimp in trial rounds µs |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 24.3540 / 22.4165 | 20.3745 / 23.5205 | 4.3125 / 4.6455 |
| OBJ1 memory Prepare | 23.9585 / 24.1670 | 21.2915 / 22.8955 | 4.4785 / 4.5415 |

The measurements and source freezes use `storage-and-evaluation-20261123`,
`known-shapes-20261122` and `bounded-direction-binding-20261122` under
`target/review/format-depth-execution`. U9 remains open on timing.

## Source and archive verification

Rust 1.95.0 workspace nextest passes 3,119 tests with six existing skips,
run `d058e220-9140-4be4-8a40-7d6c16e08f1d`. All 31 doctests, strict
workspace, Assets and Renderer Clippy, formatting and diff checks pass.
Assets passes 181 with one existing skip and passes its separate 512-cell
workflow. Scene passes ten across the four maintained formats, Renderer
passes 52 with 31 named-adapter skips, and glTF conformance passes eight
with one existing export-only skip. The fuzz library passes 16 tests, and
all fuzz binaries compile.

The ten actual archives match 616 Rust members and ten READMEs byte for
byte. Twelve offline consumer configurations build and execute. Independent
format and glTF conformance each pass eight tests using the archives, with
one existing exporter skip in the latter.
