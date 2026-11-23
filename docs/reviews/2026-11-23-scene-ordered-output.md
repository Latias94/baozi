# Scene order and direct identity rotation

`45d14c39` exposes the mesh ordinal and contiguous primitive range through a
borrowed `LogicalMeshRef`. The comparison consumer uses the range to bind
placements to its detached draws. Assets uses the mesh ordinal to copy each
instance and the same range to initialize its draw directory. Each consumer
removes its temporary mesh hash table on the paths that built one. The
nonuniform glTF control retains instance order and draw references after Scene
destruction. The mixed OBJ control reads both ranges before and after a selected
edit, then verifies the copied instances and draws.
[Mesh readers](../../crates/baozi-core/src/canonical_scene/store/api/read/geometry.rs)
· [Mixed OBJ control](../../tools/consumers/assets/tests/selected_obj_depth.rs)

`5fd5a062` composes literal identity quaternions with direct scale and
translation. Both `w = 1` and `w = -1` take the same path when the other
components are positive zero. Multiplication by each scale preserves the
off-diagonal zero signs. The test checks both quaternion signs, negative zero,
subnormal scale and F64 translation bits. The same implementation serves
authored poses and sampled animation.
[Matrix implementation](../../crates/baozi-core/src/math.rs)

## Matched subset

Two reversed paired rounds compare the matrix change over 32 original
Extract and Pipeline paths against `45d14c39`. Both use 20 fresh children
per engine and path after three warmups. All model and precision checks pass.
The candidate reaches 3× on all 32 paths in both rounds. The reference has
three and five paths above 3×. No change moves beyond both Baozi IQRs and the
endpoint floor in the same direction twice. The full runs record three
Extract breaches per round on the same candidate executable.

| Extract path | Previous Baozi, µs | Direct rotation, µs | Matched Assimp, µs |
| --- | ---: | ---: | ---: |
| STL1 memory | 1.6460 / 1.9790 | 1.4165 / 1.5000 | 0.6665 / 0.5415 |
| PLY triangle1 file | 1.6880 / 2.0625 | 1.6250 / 1.8130 | 0.6250 / 0.6455 |
| F64 PLY neighbors memory | 1.8960 / 1.9795 | 1.5420 / 1.5830 | 0.6250 / 0.5830 |

## Original 110 paths and whole-process RSS

The Rust 1.95.0 worker for `5fd5a062` has SHA-256
`e48f76edef7c98628b8af431f51cf69ac8e014a34fed10661b6f58d6aa42d024`.
The paired trial and final committed build produce identical executable bytes.
The two original 14-case rounds use 20 fresh children per path and engine
after three warmups. The F32 and F64 Assimp 6.0.6 executables use
`a79ff6bbce54d3e01186a918dc6374ed55317426`. All model and precision checks pass.

| Stage | Paths | Within 1.2×, round 1 / 2 | Within 3×, round 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 19 | 27 / 27 |
| Prepare | 26 | 22 / 22 | 24 / 24 |
| Extract | 28 | 16 / 16 | 25 / 25 |
| Pipeline | 28 | 23 / 23 | 28 / 28 |
| Total | 110 | 80 / 80 | 104 / 104 |

Elapsed medians are in microseconds. The first five paths breach 3× in both
rounds. STL1 file Extract breaches it in round one, and PLY triangle1 memory
Extract breaches it in round two. The first STL1 memory Import median exceeds
3× by 21.5 ns. The per-path U9 timing requirement remains open.

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 24.6875 / 23.7710 | 4.9585 / 4.5210 | 4.979 / 5.258 |
| OBJ1 memory Prepare | 24.6040 / 23.5205 | 5.0210 / 4.6670 | 4.900 / 5.040 |
| STL1 memory Import | 43.6460 / 46.6460 | 14.5415 / 13.4790 | 3.001 / 3.461 |
| STL1 memory Extract | 2.1665 / 1.6245 | 0.6045 / 0.5210 | 3.584 / 3.118 |
| PLY triangle1 file Extract | 1.7710 / 1.5830 | 0.5415 / 0.5205 | 3.271 / 3.041 |
| STL1 file Extract | 1.7085 / 1.3750 | 0.5000 / 0.5000 | 3.417 / 2.750 |
| PLY triangle1 memory Extract | 1.5420 / 1.6250 | 0.5835 / 0.5000 | 2.643 / 3.250 |
| OBJ1 memory Pipeline | 167.6040 / 148.6040 | 797.1460 / 818.8330 | 0.210 / 0.181 |
| OBJ Grid128 memory Pipeline | 10,225.9585 / 10,237.2085 | 8,639.3125 / 8,581.8545 | 1.184 / 1.193 |
| GLB32 memory Pipeline | 305.6045 / 255.1040 | 195.0210 / 172.0620 | 1.567 / 1.483 |
| OBJ16384 memory Extract | 42.0835 / 43.0620 | 175.6875 / 179.0835 | 0.240 / 0.240 |

[All 220 medians and IQRs](2026-11-23-scene-ordered-output-lanes.csv)

Darwin `/usr/bin/time -l` observes three fresh memory Pipeline children per
engine and case. All five whole-process RSS medians meet the 3× ceiling.

| Case | Baozi, B | Assimp, B | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,517,376 | 26,886,144 | 0.466 |
| OBJ Grid128 | 29,097,984 | 38,092,800 | 0.764 |
| GLB32 | 4,751,360 | 3,031,040 | 1.568 |
| F64 PLY neighbors | 3,735,552 | 4,489,216 | 0.832 |
| STL1024 | 3,702,784 | 2,834,432 | 1.306 |

## Verification

Rust 1.95 passes 3,130 all-feature workspace tests with six existing skips in
`55f04449-0971-4efe-ba3a-a60161c80f31`, all 31 doctests, strict Workspace,
Assets and Renderer Clippy, formatting, and Git diff checks. Assets passes
182 tests with one skip, Scene passes ten, the glTF conformance consumer
passes eight with one exporter skip, and Renderer passes 53 with 32
explicit-adapter skips. The fuzz library passes 16 and its binaries check.

Ten archives match 616 Rust members and ten READMEs byte for byte. All
twelve offline feature configurations build and execute. The independent
format and installed glTF conformance suites pass eight tests each, with one
conformance skip. The source, package and performance receipts use
`identity-trs-final-20261123` in `target/review/format-depth-execution`.
