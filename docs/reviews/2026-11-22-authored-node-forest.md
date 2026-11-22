# Authored node storage and root references

Core stores one row for each authored node. The ordered roots are a prefix
of the existing child-reference table. Each physical row directly holds its
closed Matrix or TRS transform. Node readers, Space edits, and actual relation
validation use the same rows. An empty forest requires zero node-table
allocations.

Public node IDs keep their zero-based authored order. Parent, placement,
skin, animation, and profile references retain one-based authored ordinals.
The synthetic root remains available as a profile owner. Logical node,
entity, relation, and depth limits still include the root and its edges.
The diagnostic snapshot traverses the same roots and source nodes and retains
the same profile facts. [Canonical Scene ownership](../adr/0045-canonical-scene-ownership-construction-and-generation.md#2026-11-22-store-the-authored-forest-directly)

## Paired comparison

The two reversed rounds compare the isolated storage change on `af1c6394`
with its `4d3a58e4` runtime. Each round covers 56 original paths and retains
20 fresh observations per engine and path after three warmups. All model
and precision checks pass. The table gives median microseconds, round one
and round two. GLB32 memory Extract is the only change beyond both Baozi
IQRs and the applicable timing floor in both rounds. No regression meets
that screen.

| Path | Reference Baozi | Authored forest | Same-round Assimp |
| --- | ---: | ---: | ---: |
| GLB32 memory Extract | 6.8130 / 6.7705 | 5.7710 / 5.7290 | 6.8750 / 7.1045 |
| STL1 memory Extract | 1.8960 / 1.8125 | 1.7085 / 1.7085 | 0.5830 / 0.6040 |
| STL1 memory Import | 48.7710 / 49.2495 | 51.2915 / 47.4790 | 14.8335 / 14.8750 |
| OBJ1 file Prepare | 25.8960 / 23.3955 | 22.5415 / 24.0620 | 4.8960 / 5.1665 |
| OBJ1 memory Prepare | 26.3750 / 22.5000 | 23.5000 / 24.0000 | 4.7085 / 4.6040 |

The three remaining Import and Prepare paths in the table exceed 3× in
both rounds. The isolated probe is
`7abfd3c4463a93c405d42a178f2542bfe376fd1d0b8afca454720c72c022bde0`.
Raw samples and source receipts use `authored-node-forest-20261122` under
`target/review/format-depth-execution`.

## Regression checks

The first Core run identified three assertions tied to the previous row,
allocation, and work counts. The corrected cases assert ordered authored
rows, zero allocation for an invalid root reference in an empty forest,
and the exact cancellation frontier. A completed out-of-range root error
keeps its semantic detail when cancellation is waiting for a later poll.
A control rejection due before that root read prevents the semantic action
and preserves the completed writer prefix. The Core all-features rerun
passes 787 tests with four existing skips.

After integration, the facade, glTF and Postprocess suites pass 1,052 tests
with two skips. Core all-targets, all-features Clippy passes with warnings
denied. Assets passes 178 tests with one manual scale skip, and Scene
passes ten tests, including the independent format. Workspace formatting
and the Git diff checks pass.
