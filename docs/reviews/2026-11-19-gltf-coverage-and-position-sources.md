# glTF mask coverage and selected position sources

Khronos glTF Validator `2.0.0-dev.3.10`, Assimp 6.0.6 at `a79ff6bb`, and
the Baozi public importer read the same eight fixtures. The Assimp observer
uses the F32 build with no postprocessing flags. Each result retains the
input hash. The read values below are from the material bound to the test
triangle. The Assimp observer also reports an implicit default material.

| Input | Validator errors / warnings | Assimp | Previous Baozi | Current Baozi |
| --- | ---: | --- | --- | --- |
| Mask cutoff `1` | 0 / 0 | `1` | `1` | `1` |
| Mask cutoff `1.00000001` | 0 / 0 | `1` | `1` | `1.00000001` |
| Mask cutoff `1.5` | 0 / 0 | `1.5` | `1.5` | `1.5` |
| Mask cutoff `1e100` | 0 / 0 | Positive infinity | Invalid document | `1e100` |
| Mask cutoff `-1e-50` | 1 / 0 | Zero | Negative zero | Invalid document |
| Positionless primitive in the omitted scene | 0 / 1 | One mesh | Invalid document | One mesh |
| Positionless primitive in the selected scene | 0 / 1 | Rejected | Invalid document | Unsupported position source |
| Dangling accessor in the omitted positionless primitive | 1 / 1 | One mesh | Invalid document | Invalid document |

The inclusive glTF `alpha >= alphaCutoff` comparison lets alpha one pass
cutoff one and discards it at every cutoff above one. F32 rounding at JSON
decode previously moved one input across this boundary and admitted a negative
cutoff by rounding it to zero. Decoding now checks the source value in F64 and
stores a canonical `AlphaMode` immediately. The previous format-private mask
projection is gone. Scene reads and snapshots retain the F64 cutoff. Under the
same v1 snapshot schema, only a mask row emits cutoff bits. The independently
encoded opaque point-scene vector shrinks from 1,230 to 1,225 bytes.
[Khronos alpha coverage](https://github.com/KhronosGroup/glTF/blob/8e798b02d254cea97659a333cfcb20875b62bdd4/specification/2.0/Specification.adoc#alpha-coverage)

The renderer rounds the fragment comparison threshold upward to F32. The
next F32 value above one handles all cutoffs above one for fragment alpha in
the closed unit interval. Import still retains the original F64 value.

The global pass validates authored references and bounds for present
`POSITION` accessors. The selected primitive owns the requirement for a
position source Baozi can represent. Its typed capability error includes the
source primitive's byte range and arrives before dependency IO. Omitting that
primitive through scene selection leaves the selected triangle intact.
[Khronos mesh primitives](https://github.com/KhronosGroup/glTF/blob/8e798b02d254cea97659a333cfcb20875b62bdd4/specification/2.0/Specification.adoc#meshes)

Replaying all 38 previous fixtures preserves their acceptance results and
every recorded scene value on the 26 successes. That set includes eight
official samples and nine invalid controls. The focused Rust 1.95.0 suite
passes 1,304 tests with six skips. It includes glTF and GLB mask readback,
the omitted and explicit selection checks, and independent snapshot framing.

Machine-local receipts are in
`target/review/format-depth-execution/gltf-validator-differential-20261119`,
with the `coverage-selection` fixture, Validator and loader records. The
Baozi observer SHA-256 is
`a389e91af50dcb31d134b6262cb712efdde62eb7b32435d092795cf5adf28005`.
