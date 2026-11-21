# Limit metadata work to affected attribute slots

Appending a generated Normal after the only existing Position field keeps
the Position slot and its metadata owner. The old edit still searched the
metadata table and checked each attached entry. With 4,096 Position entries,
the regression fixture used 4,116 work actions, versus nine for the same
geometry without those entries.

The edit now uses its existing slot mapping to find the first source slot an
insertion, replacement or removal can affect. An append beyond the old slots
skips metadata inspection. Edits that can move an owner start the search at the
first affected slot. The regression requires equal completed work with and
without the 4,096 entries, keeps the original metadata storage, and reads both
fields and their final-generation owners. A separate existing case verifies
that adding a Normal really moves a following UV owner. Replacement, removal,
triangulation and position-only conversion retain their existing checks.
[Metadata regression](../../crates/baozi-core/src/canonical_scene/store/construction/node_scene/edit/normals_tests/source_metadata_tests.rs)
· [Edit contract](../adr/0032-postprocess-remap-and-derived-data-contract.md)

The new regression fails on the original implementation and passes with the
new bound. Rust 1.95.0 runs all 1,163 Core and Postprocess tests with six existing
skips. Core strict all-target and all-feature Clippy, workspace formatting and
the diff check pass. Before the metadata change, the current workspace passed
3,104 tests with six skips and all 31 doctests. The remaining workspace and
consumer checks apply to the final integrated source.

## First-use trials

Two isolated candidates use `73db1eeb`, the saved ordinary reference executable,
and the fixed Assimp 6.0.6 builds. The writer trial uses the existing changed-field
order, directly appending a generated Normal, surviving source fields and a
generated Tangent. The policy trial initializes the final ledger rows directly
and applies only lowered selected-format limits. Both leave the output, clocks,
precision and workload unchanged. Each path retains 20 fresh children per engine
after three excluded warmups. Round two reverses the two Baozi builds. All model
and precision checks pass. Neither trial has a repeated timing change beyond
both Baozi IQRs and one microsecond.

| Path | Reference Baozi µs, R1 / R2 | Trial Baozi µs, R1 / R2 | Trial-round Assimp µs, R1 / R2 |
| --- | ---: | ---: | ---: |
| Direct writer, OBJ1 file Prepare | 25.0830 / 22.7295 | 22.6875 / 22.8545 | 4.6875 / 4.7705 |
| Direct writer, OBJ1 memory Prepare | 23.5835 / 22.9580 | 22.1250 / 22.9790 | 4.6465 / 5.0415 |
| Ledger projection, STL1 memory Import | 48.7500 / 42.2500 | 45.0625 / 45.7290 | 13.5205 / 12.9580 |
| Ledger projection, STL1024 memory Import | 66.3335 / 65.3335 | 62.6250 / 60.6245 | 35.7705 / 34.3330 |

The two diagnostic capture intervals pass the same model and precision checks,
linked executable identity, and zero-gap checks. The ledger candidate removes
the linked 1,480 B startup policy copy. The startup subtree retires 3,188 → 2,474
instructions, and four format-limit updates become one, with 814 → 208 instructions
in that subtree. The latter is inside the original Import session, whose code
page cache-hit events change from 34 to 33. The separate constant page events
rise from one to two. OBJ1 Prepare retires 18,735 → 18,711 instructions and records
17 code-page hits in both builds. Core field retention still owns the generated
value check, descriptor storage, original capacity transfer and pending field
installation. The normal arithmetic subtree on the reference ran 3,460
instructions, compared with 4,343 in Assimp's smoother.
[Reference capture](2026-11-21-obj-material-first-use.md#current-small-file-traces)

The experiments remain outside production. Their patches, matched timing reports,
bounded disassembly and diagnostic recordings use `direct-selected-fields-20261121`,
`policy-projection-20261121` and `fixed-duty-paired-native-20261121` under
`target/review/format-depth-execution`. Both raw captures exported successfully.
The first attribution script stopped on a quoting error. The corrected script
read the same exports. The original matched 110-path and RSS measurements retain
their source identity separately.
