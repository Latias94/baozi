# Resource ownership, frame evaluation and import follow-up

This update follows the independent checks through `516f21a7`. It retains the
image-index allocation error as the import failure and makes MASK coverage use
one product comparison. The other changes address duplicate storage or work in
existing format and application paths.

## Behavior

- A refused 28-byte appearance index allocation remains the primary
  `SceneAllocation(BatchAllocationFailed)` cause when the Finalize observer
  also cancels. The last completed stage is `SelectionCompleted`. The 16- and
  32-byte relation scratch refusals still report `DraftBuilt` and retain their
  typed cause. The new appearance case reproduced the earlier control-only
  failure before the fix. [Import regressions](../../crates/baozi-format-gltf/tests/construction_failure.rs)
- The MASK shader compares the interpolated alpha relative to one origin per
  draw. The same fused residual comparison applies to constant and varying
  vertex values. Both SwiftShader and Apple Metal cover 0 then 240 pixels in
  the one-ULP increase case, where the earlier rule covered 1,128 then 240.
  The half-factor transfers match at 0 and 419 pixels, and the small-cutoff
  edge produces zero pixels with and without a white texture. Actual device
  packing and current WGSL were exercised on 588 fixtures per backend. All
  92 tested vertex-alpha increases preserved already covered pixels on each
  backend. The four larger grid controls preserve their full RGBA16F frames.
  [Renderer alpha policy](../../tools/consumers/render-wgpu/README.md#alpha-and-lighting)
- Linear translation between large nearby keys now interpolates the difference
  from the nearer key. Samples at `0.2` and the next F64 time both publish
  world X `214748364`. The original first sample was `214748366`. Existing
  endpoint residual tests pass. [Public frame regression](../../tools/consumers/assets/tests/evaluation.rs)
- Placement visits remember two recent matrices inline. Alternating visits
  fit the same work allowance as two initial leaf evaluations plus the visit
  count and shared ancestors. Work denial, cancellation, matrix bits and
  callback order are covered. The 4,096-distinct-leaf test still admits exactly
  one heap ancestor row. [Placement contract](../model/reading-scenes.md)

## Independent glTF comparison

The current Baozi observer replayed 81 earlier fixtures against Assimp 6.0.6
and the pinned Khronos Validator evidence. All acceptance decisions agree with
the previous Baozi source. All 60 successful observations have identical
published fields, including the eight official models. The rejected cases
can carry different private diagnostic detail.

A BoxTextured-derived fixture uses a 431-byte KTX2 file from the Khronos
KTX-Software v4.4.2 test suite. Its byte digest matches the published Git LFS
pointer. Both importers accept the base PNG and the optional BasisU variant
with a PNG fallback. Baozi publishes the same one-image output in both.
Baozi reports unsupported feature when BasisU is required or its core fallback
is absent. Assimp accepts the alternate KTX2 source. Khronos Validator
`2.0.0-dev.3.10` reports zero errors and two warnings on the three BasisU cases,
including its unsupported-extension warning. The extension's fallback rule is
specified by Khronos. [KTX fixture](https://media.githubusercontent.com/media/KhronosGroup/KTX-Software/v4.4.2/tests/testimages/alpha_simple_basis.ktx2) · [Khronos extension](https://github.com/KhronosGroup/glTF/blob/8e798b02d254cea97659a333cfcb20875b62bdd4/extensions/2.0/Khronos/KHR_texture_basisu/README.md#usage)

The glTF node preflight borrows the parsed child and root arrays in place,
retaining parent, cycle, ordering and selected depth checks. Core also reuses
the resolved geometry payload recipe and Position shape when it writes the
corresponding attribute. These are shared-data changes with the same checked
reference and precision boundaries. [glTF scope](../formats/gltf.md#explicit-restrictions)

## Consumer measurements

The consumer controls retain 20 calls after three warmups and reverse the run
order in the second round. All rows compare the same input under the same
Rust 1.100 opt-level 3 configuration. The image timer starts after material
compilation. The frame timer includes evaluation through the owned result.
Hashes and all local and world vertex coordinates are checked outside timing.

| Workload | Before median µs, rounds 1 / 2 | After median µs, rounds 1 / 2 | Output measure |
| --- | ---: | ---: | --- |
| Prepare 256 distinct 1×1 image variants | 1,418.396 / 1,452.917 | 1,025.646 / 989.083 | 256 equal image levels |
| Prepare 1,024 distinct 1×1 image variants | 10,599.084 / 10,467.125 | 4,011.104 / 4,058.334 | 1,024 equal image levels |
| Evaluate 32 targets over 3,072 consecutive vertices plus one explicit zero | 1,437.292 / 1,422.792 | 492.666 / 496.271 | 405,645 → 110,765 work units |
| Evaluate the same 3,072 vertices in two disjoint regions | 1,486.542 / 1,502.917 | 503.854 / 481.625 | 405,645 → 110,765 work units |
| Evaluate 96 shared vertices plus one explicit zero | 143.145 / 140.708 | 143.875 / 142.854 | 15,533 work units |
| Evaluate sparse streams that collectively cover all vertices | 1,360.813 / 1,290.021 | 1,193.542 / 1,243.896 | 405,645 work units |

The image-use index alone takes 3,946.271 / 4,011.729 µs on the 1,024-image
case. It records transfer use while validating the slots, eliminating the
second scan of all 1,024 materials for each image. Its allocation counts
against the existing live image capacity. The detached asset now shares the
encoded backing for exact matching Scene ranges with `Arc<Vec<u8>>`. A caller
can edit one image with `Arc::make_mut`. The Vec payload uses fallible
reservation and the Arc header uses standard library allocation. Different
declared media types remain independent decode obligations. Texture bindings
still resolve by image and transfer, and each unique variant is uploaded once.

| 32 declared images of one PNG | Before | After |
| --- | ---: | ---: |
| Detached encoded payload capacity | 6,303,744 B | 196,992 B |
| Active encoded admission | 6,303,744 B | 196,992 B |
| Prepared resident capacity | 11,195,264 B | 350,364 B |
| Mip variants | 32 | 1 |
| Mip work | 11,184,640 | 349,520 |
| Admission with a 200 KiB active encoded allowance | Rejected | Accepted |

All referenced mip output bytes agree with the control. Source declarations
and texture identities stay distinct. Changing the bytes reestablishes a
separate backing, and a conflicting media type still reports its image error.
[Renderer ownership](../../tools/consumers/render-wgpu/README.md)

The consumer measurements, shader readbacks and glTF inputs are under the
`resource-shared-diagnostics-20261123`, `mask-shared-rule-packed-20261123` and
`gltf-basisu-fallback-20261123` directories in `target/review/format-depth-execution`.

## Original Assimp comparison at `787aa7ed`

The original 14-case comparison uses Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Both rounds match 110 paths with
20 fresh processes retained per engine and path after three warmups. The
Baozi probe uses Rust 1.95.0, O3, ThinLTO and one codegen unit. Its SHA-256 is
`1bc28c3365bbee7dfe111bfbc4f90f2dab157e852e949dd24effcafbc747a0a9`.

| Stage | Paths | Within 1.2×, rounds 1 / 2 | Within 3×, rounds 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 19 | 27 / 27 |
| Prepare | 26 | 10 / 10 | 24 / 24 |
| Extract | 28 | 16 / 16 | 27 / 28 |
| Pipeline | 28 | 23 / 23 | 28 / 28 |
| Total | 110 | 68 / 68 | 106 / 107 |

These endpoint medians are in microseconds. The OBJ Prepare and STL Import
rows exceed 3× in both rounds. STL memory Extract exceeds it in round one.

| Endpoint | Baozi, rounds 1 / 2 | Assimp, rounds 1 / 2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| Single-triangle OBJ file Prepare | 27.542 / 25.541 | 5.500 / 5.375 | 5.008 / 4.752 |
| Single-triangle OBJ memory Prepare | 28.104 / 29.292 | 5.313 / 5.500 | 5.290 / 5.326 |
| Single-triangle STL memory Import | 54.313 / 52.854 | 17.479 / 16.750 | 3.107 / 3.155 |
| Single-triangle STL memory Extract | 1.875 / 1.667 | 0.584 / 0.583 | 3.213 / 2.858 |
| Single-triangle OBJ memory Pipeline | 159.354 / 176.188 | 863.271 / 882.146 | 0.185 / 0.200 |
| OBJ Grid128 memory Pipeline | 10,294.479 / 10,001.146 | 8,607.959 / 8,498.000 | 1.196 / 1.177 |
| GLB32 memory Pipeline | 333.480 / 292.730 | 200.000 / 185.042 | 1.667 / 1.582 |
| OBJ16384 memory Extract | 41.458 / 42.313 | 176.479 / 175.563 | 0.235 / 0.241 |

[All 220 endpoint medians and IQRs](2026-11-23-resource-ownership-and-frame-evaluation-lanes.csv)

The five Darwin memory comparisons use three fresh processes per engine
and case with `/usr/bin/time -l`. All five ratios are within 3×.

| Memory Pipeline | Baozi peak RSS, B | Assimp peak RSS, B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,533,760 | 26,886,144 | 0.466 |
| OBJ Grid128 | 29,097,984 | 38,076,416 | 0.764 |
| GLB32 | 4,833,280 | 3,014,656 | 1.603 |
| F64 PLY neighbors | 3,801,088 | 4,489,216 | 0.847 |
| STL1024 | 3,833,856 | 2,834,432 | 1.353 |

The same source passes 3,141 workspace tests with six skips, 31 doctests,
189 Assets tests with one skip, ten Scene tests, eight glTF conformance tests
with one skip, 55 Renderer tests with 32 adapter-specific skips, and 16 fuzz
library tests. All fuzz binaries check. Workspace, Assets and Renderer pass
strict Clippy and formatting. Ten local archives match 616 Rust source
members, and twelve offline feature-consumer configurations build.
