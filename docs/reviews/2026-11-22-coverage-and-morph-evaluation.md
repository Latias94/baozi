# Texture mask coverage and active morph evaluation

## Vertex alpha and texture coverage

The two lit triangles render the same RGBA16F image as their constant-one-alpha
control. The original shader still rejects the frame because interpolation
rounds some alphas above one. The fragment now calculates opacity for Blend
and uses one for Opaque and surviving Mask fragments. Source vertex alpha is
checked during packing. Blend bounds the interpolated vertex value to the unit
interval before applying the material and texture factors.

Mask coverage uses the first corner's alpha interval to bound perspective
interpolation before multiplying by the sampled alpha. A white texture keeps
the opaque region. A texture with a transparent stripe still removes that
region. The two F32 bounds use the spare position and normal components in
the same 64-byte vertex. The plan reuses equivalent intervals and shares the
same local vertex for ordinary corners. With actual conflicting intervals, it
accounts for each extra local vertex and scratch allocation.
[Mask implementation](../../tools/consumers/render-wgpu/src/shaders/material.wgsl)
· [Packed interval contract](../../tools/consumers/render-wgpu/README.md#shading-and-frame-contract)

The original glTF files match their Khronos Validator receipts. Readback uses
the renderer's packed geometry, uniforms and WGSL in Chromium WebGPU
158.0.8127.18. Each cell gives the original and repaired result.

| Original case | SwiftShader | Apple Metal |
| --- | ---: | ---: |
| Lit Opaque and Mask diagnostic fragments | 48 → 0 | 25 → 0 |
| White texture, entirely above the cutoff | 596 → 1,128 pixels | 313 → 1,128 pixels |
| White texture, entirely below the cutoff | 260 → 0 pixels | 340 → 0 pixels |
| Striped texture, above the cutoff | 464 → 911 pixels | 180 → 911 pixels |
| Striped texture, below the cutoff | 191 → 0 pixels | 271 → 0 pixels |

The lit cases keep 2,352 covered pixels and the constant-alpha image hash.
Both varying-alpha texture cases above the cutoff match their respective
constant-alpha controls byte for byte. Crossing gradients keep partial
coverage. CPU regressions cover repeated intervals, RGB-only textures,
signed zero, first-corner reuse across chunk splits and exact geometry
budgets. In the split control, the output fits the original eleven-vertex
allowance. Each backend passes 28 readbacks, including Blend controls and
identical U16 and U32 images after forcing triangle-sized chunks.

## Morph data lifetime and frame work

A `ValidatedScene` supplies finite morph deltas. Extraction writes them in
detached vertex order. `replace_draws` checks the correspondence and
finiteness of caller-supplied data before installing it. The evaluator still
checks target indices against the effective weights because callers can edit
mesh defaults and instance overrides. It visits selected streams in input
order for compensated summation. Zero weights and frame attributes outside
the requested policy incur no per-vertex work. An inactive draw allocates
no stream selection buffer. The normal-map policies still check conflicts
from active tangent deltas.
[Draw installation](../../tools/consumers/assets/src/buffers.rs)
· [Frame policy](../../tools/consumers/assets/src/evaluation.rs#L33)

Assimp 6.0.6 also installs morph target data during loading. Its glTF adapter
produces absolute animated meshes by adding each decoded delta to the base
field. Baozi retains relative deltas and signed weights for application
evaluation. The upstream control inputs match the fixed Assimp source bytes.
[Assimp glTF target installation](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Importer.cpp#L696-L763)

| Fixed Assimp asset | Vertices | Inactive work units | First target active work units |
| --- | ---: | ---: | ---: |
| AnimatedMorphCube | 24 | 335 → 47 | 335 → 77 |
| AnimatedMorphSphere | 1,876 | 24,411 → 1,899 | 24,411 → 3,781 |
| MorphStressTest | 1,528 | 50,487 → 1,591 | 50,487 → 3,151 |

All three unchanged base poses fit the original 20,000-unit allowance. The
local and world position hashes agree before and after, including when the
first target is active. Each inactive draw also matches the control that
removes its morph streams. `MorphStressTest` retains 73,960 output bytes in
both runs. The numbers measure metered work in the Assets evaluator.

Rust 1.95.0 passes 178 Assets tests and 52 renderer tests, plus strict
Clippy, formatting and the focused OBJ tetrahedron regression. The constant
cubic translation regression passes in the Assets suite. The native renderer
suite skips 31 tests that require a named DX12 or Vulkan adapter. Machine-local
receipts use `inactive-morph-20261122`, `mask-and-opacity-20261122` and
`consumer-repairs-20261122` under `target/review/format-depth-execution`.
[Tetrahedron and animation controls](2026-11-22-animation-interval-and-smoothing-qualification.md)

## Complete Assimp comparison

The `e6ec52fd` worker passes both original 14-case, 110-path geometry and
precision rounds. Eighty paths per round are within 1.2× Assimp 6.0.6, and
107 per round are within 3×. Medians are microseconds, round one / round two.

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 24.0000 / 24.7500 | 5.0625 / 5.0205 | 4.741 / 4.930 |
| OBJ1 memory Prepare | 25.2710 / 23.7290 | 4.7500 / 5.0630 | 5.320 / 4.687 |
| STL1 memory Import | 59.2290 / 55.0205 | 18.6250 / 17.1460 | 3.180 / 3.209 |
| Grid128 memory Pipeline | 9,427.8960 / 10,015.1455 | 8,157.3960 / 8,548.6455 | 1.156 / 1.172 |
| GLB32 memory Import | 237.8120 / 251.2710 | 155.9785 / 150.1460 | 1.525 / 1.674 |
| OBJ16384 memory Extract | 42.2085 / 42.2705 | 169.1250 / 175.3540 | 0.250 / 0.241 |

Five Darwin peak RSS comparisons, using unchanged memory Pipeline commands,
range from 0.464× to 1.587×. The ten archives still match the final revision's
619 Rust source files and READMEs byte for byte. The sources used by the
twelve offline configurations and independent-format and glTF suites also
match the tested package snapshot. The consumer changes have their own
verification above. The ordinary worker SHA-256 is
`5d51ff7a3c1a509110f82a2e3e0bd2d473858b35d5dae7edfb5886fb8deb00df`.
U9 remains open on the three timing paths. [All 220 medians and IQRs](2026-11-22-coverage-and-morph-lanes.csv)
