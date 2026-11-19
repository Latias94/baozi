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
