# Read glTF version components as decimal integers

Khronos defines `asset.version` and `asset.minVersion` as two decimal components
separated by a dot. Leading zeros are legal. Baozi previously rejected these
spellings, and its content detector counted decoded characters in a fixed buffer.
Both entry points now use the same numeric reader. The 2.x support policy, the
documented component-value limit of 999,999,999, and the requirement that the
minimum version does not exceed the asset version remain in force.
[Khronos asset schema](https://github.com/KhronosGroup/glTF/blob/8e798b02d254cea97659a333cfcb20875b62bdd4/specification/2.0/schema/asset.schema.json)
· [Baozi profile](../formats/gltf.md#version-metadata-and-resource-uris)

Each file contains the same triangle with F32 positions. The table records the
Khronos Validator 2.0.0-dev.3.10 result, both Baozi runs, and Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`.

| `version` | `minVersion` | Validator | Baozi `8d97084d` | Current Baozi | Assimp |
| --- | --- | --- | --- | --- | --- |
| `2.0` | absent | Zero errors or warnings | Loaded | Loaded | Loaded |
| `2.00` | absent | Zero errors or warnings | `InvalidDocument` | Loaded | Loaded |
| `02.0` | absent | Zero errors or warnings | `InvalidDocument` | Loaded | No suitable reader |
| `2.0000000000` | absent | Zero errors or warnings | `InvalidDocument` | Loaded | Loaded |
| `2.0` | `2.00` | Zero errors or warnings | `InvalidDocument` | Loaded | Loaded |
| `2.1` | `2.01` | One unknown-minor warning, zero errors | `InvalidDocument` | `UnsupportedFeature` | Loaded |

The five accepted Baozi cases agree in retained width, draw and placement counts,
three observed tuples, bounds and area of 0.5. The Assimp loader at this revision
checks the first character of the version. Baozi also checks the requested minimum
against its 2.0 implementation.
[Assimp asset reader](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Asset.inl#L1978-L1993)

On Rust 1.95.0, all 581 glTF tests, strict all-target Clippy and package format
checks pass. The tests cover JSON and GLB, minimum-version ordering, malformed
components, and no-suffix detection with an escaped dot and a padded version.
Fixture hashes, the six raw observations, the release build identity and the
verification logs are under `target/review/format-depth-execution` with the
`gltf-version-spellings-20261122` prefix.
