# Placement, import and rendering repairs

## Import and Scene

`665f6ce2` indexes labels emitted by custom dependency resolvers. The
index uses the dependency cache's bounded probing loop and stores row
ordinals. The first registered snapshot retains its ID and display label.
A later distinct authority with the same path receives a generated label.
The default resolver continues to use the normalized snapshot cache.

The public regression introduces 512 labels in reverse spelling order.
Before the change, the stock resolver completes and the pass-through one
reaches 600,014 attempted units against a limit of 600,000. Both complete
after the change. On the original 512-PNG glTF, the default resolver uses
431,708–431,725 units. The custom resolver uses 468,130–469,945, down from
approximately 3.44 million in the review. A budgeted run opens 513 files
and retains 512 requests with either resolver. Scene snapshot digests match.
In those two budgeted calls, custom resolution peaks at 3,714,961 B and
default resolution at 3,706,769 B. The difference is the metered index.
[Registration and label rules](../../crates/baozi-import/src/scope/resources.rs)

`223c3909` reports relation scratch allocation errors to the existing
output executor. Denying the 16 B palette buffer or the 32 B uniqueness
buffer after `Validate` yields `SceneAllocation(BatchAllocationFailed)`
and `DraftBuilt`. A `Finalize` observer can still supply a supplemental
cancellation. The normal requested/first-trusted rule governs settlement.
The test refuses the actual allocations in the glTF test process.
[Relation allocation](../../crates/baozi-core/src/canonical_scene/store/validation.rs)

`0d274529` admits bounded batches when looking for removed Tangent metadata.
Requesting cancellation in a 4,096-primitive edit used to reach the last
row. The regression now bounds scanning to 256 inspected rows from the
request and compares the original generation, digest and metadata backing.
`777a3e9c` skips owner sorting when metadata was written in owner order.
The existing repeated-key and per-owner key-order checks still operate on
that directory. Ordered and interleaved input controls retain the same
keys and values in canonical owner order.
[Cancellation scan](../../crates/baozi-core/src/canonical_scene/store/construction/node_scene/edit/profile.rs)
· [Metadata writer](../../crates/baozi-core/src/canonical_scene/store/typed_storage/profile/build/metadata.rs)

## Geometry and evaluation

`de8f6281` caches reusable ancestor matrices and keeps the last placement
inline. A parent with 4,096 leaf placements now completes at 144 B of
scratch, down from 589,968 B. The result matches the full world table by
matrix bits and placement order. `1ebd2b6b` and `d3293104` preserve stationary
LINEAR components and stationary quaternion segments during sampling.
The pose tests also cover varying axes, nonzero cubic derivatives and a
shortest-arc sample adjacent to the last key.
[Placement cache](../../crates/baozi-core/src/base_pose.rs)
· [Sampling regressions](../../tools/consumers/assets/tests/evaluation.rs)

`ad92b436` uses a bounded membership bitset when two selected primitives
have overlapping compact source vertex ranges. It invokes the original
grouping when the actual sets intersect or the span is too large for the
bitset. On the pinned three.js `female02.obj`, selecting primitives 0 and
2 takes 331 work actions and 42,080 B, down from 28,717 and 110,800 B.
It succeeds with 4,096 actions and 64 KiB. All 2,568 corner normals match.
The real shared selection of primitives 0 and 1 takes 90,428 actions
versus 90,404, at the same 368,920 B, with all 6,726 corner normals matching.
[Grouping](../../crates/baozi-postprocess/src/normals/shared.rs)

`76755dbe` skips runs without explicit rows when the active morph streams
are sparse. A separate frame-clock comparison builds the `de8f6281` and
`76755dbe` Assets sources with the same dependencies and Rust 1.95.0, O3,
ThinLTO and one codegen unit. Each round takes 20 evaluations after three
warmups. Loading, detachment, bit comparison and disposal are outside the
frame clock. Both rounds check every local and world coordinate and retain
590,496 output bytes per frame. Values below are median microseconds.

| 32 active targets, 12,288 vertices | Before | With sparse gaps | Work units, before → after |
| --- | ---: | ---: | ---: |
| One explicit row per target | 1,421.854 / 1,244.979 | 141.104 / 141.208 | 405,645 → 13,453 |
| Implicit zero rows | 1,250.687 / 1,245.896 | 139.459 / 141.604 | 405,645 → 12,429 |
| All rows explicit in the sparse encoding | 1,749.188 / 1,764.479 | 1,832.417 / 1,863.417 | 405,645 → 405,645 |
| Dense input | 1,509.938 / 1,543.063 | 1,527.729 / 1,540.896 | 405,645 → 405,645 |

The fully explicit sparse control slows by 83.2 and 98.9 µs, exceeding
both variants' IQRs of 25.2–34.6 µs. The dense control's changes fall
within dispersion. These inputs qualify the Assets evaluator separately
from the 110-path import and preparation comparison.

## MASK coverage

`8ef6b7e8` packs common zero alpha bounds for textured triangles wholly
below the cutoff. The original 256 × 256 striped grid retains all
390,150 source-corner mappings. Its geometry changes from 9,010,468 B in
two U16 chunks to 5,498,924 B in one and fits a 6 MiB allowance. The
full RGBA16F image matches the baseline on SwiftShader and Apple Metal,
with 288 covered pixels on the striped variant and 576 on the white one.

