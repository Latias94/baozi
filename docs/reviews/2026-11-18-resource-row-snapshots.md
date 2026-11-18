# Borrow image snapshot bytes from the resource row

An `ObservedResourceAuthoring` row can lend its snapshot bytes during image
construction. Core resolves the selected resource ID against that single slice.
There is no parallel table to allocate or align. Automatically completed
source-only profiles still retain their resource identity and source locators.
They leave the image byte borrow absent. glTF attaches acquired external image
bytes to the corresponding rows and removes the separate vector reservation.

The image writer still checks the referenced row and owns its admitted copy.
Tests distinguish an absent snapshot, an out-of-range ID and a present empty
snapshot. An acquired-image submission succeeds at its measured live-byte
limit and returns the original Ledger denial one byte below. The main image and
acquired-image payloads remain readable after releasing their original owners.

## Verification

Rust 1.95 checks the affected libraries. Focused Import, glTF resource closure
and STL facet tests pass 25, seven and three cases respectively. The workspace
passes 2,937 tests with six existing skips and 29 doctests. Assets passes
145 tests with one existing skip. The first Scene run used the default two-format
expectation with all features enabled. All ten pass with
`BAOZI_EXPECT_FORMATS=gltf,obj,ply,stl`, including the independent format.
Formatting and diff checks pass.
Strict all-target, all-feature workspace Clippy passes. Fuzz passes 16 library
tests and all standalone binaries compile. All twelve offline package
configurations build and execute. The independent format passes eight tests.
Direct glTF conformance passes eight with one existing ignore. Ten archives
contain 613 Rust files and ten README files that match the checkout.

## Paired comparison

The reference is `150b97d45612a169f2b895fb1cd57d7a47f91187`. The ordinary
candidate is `faf574644f04627dcbaec5f99ecf0bf24db9a8a5d60fb53a7625a516f734159e`.
Both use Rust 1.95, O3, ThinLTO, one codegen unit, System and unwind.
The comparison keeps the original input and semantic checks, with Assimp
6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`. Each of the 32 memory
paths records 20 fresh children after three warmups. Round two reverses the
source order.

| Memory endpoint | Reference R1 / R2 (µs) | Candidate R1 / R2 (µs) | Reference IQR R1 / R2 (µs) | Candidate IQR R1 / R2 (µs) |
| --- | ---: | ---: | ---: | ---: |
| STL1 Import | 72.8750 / 69.0625 | 75.1875 / 74.2710 | 21.0008 / 23.5943 | 26.8960 / 26.6255 |
| GLB32 Import | 269.0835 / 277.8545 | 267.9370 / 256.4375 | 50.0415 / 49.8748 | 59.9893 / 58.1463 |
| OBJ1 Prepare | 30.6875 / 29.5005 | 29.7290 / 28.3960 | 9.2505 / 8.8648 | 6.9480 / 9.0000 |

Zero paths change by at least one microsecond beyond both IQRs in the same
direction in both rounds. The [paired rows](2026-11-18-resource-row-snapshots-paired.csv)
record all 64 observations and their same-run Assimp medians.

## Full comparison

The two 14-case rounds pass all 110 semantic checks each. Baozi is faster on
59 and 58 paths and within 1.2x on 65 in each round. Forty-four paths exceed
1.2x in both rounds. The same three exceed 3x in both rounds. The
[complete rows](2026-11-18-resource-row-snapshots-complete-lanes.csv) contain
all 220 comparisons.

| Endpoint | Baozi R1 / R2 (µs) | Assimp R1 / R2 (µs) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 24.8125 / 24.5005 | 5.0000 / 5.0000 | 4.963 / 4.900 |
| OBJ1 Prepare, memory | 24.9790 / 25.7295 | 4.5415 / 4.4165 | 5.500 / 5.826 |
| STL1 Import, memory | 74.4370 / 69.7915 | 16.7080 / 16.1040 | 4.455 / 4.334 |
| GLB32 Import, memory | 260.4165 / 260.3335 | 156.3960 / 154.3545 | 1.665 / 1.687 |
| Grid128 Pipeline, memory | 10,446.0625 / 10,447.3125 | 8,389.9375 / 8,375.1665 | 1.245 / 1.247 |
| OBJ16384 Extract, memory | 41.8330 / 41.1045 | 169.9380 / 171.9375 | 0.246 / 0.239 |
| PLY F64 neighbors Import, memory | 102.6455 / 99.2290 | 138.1460 / 135.5830 | 0.743 / 0.732 |

All five Darwin peak RSS cases satisfy 3x using the same three-child Pipeline
method. The [RSS rows](2026-11-18-resource-row-snapshots-rss.csv) show the
absolute byte counts. GLB32 has the largest ratio at 1.586.

The three small-input timings keep U9 open. Machine-local
`resource-row-snapshots-20261118-*` holds the build and source identities,
observations and verification logs.
