# Retain glTF camera projection parameters in F64

Baozi now imports the two legal camera inputs that previously failed when
the clipping planes narrowed to F32. Core keeps one F64 projection value per
camera. The checked constructor establishes its parameter constraints and the
glTF adapter classifies the error. The renderer builds the projection matrix
at the same width and applies the existing device scalar limits at upload.
[Camera source contract](../formats/gltf.md#camera-projection-capability)
· [Canonical camera semantics](../adr/0040-camera-and-light-canonical-semantics.md)

## Three-way replay

The replay uses Khronos Validator `2.0.0-dev.3.10` and Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. The same 55 observations cover
54 distinct primary files and all captured sidecars. All eight official
sample assets import. Baozi accepts 37 of the 43 observations with zero
Validator errors, up from 35. It rejects all 12 with Validator errors.
[Earlier comparison and executable pins](2026-11-19-gltf-validator-assimp-differential.md)

| Input | Validator errors / warnings | Previous Baozi near / far | Current Baozi near / far | Assimp F32 near / far |
| --- | ---: | --- | --- | --- |
| Orthographic near `1e-50` | 0 / 0 | Projection capability refusal | `1e-50 / 10` | `0 / 10` |
| Orthographic near `1e-40` | 0 / 0 | `9.99994610111476e-41 / 10` | `1e-40 / 10` | `9.99994610111476e-41 / 10` |
| Perspective planes `1 / 1.00000001` | 0 / 0 | Projection capability refusal | `1 / 1.00000001` | `1 / 1` |

Assimp stores its glTF camera parameters as `float` and copies the clipping
planes into `aiCamera`. Its observed acceptances explain the practical
compatibility difference. Baozi preserves the distinct values so readers
can make their own projection decisions.
[Assimp camera declaration](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Asset.h#L629-L651)
· [Assimp camera reader](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Importer.cpp#L998-L1008)

The other 52 observations retain their acceptance and successful values.
Two camera refusals report the specific operand from the checked constructor.
A negative orthographic near plane remains an invalid document. A field of
view of at least π remains an unsupported perspective projection. Five
other zero-error observations concern animation target rules, the required
animation-pointer extension, and selected texture or position sources.
The replay retains warnings and incomplete extension support in the official
Validator output. It preserves the typed cause on each rejected input.
[Animation extension rules](https://github.com/KhronosGroup/glTF/blob/8846b1aa225dd8430322c03150919df47e3122ae/extensions/2.0/Khronos/KHR_animation_pointer/README.md#extension-usage)

## Public boundaries

The two projection variants retain F64 fields through authoring, Scene reads,
unit conversion and snapshot v1. The pinned spatial transcript grows from
743 to 759 bytes and still takes 82 snapshot work units. Its camera bits
participate in the digest, including a one-bit difference between two F64
far planes with the same F32 rounding. Unit conversion rejects when the
retained values cannot preserve a valid depth interval. The renderer's
perspective depth coefficient can be finite even when the intermediate
product of the near and far planes would overflow F64.

Focused nextest passes 39 Core spatial tests, seven glTF camera tests and
five Postprocess spatial tests. The glTF tests exercise both JSON and GLB,
including signed orthographic magnifications, exact plane bits, the
capability failure and invalid-source precedence.

The renderer's default suite passes 46 tests with 27 named-adapter skips.
It checks the finite perspective matrix at far `1e308` and the typed F32
upload refusal for an orthographic depth offset derived from `1e-50`.

The Rust 1.95.0 workspace passes 3,105 tests with six skips and all 32
doctests. Assets passes 165 tests with one skip, the independent Scene
consumer passes ten, and glTF Conformance passes eight with one skip. The
fuzz library passes 16 tests and all fuzz binaries check. Strict workspace,
Assets and Renderer Clippy pass, as do workspace and consumer formatting.

Machine-local evidence uses `f64-camera-20261120` and
`gltf-validator-differential-20261119/camera-source-precision-20261120-*`
under `target/review/format-depth-execution`.

## Integrated timing and memory

The `8c22a408` integrated release executable has SHA-256
`67dbed23a89a7a97620c9fb0cfa0ba0d5c01c3d9c953d13ab2073b3ebd053cb7`. It includes
Position ownership, convex triangulation and direct mesh draw ranges. Two
ordinary rounds retain 20 fresh children per path and engine after three
warmups. The original geometry and precision observations pass on all 110
paths in each round. Baozi is faster on 60 and 62 paths and is within 1.2× on
68 in each round. Eight and nine paths exceed 3×, with seven in both rounds.
Medians below are in microseconds.
[All 220 path medians and IQRs](2026-11-20-gltf-projection-precision-lanes.csv)

| Endpoint | Baozi R1 / R2 | Assimp 6.0.6 R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 25.6250 / 24.5005 | 5.0000 / 4.6040 | 5.125 / 5.322 |
| OBJ1 Prepare, memory | 27.8130 / 25.1670 | 4.7920 / 4.3540 | 5.804 / 5.780 |
| STL1 Import, memory | 60.0205 / 59.7505 | 15.4790 / 13.9585 | 3.878 / 4.281 |
| STL1 Extract, memory | 1.8545 / 1.6460 | 0.4790 / 0.4580 | 3.872 / 3.594 |
| PLY1 Extract, file | 1.7915 / 1.7500 | 0.5210 / 0.5415 | 3.439 / 3.232 |
| PLY1 Extract, memory | 1.8540 / 1.7290 | 0.5210 / 0.5205 | 3.559 / 3.322 |
| F64 PLY neighbors Extract, file | 1.6665 / 1.6660 | 0.5000 / 0.5000 | 3.333 / 3.332 |
| GLB32 Import, memory | 281.5210 / 250.2505 | 161.0415 / 148.5835 | 1.748 / 1.684 |
| Grid128 OBJ Pipeline, memory | 10,163.3745 / 10,138.3540 | 8,513.7500 / 8,581.1875 | 1.194 / 1.181 |
| OBJ16384 Extract, memory | 42.6875 / 41.7290 | 178.2705 / 174.7500 | 0.239 / 0.239 |

All five Darwin whole-child RSS checks pass. The table gives actual median
bytes, using the original memory Pipeline inputs with three runs per engine.

| Model | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,695,872 | 26,886,144 | 0.584 |
| Grid128 OBJ | 25,559,040 | 38,060,032 | 0.672 |
| GLB32 | 4,947,968 | 3,047,424 | 1.624 |
| F64 PLY neighbors | 3,801,088 | 4,472,832 | 0.850 |
| STL1024 | 3,915,776 | 2,818,048 | 1.390 |

The two timing rounds describe this integrated executable. The paired Position
experiment and the independent convex ring and material lookup measurements
provide the isolated effects of those source changes.
[Position and draw ownership](2026-11-20-position-and-draw-ownership.md)
· [Convex rings](2026-11-20-linear-convex-triangulation.md)
· [Material lookup](2026-11-19-repair-revalidation-results.md#obj-material-names)

The same revision's offline rehearsal verifies ten archives with 621 exact
Rust members and executes all 12 installed feature configurations. The
independent format passes eight tests. The installed glTF consumer passes
eight tests with one export-only skip.