`67b647e3` compares filtered samples in the same alpha reference frame.
SwiftShader observes 31 then 752 covered pixels when one texel changes
from 254 to 255. Zero covered pixels disappear, down from 65. Apple Metal
observes 752 in both cases. A factor of 0.5 encoded as texture alpha or as
a material factor gives the same masks at the edge, crossing and uniform
controls. The 260-fixture matrix runs on each backend with no fragment
diagnostics. One existing Metal underflow appears when multiplying normal
vertex alpha by an 8-bit texture sample under a subnormal cutoff. Scaling
by exponent before multiplication restores the 1,128 covered pixels to
match the equivalent factor placement. An initial floating multiply for
the scale still reproduced the Metal failure. The final shader explicitly
raises the exponent, and all matched product controls pass.
[Renderer coverage contract](../../tools/consumers/render-wgpu/README.md)

## Original Assimp comparison

The exact `ad92b436` worker has SHA-256
`7035215e8cd162874184d4b7b146b0359f8d3786cf4a3ac9661da5dd5eb19821`.
The F32 and F64 Assimp 6.0.6 probes use
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Each of the two 14-case rounds
retains 20 fresh children per path and engine after three warmups. All
model, precision and output checks pass.

| Stage | Paths | Within 1.2×, round 1 / 2 | Within 3×, round 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 20 | 28 / 27 |
| Prepare | 26 | 22 / 22 | 24 / 24 |
| Extract | 28 | 16 / 15 | 26 / 25 |
| Pipeline | 28 | 24 / 24 | 28 / 28 |
| Total | 110 | 81 / 81 | 106 / 104 |

Elapsed medians are in microseconds. The first four paths exceed 3× in
both rounds. The next two exceed it in round two.

| Path | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 23.1255 / 25.1455 | 5.2290 / 4.7080 | 4.423 / 5.341 |
| OBJ1 Prepare, memory | 25.1040 / 25.4165 | 4.8545 / 5.0415 | 5.171 / 5.041 |
| STL1 Extract, file | 1.9790 / 2.1665 | 0.6040 / 0.6460 | 3.276 / 3.354 |
| STL1 Extract, memory | 1.8335 / 2.2290 | 0.5840 / 0.6045 | 3.140 / 3.687 |
| STL1 Import, memory | 51.1665 / 53.6875 | 17.1455 / 17.0420 | 2.984 / 3.150 |
| PLY1 Extract, memory | 1.8540 / 1.9375 | 0.6250 / 0.5835 | 2.966 / 3.320 |
| OBJ1 Pipeline, memory | 157.9790 / 163.6665 | 817.2915 / 841.8540 | 0.193 / 0.194 |
| OBJ Grid128 Pipeline, memory | 9,940.9585 / 9,607.7500 | 8,412.2715 / 8,303.1040 | 1.182 / 1.157 |
| GLB32 Pipeline, memory | 282.2290 / 291.8125 | 180.3130 / 191.3540 | 1.565 / 1.525 |
| OBJ16384 Extract, memory | 41.5625 / 41.0420 | 172.8755 / 173.8965 | 0.240 / 0.236 |

[All 220 medians and IQRs](2026-11-23-placement-and-import-repairs-lanes.csv)

| Memory Pipeline | Baozi RSS, B | Assimp RSS, B | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,451,840 | 26,886,144 | 0.463 |
| OBJ Grid128 | 29,065,216 | 38,092,800 | 0.763 |
| GLB32 | 4,784,128 | 3,031,040 | 1.578 |
| F64 PLY neighbors | 3,735,552 | 4,489,216 | 0.832 |
| STL1024 | 3,751,936 | 2,834,432 | 1.324 |

The five RSS medians use three fresh memory Pipeline processes and Darwin
`/usr/bin/time -l`. The preceding `76755dbe` qualification reached 103 and
104 paths at 3× and 80 and 81 at 1.2×. All five RSS checks passed at
0.465–1.576×. The two full campaigns give checkpoints for their exact
sources. The targeted work and budget cases above isolate the repairs.

Earlier matched Processor Trace captures identify the source of the
small-call costs. OBJ1 normal generation takes 3,278 Baozi instructions
and 4,343 Assimp instructions. The full Prepare takes 17,422 and 7,794
and first maps 18 versus two code pages. Baozi spends 4,220 instructions
in Core edit materialization, including 2,768 in retained field setup.
The STL1 Import session spends 26,610 of its 48,277 instructions in Core
materialization, 6,932 of those in the construction head. Binary STL field
reads account for 256 instructions. This input allocates zero relation
scratch. The trace describes the measured earlier executable. The two
ordinary time rounds above describe `ad92b436`.
[Stage and code-page trace](2026-11-23-positioned-ledger-trial.md)

## Source verification

Rust 1.95.0 all-feature workspace nextest passes 3,136 tests with six
existing skips (`c2fc44cc-a2c4-4fed-b2e7-9ec659f74f26`). All 31 doctests,
strict workspace and consumer Clippy, formatting and diff checks pass.
Assets passes 185 tests with one skip. Scene passes ten, glTF conformance
passes eight with one skip, Renderer passes 53 with 32 named native-adapter
skips, and the fuzz library passes 16. The fuzz binaries check. WebGPU
readbacks above use Chromium's SwiftShader and Apple Metal backends.

The ten local archives match 616 Rust members and ten READMEs. All twelve
offline configurations pass, including eight independent-format tests and
eight installed glTF conformance tests with one exporter skip. The release
and qualification freezes contain 602 and 1,085 inputs respectively.
Receipts are under `placement-import-followups-final-20261123` in
`target/review/format-depth-execution`. All product and extension acceptance
examples remain covered. U9 stays open on the per-path timing ceiling.
