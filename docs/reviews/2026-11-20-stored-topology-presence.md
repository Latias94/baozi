# Retain topology presence with the primitive rows

Scene preparation can finish without discovering individual primitives when
the requested operation cannot change the topologies present. Previously,
each topology query folded eight stored counts to build the presence byte.
The [original STL1 trace](2026-11-19-selected-primary-field-edits.md#stl1-unchanged-prepare)
located a 16 KiB executable page fault in that fold after the start clock.
Its Prepare function already returned without starting the edit ledger.

Adding inline hints to the existing query moves the out-of-line call from the
public method through the table to its statistics helper in the linked
consumer. The three builds still contain a call. They stop at the linked-code
check before timing. The retained representation updates the presence byte
where the geometry adds or replaces a row. An edit that keeps the same topology
leaves its count alone. Counts allow the last replaced row of a given topology
to clear its bit without scanning siblings. The table's existing `u32` logical
mesh range ends bound those counts. The old `[usize; 8]` projection and its
explicit list of topology kinds are deleted. The public query is an inlined
read, with no out-of-line topology call in the original timed consumer.
[Geometry table](../../crates/baozi-core/src/canonical_scene/store/typed_storage/geometry/primitives.rs)

The linked reference and candidate differ only in the three Core production
files implementing this representation. Both include the PLY UV fix. The
comparison runs the original Prepare and Extract clocks and model oracles
on five cases in file and memory mode. Each series has twenty retained fresh
children per engine after three warmups. The second round reverses the
reference and candidate order. Eight improvements clear both builds' IQRs
in both rounds. All eight are Prepare paths that reach the unchanged summary.
No regression clears that screen twice.

| Prepare path | Reference Baozi µs R1 / R2 | Candidate Baozi µs R1 / R2 | Candidate-run Assimp µs R1 / R2 |
| --- | ---: | ---: | ---: |
| STL1 file | 1.2705 / 1.3125 | 0.5000 / 0.5205 | 0.2915 / 0.3125 |
| STL1 memory | 1.3745 / 1.3330 | 0.5000 / 0.5210 | 0.3960 / 0.3120 |
| STL1024 file | 1.4790 / 1.3750 | 0.5000 / 0.5210 | 1.2705 / 1.2500 |
| STL1024 memory | 1.3745 / 1.3125 | 0.5210 / 0.5410 | 1.2500 / 1.3335 |
| OBJ Grid2 file | 1.5005 / 1.4585 | 0.5625 / 0.5000 | 0.4165 / 0.4375 |
| OBJ Grid2 memory | 1.5625 / 1.4165 | 0.6040 / 0.5210 | 0.4165 / 0.4585 |
| F64 PLY file | 1.4580 / 1.4375 | 0.5000 / 0.4790 | 0.4375 / 0.4795 |
| F64 PLY memory | 1.3540 / 1.4170 | 0.4585 / 0.5000 | 0.5000 / 0.4580 |

OBJ1 Prepare needs a real edit. Its memory medians move from
28.4585 / 29.8960 to 27.1255 / 28.5830 µs, within both IQRs. STL1 memory
Extract also stays within dispersion. The repeated sub-microsecond Prepare
improvement applies to the actual elapsed comparison. The native page fault
from the prior binary provides the location, and its duration is kept as a
separate observation.

## Complete timing and memory

The release worker from `512b4136` matches the paired candidate byte for byte,
SHA-256 `b7015cdb5c44e24aa357a408eae3a1ce6ea30b63935c259b7509905eb5eb63dc`.
The final build removes one unused import. Its 607 runtime inputs match the
committed source. Both full rounds retain all 110 paths across the original
14 models and pass all model and scalar-precision checks. Each round has
60 paths faster than Assimp 6.0.6 and 71 within 1.2×. Five paths in the first
and six in the second exceed 3×. Four repeat across rounds: OBJ1 Prepare
file and memory, STL1 Import memory, and PLY triangle1 Extract memory.
[All medians and IQRs](2026-11-20-stored-topology-presence-lanes.csv)

| Endpoint | Baozi µs R1 / R2 | Assimp µs R1 / R2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| STL1 Prepare, file | 0.5000 / 0.5210 | 0.3545 / 0.3750 | 1.410 / 1.389 |
| STL1 Prepare, memory | 0.5000 / 0.5210 | 0.3330 / 0.3545 | 1.502 / 1.470 |
| STL1 Import, memory | 66.5000 / 71.7915 | 16.5000 / 16.5205 | 4.030 / 4.346 |
| STL1 Extract, memory | 1.7915 / 1.8955 | 0.6250 / 0.5625 | 2.866 / 3.370 |
| OBJ1 Prepare, file | 27.6460 / 26.7295 | 5.3960 / 5.1665 | 5.123 / 5.174 |
| OBJ1 Prepare, memory | 29.0415 / 28.2080 | 5.1665 / 4.6255 | 5.621 / 6.098 |
| PLY triangle1 Extract, memory | 1.8955 / 2.0210 | 0.6250 / 0.5625 | 3.033 / 3.593 |
| GLB32 Import, memory | 266.0000 / 260.5205 | 157.4790 / 154.9790 | 1.689 / 1.681 |
| Grid128 Pipeline, memory | 9,645.7915 / 9,662.4165 | 8,158.5210 / 8,247.3125 | 1.182 / 1.172 |
| OBJ16384 Extract, memory | 43.2090 / 40.4795 | 175.2295 / 169.2085 | 0.247 / 0.239 |

The five separate Darwin whole-child peak RSS comparisons range from
0.586× to 1.608×. Assimp's F32 and F64 executable identities stay fixed.
The preceding controlled subset qualifies the topology change's effect.
The full rounds measure the combined current source, including the PLY
column binding repair. Their ratios are not per-change speed estimates.
[RSS bytes](2026-11-20-stored-topology-presence-rss.csv) · [PLY repair](2026-11-20-ply-vertex-uv-aliases.md)

## Current-source verification

Rust 1.95.0 workspace nextest passes 3,095 tests with six skips, run
`dfdf4593-6372-48c8-9f60-3bde76148739`. All 32 doctests and strict workspace
Clippy across targets and features pass. Assets passes 164 tests with one
skip, the Scene consumer passes ten, and the direct glTF consumer passes eight
with one skip. The renderer default suite passes 43 tests with 26 explicit
adapter skips. The fuzz library passes 16 tests and all fuzz binaries check.
Workspace and consumer formatting and the diff check pass.

The package rehearsal verifies byte identity for 621 Rust files and ten
README files across ten `.crate` archives. It builds and runs 12 consumer
configurations. The independent format passes eight tests and archive glTF
conformance passes eight with one export-only skip. No release action is part
of the rehearsal.

Raw reports and link checks are under `target/review/format-depth-execution`
with the `stored-topology-presence-20261120` prefix. The unsuccessful link
experiments use the `inline-topology-{read,chain,leaf}-20261120` prefixes.
Current complete source, timing, memory and package receipts use
`stored-topologies-final-20261120` in the same directory.
