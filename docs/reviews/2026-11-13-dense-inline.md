# Reject dense-only inline finite geometry fields

Reject the production candidate at its first ordinary eight-path comparison: **zero repeated gains and zero repeated regressions**. Shared1024 import changes **3751.083 / 3820.584 μs** to **3748.667 / 3769.000 μs**, within the paired IQRs. STL1 and GLB32 changes have mixed directions; Grid128 pipeline is nominally slower. The measured allocation population and fitting data layout did not establish an ordinary endpoint benefit.

Reference source is documentation commit `31088e855d8c71fe625ec0b8e5fe9661f7cacfc3`, accepted runtime `794eeabc74eabfcd59ea84c0948943496d5a915c`, ordinary binary `776b1838bac238e630fe40a6a68c4094849ee1d7d75ceba5270d8985202d382f`. Candidate binary is `ba39585cd0c2c7118d781e34a3b7130b9b61f12934d019fc9a60c77bbcedc7c7`. Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

## Implemented and checked candidate

The eighteen-path Core/ADR candidate retained the outer DenseF32/F64 tags and independent field owners, but used one private dense inline/heap wrapper. Its 14-F32/7-F64 capacities derived from the existing sparse-arm type budget, including nested tag and logical length. Sparse floats retained their original Vec pools. One private checked cursor served both actual backings with capacity-before-finiteness, atomic tuple qualification, exact completion, immutable reads and no spill route or mutable backing escape. Full source qualification, finite/selector coordinates, generated unit vectors, Space correspondence and existing action/control boundaries remained.

The fresh writer, Selected/generated writers, Space writer and actual fixtures all used a separate logical destination count and genuine heap plans. Inline values reported zero extra backing, with their original shared header charged once. The canonical-byte pass counted inline data in that header once and retained all logical cells/work. No new Operation factory, ledger, cache, proof or runtime policy was introduced. The earlier [five-input diagnostic](2026-11-13-dense-pool-layout-counts.md) had established real populations and matching data/header layouts; those locating facts are not themselves a performance result.

All **715 Core tests** pass with four existing skips, and **797 Import/postprocess tests** pass with two skips. Strict all-target/all-feature Core Clippy and formatting pass. The initial strict lint failure identified two capacity accessors with only test callers; they were made test-only and lint was rerun successfully. A bounded independent correctness/physical review finds zero substantiated P1/P2 issues in the frozen rejected source. No defect in accepted code is asserted. Tests retain actual source bits, precise failure/cancellation prefixes, sparse storage, generated vector checks, physical release and original-Scene recovery.

## Ordinary price

[All sixteen paired observations](2026-11-13-dense-inline-lanes.csv) retain medians, IQRs, differences and Assimp ratios. Each path has 20 retained fresh children after three excluded warmups, with variant order reversed in round two. Absolute source path, Rust 1.95 O3/ThinLTO/one codegen unit/System/unwind profile, public stage clocks and analytic geometry/precision checks stay fixed. Repeated changes must exceed both IQRs twice.

| Case / stage | Before μs R1 / R2 | Candidate μs R1 / R2 | Candidate − before μs R1 / R2 | Assimp μs R1 / R2 | Candidate / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| stl-repeated-1 / import | 93.979 / 102.938 | 100.875 / 100.229 | 6.896 / -2.708 | 15.438 / 14.916 | 6.534 / 6.719 |
| stl-repeated-1 / pipeline | 147.958 / 142.688 | 135.917 / 157.250 | -12.041 / 14.562 | 34.208 / 35.062 | 3.973 / 4.485 |
| gltf-shared-32 / import | 382.959 / 358.729 | 365.834 / 383.188 | -17.125 / 24.459 | 150.979 / 160.229 | 2.423 / 2.392 |
| gltf-shared-32 / pipeline | 481.896 / 439.812 | 456.771 / 482.688 | -25.125 / 42.875 | 195.062 / 198.980 | 2.342 / 2.426 |
| gltf-dependency-shared-1024 / import | 3751.083 / 3820.584 | 3748.666 / 3769.000 | -2.417 / -51.584 | 795.104 / 765.605 | 4.715 / 4.923 |
| gltf-dependency-shared-1024 / pipeline | 4063.792 / 4114.208 | 4144.626 / 4046.771 | 80.834 / -67.438 | 944.458 / 953.167 | 4.388 / 4.246 |
| obj-grid-128 / import | 11774.188 / 11570.604 | 11774.167 / 11798.229 | -0.021 / 227.625 | 7455.249 / 7535.667 | 1.579 / 1.566 |
| obj-grid-128 / pipeline | 11747.312 / 11651.646 | 12089.646 / 12072.249 | 342.334 / 420.604 | 8349.188 / 8478.146 | 1.448 / 1.424 |

No fixed55/dependency8/full110/RSS or shared fourteen-gate campaign is run for this rejected candidate. These sets have no new result. After checking every frozen candidate hash, all eighteen owned source/test/ADR paths are restored to their original HEAD bytes; the exact rejected patch, failures, source freeze, review and timing receipts remain machine-local. No dense wrapper, cursor migration, inline byte policy or changed ADR clause remains in accepted code. Latest accepted ordinary runtime remains 794eeab.

The result narrows the cause: removing small dense backing allocations while retaining the field owners and semantic work does not produce a demonstrated cold-import gain here. Existing warmed allocator leaves around 3% never supported treating the whole retained-factory ancestry as allocation overhead. This experiment supplies no causal attribution for the offsetting costs and no claim that all possible inline implementations must fail.

Continue a narrower caller-boundary question in decoded-key comparison: the existing initial comparison-unit and initial raw-window admissions occur consecutively before interpretation. The existing ordered charge-batch API may preserve their exact increment/failure prefix with one bounded host entry. That is an unimplemented caller-local hypothesis, not global counter sharing or prepaid consumed work; preserve all actual decoder, compared-byte, budget and cancellation duties. Baozi/Assimp <=1.2 remains open.
