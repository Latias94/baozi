# Recheck glTF mask coverage, morph normals and topology lowering

This qualification covers `70940d2b`, using Khronos Validator `2.0.0-dev.3.10`
and Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.
The three observers answer different questions. Validator reports document
issues. Assimp shows what its loader represents. Baozi's public Scene reads
and device packing show whether the loaded data still produces the intended
result. [Earlier comparison](2026-11-19-repair-revalidation-results.md)

## glTF behavior

The public observer replays 55 observations across 54 distinct primary files.
Baozi accepts all eight official assets and 35 of the 43 observations for which
Validator reports zero errors. It rejects all 12 observations with Validator
errors. The eight remaining declines concern three camera projection or precision
boundaries, a required animation-pointer extension, two invalid animation-target
forms, a selected texture without a supported source, and a selected primitive
without a position source. Assimp accepts seven of those inputs, including the
animation paths it reads as core node channels. The Validator warns about the
unknown core path and has incomplete support for `KHR_animation_pointer`.
[Input and output details](2026-11-19-repair-revalidation-results.md#gltf-camera-and-animation-boundaries)

A complete extensionless glTF probe defers inconclusive signatures to forced
parsing. The JSON parser recognizes escaped keys. Automatic detection still
requires a positive match. A definitive contrary signature remains a forced
contradiction. [Forced selection contract](../adr/0029-format-detection-stable-input-and-failure-contract.md)

`a752f402` stores one F64 base alpha alongside F32 RGB. The base alpha and cutoff
survive decoding, Scene reads, the v1 snapshot and detached material output.
Device compilation derives an inclusive comparison in the vertex and texture
alpha product's domain. Every mask fixture has zero Validator errors and
warnings, and Assimp loads the three positions in every fixture. Assimp's F32
material stores `1.00000001` as `1.0` and stores both neighboring F64 cutoffs
around `0.7` as the same F32 value. [Khronos alpha coverage](https://github.com/KhronosGroup/glTF/blob/8e798b02d254cea97659a333cfcb20875b62bdd4/specification/2.0/Specification.adoc#alpha-coverage)

The independent Chromium SwiftShader readback uses Baozi's packed vertices,
material bytes and repository WGSL. It passes all 16 fixtures, including
texture and vertex alpha products. The 64×64 target covers 2,016 pixels for
`0.7 / 0.7`, `0.75 / 0.75`, and `1 / 1`. The F64 successor of `0.7` as cutoff
with base alpha `0.7`, and the cutoffs `1.00000001` and `1.5` with base alpha
`1`, each cover zero. No shader diagnostic fires. The named native-adapter
suite is skipped in the default renderer run. The readback covers the shader
and actual `DevicePlan` bytes through SwiftShader.

`70940d2b` treats an omitted morph increment as zero and removes the separate
normal-coverage table. The original Khronos `MorphPrimitivesTest` retains all
30 vertices. Its evaluated positions, world normals and orientation agree with
an explicit zero Normal delta. The device plan produces two draws and 32
triangles. Assimp observes two meshes and 30 vertices in the same source.
The remaining frame checks still require the actual base fields for the
requested tangent or shading operations. [Khronos morph rules](https://github.com/KhronosGroup/glTF/blob/8e798b02d254cea97659a333cfcb20875b62bdd4/specification/2.0/Specification.adoc#L1407-L1416)

## Shared input and geometry work

On the 147,456-byte GLB, `81765ac2` caps stream growth at the effective resource
ceiling. An accurate file hint previously tried to reserve 262,144 bytes under
a 196,608-byte live limit. Exact, Hint and unknown-length modes now produce the
same one-face Scene with an observed peak of 168,780 bytes. Core owns the actual
profile limit checks and retains source origins across metadata-only edits.

`85bf464e` keeps triangle origins and face offsets while lowering topology.
Core writes final indices from those origins. Temporary projected indices
are built for requested normal or tangent kernels. On the original 1,024-face
Fan, the public edit retains all 1,025 positions bit-for-bit and produces every
expected triangle index. Consumed work falls from **15,375 to 9,231 actions**,
and peak staging falls from **32,772 to 20,480 bytes**. These are observed
work and capacity, with no isolated elapsed claim for the Fan.

## Current timing and memory

Two ordinary rounds on all 14 original models retain twenty fresh children per
path and engine after three warmups. All 110 paths per round pass the original
model and precision observations. Baozi is faster on 62 and 59 paths. Seventy
and 69 paths are within 1.2×. Seven and eight paths exceed 3×, with seven common
to both rounds. The repeated paths are listed first, followed by the round-two
glTF Extract and three larger controls. [All measured medians and IQRs](2026-11-20-gltf-and-topology-revalidation-lanes.csv)

| Endpoint | Baozi µs R1 / R2 | Assimp µs R1 / R2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 25.5625 / 26.9795 | 4.9165 / 5.4795 | 5.199 / 4.924 |
| OBJ1 Prepare, memory | 27.2290 / 26.4380 | 4.9795 / 4.9170 | 5.468 / 5.377 |
| STL1 Import, memory | 57.7085 / 59.9795 | 14.3750 / 14.7500 | 4.015 / 4.066 |
| STL1 Extract, file | 1.6040 / 1.6250 | 0.5000 / 0.5000 | 3.208 / 3.250 |
| STL1 Extract, memory | 1.3960 / 1.5620 | 0.4170 / 0.4795 | 3.348 / 3.258 |
| PLY triangle1 Extract, file | 1.4590 / 1.7085 | 0.4585 / 0.5415 | 3.182 / 3.155 |
| PLY triangle1 Extract, memory | 1.8750 / 1.7500 | 0.5835 / 0.5415 | 3.213 / 3.232 |
| GLB1 Extract, file | 2.1255 / 2.2710 | 0.7710 / 0.7500 | 2.757 / 3.028 |
| GLB32 Import, memory | 259.8335 / 264.7710 | 160.7295 / 160.6670 | 1.617 / 1.648 |
| OBJ Grid128 Pipeline, memory | 10,203.7085 / 10,257.6040 | 8,494.2710 / 8,482.6880 | 1.201 / 1.209 |
| OBJ16384 Extract, memory | 42.8330 / 42.8330 | 174.6875 / 181.1455 | 0.245 / 0.236 |

Five Darwin whole-child RSS ratios are **0.583, 0.671, 1.624, 0.849, and 1.366**
for OBJ16384, OBJ Grid128, GLB32, F64 PLY and STL1024, respectively.
The ordinary run measures the integrated changes. The previous executable's
trace found 23,308 versus 7,790 OBJ1 Prepare instructions, with the normal
subtrees at 3,828 versus 4,343 and Baozi's shared `build_geometry` subtree
at 7,334. STL1 Import retired 81,106 versus 85,307 and touched 37 versus three
main text pages on first use. The PLY Extract trace located consumer-owned
output construction and one first-use text page. These captures direct work
toward the owning boundaries. The original timing criterion remains open.
[OBJ/STL trace](2026-11-20-edited-profile-ownership.md#first-use-trace) · [PLY Extract trace](2026-11-20-ply-single-triangle-extraction.md)

## Verification

Rust 1.95.0 passes 3,099 workspace tests with six skips, 32 doctests, all-target
all-feature workspace Clippy with warnings denied, and formatting checks.
Assets passes 164 with one skip, Scene passes ten, glTF Conformance passes
eight with one skip, and the default renderer passes 45 with 27 named-adapter
skips. Assets and Renderer pass strict Clippy. The fuzz library passes 16 tests
and all fuzz binaries check successfully. The first workspace run had an STL
snapshot assertion that still used F32 alpha. Its F64 expectation passes on
the integrated sources.

The offline package rehearsal verifies ten archives, 621 exact Rust source
members, 12 installed feature configurations, eight independent-format tests,
and eight direct glTF tests with one skip. The 607 runtime inputs match
`70940d2b`. The linked worker SHA-256 is
`edbc2229860cc06f647cf44f2f6c8cdae62aa666004d1a08e3551c37a05efb04`.
The machine-local receipts use `review-followup-final-20261120` and
`review-followup-pixels-20261120` under `target/review/format-depth-execution`.
