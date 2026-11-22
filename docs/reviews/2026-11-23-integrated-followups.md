# Qualify placement, sparse decoding and MASK follow-ups

The integrated `0ed9366b` source retains sparse morphs through import and
detached output, evaluates only the ancestors needed by placement queries,
and preserves high-precision animation and alpha coverage at their actual
consumer boundaries. The comparison runs use Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426` and the existing fourteen-case
public protocol. Baozi qualifies 81 of 110 timing paths within 1.2× in
both rounds. The original 3× timing gate remains open on six and seven
paths, while all five RSS cases pass.

## Product changes

- Core visits placement nodes and their ancestors under one budget. It
  shares the composed ancestor matrices and leaves unrelated branches
  outside a placement query. Two placements sharing nine ancestors use
  thirteen units of work and 1,584 B of scratch. Single-root and
  all-root placements allocate no query backing. The full-scene world
  query continues to diagnose numeric failures in an otherwise unused
  branch.
- Selection discovery supplies its first checked changed primitive to
  preparation without repeating topology or field-change eligibility.
  Postprocess reports carry operation identity and actual effects. The
  original requested options stay with the caller.
- The linear rotation sampler computes both interval weights from their
  respective distances. The original near-endpoint half turn at a radius
  of `2^53` retains the expected world Y of approximately
  `3.141592653589794`; the exact endpoint still reaches zero.
- OBJ material lookup charges the full name only after its first byte
  matches. Three or more selected smooth primitives sort one interval
  per participant before the exact shared-corner path. Reversing two
  disjoint source vertex blocks now fits the original 4,096-action and
  256 KiB limits with identical normal bits and the excluded primitive
  unchanged. These are format and selected-edit changes, respectively.
- Core exposes the synthetic-root source owner on an empty Scene and
  without metadata. Capacity rejection reports the actual admitted
  minimum, including original allocation capacity. For original
  capacity 8, requested 5 and observed 7 the required range is `8..=8`.

The prior independent review's immutable input and node-read costs were
checked against the current production path. Both memory providers deliver
their existing `Arc<[u8]>` through `OpenedAsset`, including sidecars. The
normal stream path alone stages a new payload. `NodeRef` reads the authored
transform from its validated row; Assets consumes one child iterator per
copied node. Zero and single-set UV keys already use inline storage.
[Shared input](2026-11-19-shared-dependency-input.md) ·
[Node reads](../../crates/baozi-core/src/canonical_scene/store/api/read/node.rs) ·
[UV keys](../../tools/consumers/assets/src/buffers.rs)

## Sparse glTF and Khronos controls

The adapter decodes each explicit row of an implicit-base morph. Bounds
include zero only when at least one logical row is implicit. Wholly implicit
accessors retain an empty override list, while a base view uses the dense
reader. Preflight still qualifies logical sizes, selected accessors, sparse
indices and view extents before dependency IO. Logical morph limits count
every logical cell.

The two 32-target GLBs and six rotation fixtures receive zero errors and
zero warnings from Khronos Validator `2.0.0-dev.3.10`. The Assimp F32 probe
verifies all 393,216 position deltas in each of the two morph inputs. Its
retained position arrays occupy 4,718,592 B per input. For the sparse case,
Baozi retains 512 B of Core indices and values and 2,048 B of detached
Assets capacity. The earlier staging fix reduced Import peak live bytes
from 13,323,481 to 221,625. This follow-up removes repeated visits to
implicit zeros.
[Sparse accessor rules](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#sparse-accessors) ·
[Assimp morph writer](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Importer.cpp#L695-L723)

Two reversed release rounds use twenty fresh memory Import processes per
worker and case after three warmups. Values are microseconds, with round
one and round two separated by a slash. The latest targeted worker is
`9b0fb249`, which contains the same morph source as `0ed9366b`.

| Input | `4ee40df8` | `9b0fb249` | Lowest admitted work, before / after |
| --- | ---: | ---: | ---: |
| 12,288 positions, 32 sparse targets | 2,392.063 / 2,372.042 | 399.646 / 344.333 | 1,218,952 / 39,400 |
| Equivalent dense target source | 8,987.459 / 9,102.000 | 8,893.687 / 8,880.084 | |

The three-way corpus also retains its separate 81-observation profile
comparison. Baozi accepts 60 of 66 observations with zero Validator errors
and rejects all fifteen with errors. All eight official models in that
corpus load. The recorded six refusals distinguish capability and source
requirements, including cases where Assimp accepts an input with a warning
or omits an extension payload. Khronos defines admitted source semantics.
Assimp supplies a mature implementation and performance reference.
[Three-way comparison](2026-11-20-resolved-reads.md#khronos-assimp-and-baozi)

## MASK and active evaluation

The shader interpolates the signed distance to the cutoff when the sampled
texture alpha is one. It uses the original packed comparison for fractional
texture alpha. The packed vertex layout remains 64 B. Chromium WebGPU
verifies 59 packed examples per shader and backend, including fractional
texture, narrow gradients and blended ordering. The updated shader records
zero diagnostics on both SwiftShader and Metal.

| White texture near the cutoff | SwiftShader before / after | Metal before / after |
| --- | ---: | ---: |
| One vertex at cutoff, two one ULP below | 1,034 / 0 | 987 / 0 |
| One vertex at cutoff and one ULP on either side | 1,040 / 752 | 1,018 / 752 |

Consecutive conflicting corners use a single retained interval record per
run. Both original 1,024-triangle fan orders are admitted at 116,708 B in
one chunk and 117,328 B when forced into two chunks. Their one-chunk geometry
is 80,048 B and their split geometry is 80,368 B. All eight RGBA16F readbacks
match the original 308-pixel coverage and have zero diagnostics. These
captures use the actual Rust-packed buffers on `9b0fb249`. The final
`0ed9366b` changes only the node transform accessor.

The 128-instance active-morph control retains 395,392 work units and the
original world-coordinate hash. Scratch drops from 22,656 B before reuse
to 20,632 B, 24 B above the inactive control. The inactive case completes
under 20,608 B. The active case correctly refuses that allowance.

## Ordinary timing and memory

The `0ed9366b` executable has SHA-256
`d3f3ff70b901def8864ce6110734bc913a54c82a556bf727e5eec918de0a97d6`.
It uses Rust 1.95.0, O3, ThinLTO, one codegen unit, System allocation and
unwind. All 602 frozen release inputs match the measured source. Both
rounds use the original file and memory cases, twenty fresh children per
engine and path after three warmups, and the unchanged model, field and
precision checks. The five memory observations use three fresh memory
Pipeline children under Darwin `/usr/bin/time -l` per engine and case.

| Stage | Paths per round | Within 1.2×, rounds 1 / 2 | Above 3×, rounds 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 19 | 1 / 1 |
| Prepare | 26 | 22 / 22 | 2 / 2 |
| Extract | 28 | 16 / 16 | 3 / 4 |
| Pipeline | 28 | 24 / 24 | 0 / 0 |
| Total | 110 | 81 / 81 | 6 / 7 |

Baozi is at or below the matched Assimp median on 73 and 72 paths. Median
ratios divide each engine's sample median. Values in the next table are
elapsed microseconds, round one followed by round two.

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 25.5000 / 24.1460 | 5.0000 / 4.8540 | 5.100 / 4.974 |
| OBJ1 memory Prepare | 25.5830 / 25.0000 | 5.0005 / 4.9585 | 5.116 / 5.042 |
| STL1 memory Import | 53.1460 / 50.5415 | 15.6045 / 15.7505 | 3.406 / 3.209 |
| STL1 file Extract | 1.7705 / 1.7290 | 0.5630 / 0.4790 | 3.145 / 3.610 |
| STL1 memory Extract | 1.7285 / 1.6875 | 0.4795 / 0.4585 | 3.605 / 3.680 |
| PLY triangle1 file Extract | 1.6870 / 1.5625 | 0.5835 / 0.5000 | 2.891 / 3.125 |
| PLY triangle1 memory Extract | 1.5415 / 1.7500 | 0.4795 / 0.5420 | 3.215 / 3.229 |
| OBJ1 memory Pipeline | 164.6045 / 168.7705 | 798.5420 / 801.1460 | 0.206 / 0.211 |
| OBJ Grid128 memory Pipeline | 10,162.2290 / 10,113.2920 | 8,640.6250 / 8,609.1460 | 1.176 / 1.175 |
| GLB32 memory Pipeline | 295.2710 / 266.5830 | 188.2085 / 175.7290 | 1.569 / 1.517 |
| OBJ16384 memory Extract | 41.8750 / 41.0835 | 176.1040 / 174.2915 | 0.238 / 0.236 |

[Every path, absolute median and IQR](2026-11-23-integrated-followups-lanes.csv)

| Memory Pipeline case | Baozi peak RSS, B | Assimp peak RSS, B | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,451,840 | 26,886,144 | 0.463 |
| OBJ Grid128 | 29,016,064 | 38,076,416 | 0.762 |
| GLB32 | 4,734,976 | 3,031,040 | 1.562 |
| PLY F64 neighbors | 3,670,016 | 4,489,216 | 0.818 |
| STL1024 | 3,702,784 | 2,834,432 | 1.306 |

## Attribution and trial decisions

The original OBJ1 Prepare traces on `4ee40df8` observe 17,717 and 7,794
instructions for Baozi and Assimp, including 3,279 and 4,343 in the normal
kernels. The endpoints first map eighteen and two main-image code pages.
Baozi's retained field writer accounts for 2,768 instructions inside the
4,440-instruction Core materializer. The original vector backing moves
into the candidate. The editor still qualifies field dependencies and
admission and preserves the original scene on rejection. Assimp directly
replaces its importer-owned normal array and destroys its partially edited
Scene on a caught failure. The same-binary page-residency intervention on
`f8d46ad8` reduced diagnostic memory Prepare from 16.8540 / 14.9790 µs to
5.5625 / 6.7085 µs with unchanged computation. These traces price older
identified binaries. The ordinary table binds the current executable.
[Native trace](2026-11-23-storage-and-evaluation.md#prepare-attribution-and-retired-grouping-trial) ·
[Page residency](2026-11-22-direct-profile-and-output-admission.md#cost-of-the-three-first-use-page-groups)

The isolated append-only Normal writer retained the operation, numeric
checks, backing and publication. It passed 282 focused Core cases and all
ordinary model checks. Both reversed comparisons cover 24 paths. The
OBJ1 file medians moved from 25.3125 / 25.5410 to 23.9790 / 24.4580 µs.
The memory medians moved from 25.6670 / 25.5415 to 24.5000 / 25.0620 µs.
Neither improvement exceeds both IQRs and 1 µs twice. The candidate added
seventy lines for the specialized writer. It is retired.

On the isolated glTF adjacent-contract candidate, GLB32 would check accessor
layout four times instead of 128. Per-primitive material, semantic budgets
and actual receiving domains remain distinct. Four focused cases pass,
including different material and index/Position domain controls. The
twelve-path reversed comparisons both pass. GLB32 memory Import goes from
264.8955 / 255.2085 to 264.7920 / 256.6880 µs. There is no repeatable gain
beyond both IQRs. The candidate is retired. This experiment establishes the
limited value of that glTF-specific preflight duplication on the held-out
geometry corpus. The sparse morph change removes a real data-size cost.

An isolated Operation trial settles retained fields only when their actual
capacity is below the admitted envelope. It also skips zero-byte admission.
The output callback exclusively borrows the operation, and existing checks
cover callback failure, unfinished work and backing above the envelope.
All 242 Operation tests pass, along with the model and precision checks for
36 paths in each reversed round. OBJ1 memory Prepare goes from 25.7920 /
25.6460 to 27.7710 / 25.9165 µs. No path improves or regresses beyond both
IQRs and its timing floor in both rounds. The candidate is retired.

Two independent source reads follow the first-use traces. Discovery owns
work and unordered selection storage before edit startup. Initializing the
current heap-backed ledger early would affect zero-budget unchanged requests
and diagnostics that retain the completed discovery prefix. The small STL
and PLY comparison workers each produce detached corner positions and
placements from their existing topology. The source read finds no duplicate
output pass at the current endpoint.

Earlier native STL Import work locates first-use mappings in shared Scene
materialization and source/field retention. The small STL and PLY Extract
paths allocate no HashMap or world table. They retain
the requested independent draw, F64 positions and world placement output.
An earlier PLY1 capture counts 2,003 versus 2,094 Extract instructions.
The absolute Extract gaps on this source are 1.06–1.25 µs across the four
STL and PLY file/memory paths. Their Assimp medians are 0.46–0.58 µs.
[STL attribution](2026-11-22-display-and-placements-qualification.md#first-use-cost-in-the-current-stl-import) ·
[PLY Extract attribution](2026-11-20-ply-single-triangle-extraction.md)

The local Assimp master at `6bf4b3a4f` includes inline per-face OBJ index
arrays for triangles and quads. Current Baozi OBJ appends corners into the
common staging vector, so it already avoids a per-face backing. Formal
comparisons retain the released `v6.0.6` pin.
[Assimp OBJ change](https://github.com/assimp/assimp/commit/d3559989e9db55ca888bdffad1da98c1327154ab) ·
[Baozi face append](../../crates/baozi-format-obj/src/obj.rs)

## Design implications

The common import layer can hand over immutable bytes and independently
authorize each dependency. The format adapter owns source syntax, selected
object admission and the physical shape of decoded data. Core writers admit
the actual storage and enforce destination relations. This places the
length check on the selected glTF clip name, preserves sparse morphs at
both handoffs and leaves per-frame work to the active consumer. Prepare
retains reversible field installation because its failure returns the
original Scene. The original timing corpus and separate rendering checks
exercise different parts of these interfaces.

## Requirements and exact archives

U1–U8 and R1–R9/R11 retain their public acceptance cases. The built-ins and
the independent format use the same parse and authoring entry. The original
source precision, selection, ownership, cancellation and typed failures
remain observed in the public suites. The exact `0ed9366b` source passes
3,127 workspace tests with six skips in run `c8277801-1572-4ef0-8f2f-4611590dd571`.
Assets passes 182 tests with one skip and the four-format Scene consumer
passes ten. Renderer passes 53 with 32 named-adapter skips. The glTF
conformance suite passes eight with one export-only skip. The fuzz library
passes 16 and its executable targets compile. The 31 doctests and strict
Workspace, Assets and Renderer checks belong to the integrated `310131a9`
checkpoint. The repeated runs were deferred to the next retained source
after finishing the exact-source workspace, consumer and fuzz checks.
Ten actual archives contain 616 byte-identical Rust members and ten
READMEs. Twelve offline feature configurations build and run. The
independent format and glTF conformance suites each pass eight from these
archives, with one export-only skip in the latter. The timing portion of
U9/R10 remains open.
[Public acceptance mapping](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)

Machine-local receipts under `target/review/format-depth-execution` use
`final-current-0ed-20261123`, `review-followups-20261123`,
`single-normal-writer-20261123`, `gltf-repeated-primitive-contract-20261123`,
`exact-output-settlement-20261123` and `mask-conflict-runs-20261123`. They retain the source digests, complete
checks, exact archives, model hashes, pixels, samples and affected trials.
