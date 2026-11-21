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
new bound. The focused Core and Postprocess run passes 1,163 tests with six
existing skips. The workspace and consumer results below use the same commit
as the complete comparison.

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
read the same exports.

## Current complete comparison

The `e29bacbf` executable with SHA-256
`96431caa5f50ae4d4c3f8bfcb484bb3c4314a344d8accc6b23b4f369c5351325`
uses 606 frozen release inputs. The F32 and F64 Assimp executables use 6.0.6
at `a79ff6bbce54d3e01186a918dc6374ed55317426`. Both 110-path rounds pass the
original geometry and precision checks. Each round has 68 paths within 1.2×.
Six paths exceed 3× in the first round and three in the second. The table lists
every breach and two larger controls. Medians are in microseconds.
[All 220 medians and IQRs](2026-11-21-selected-metadata-complete-lanes.csv)

| Path | Baozi µs, R1 / R2 | Assimp µs, R1 / R2 | Baozi / Assimp, R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 22.0420 / 22.8540 | 4.7710 / 4.7290 | 4.620 / 4.833 |
| OBJ1 Prepare, memory | 23.8330 / 22.9790 | 4.9165 / 4.6040 | 4.848 / 4.991 |
| STL1 Import, memory | 48.9165 / 51.8335 | 15.3750 / 15.6460 | 3.182 / 3.313 |
| STL1 Prepare, file | 1.0205 / 0.9380 | 0.2920 / 0.4165 | 3.495 / 2.252 |
| GLB1 Prepare, memory | 1.1460 / 1.1870 | 0.3750 / 0.4170 | 3.056 / 2.847 |
| PLY triangle1 Prepare, file | 1.1460 / 1.0835 | 0.3750 / 0.3750 | 3.056 / 2.889 |
| OBJ1 Pipeline, memory | 161.3125 / 158.0835 | 804.2915 / 786.7915 | 0.201 / 0.201 |
| OBJ Grid128 Pipeline, memory | 10,117.0205 / 10,149.2085 | 8,440.0625 / 8,532.6670 | 1.199 / 1.189 |
| GLB32 Import, memory | 235.0420 / 237.3335 | 148.6665 / 149.4165 | 1.581 / 1.588 |

All five memory Pipeline measurements use three fresh children per engine and
the same Darwin `/usr/bin/time -l` method. The values are whole-process medians.

| Case | Baozi, B | Assimp, B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,484,608 | 26,886,144 | 0.464 |
| OBJ Grid128 | 29,097,984 | 38,076,416 | 0.764 |
| GLB32 | 4,734,976 | 3,031,040 | 1.562 |
| PLY F64 neighbors | 3,702,784 | 4,489,216 | 0.825 |
| STL1024 | 3,751,936 | 2,834,432 | 1.324 |

## Rust 1.95.0 verification

All-feature workspace nextest passes 3,105 tests with six existing skips. All
31 doctests and strict all-target, all-feature workspace Clippy pass. The
explicit Smooth workflow passes on the 512-cell OBJ grid. The Assets and Scene
consumers pass 173 and ten tests, with one manual Assets skip. Direct glTF
conformance passes eight tests with one export-only skip. The renderer passes
50 tests with 30 existing adapter skips. Strict Assets and renderer Clippy
pass. The fuzz library passes 16 tests and every fuzz binary checks. Workspace,
Assets and renderer formatting and the diff check pass.

Ten local archives match 619 Rust files and ten READMEs byte for byte. Twelve
offline configurations build and run. The independent-format archive tests
pass eight cases. The direct glTF archive suite passes eight with one export-only
skip. These receipts share the `edit-metadata-qualification-20261121` prefix.
U9 remains open on its timing criterion.
