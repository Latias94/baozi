# Rewrite Profile only when an edit changes attribute owners

`19f512c6` removes the edit-only `SceneEvidenceCounts` and its projection
into `ProfileOwnerCounts`. A selected edit reuses the ownership already
admitted when the Scene was built. It checks a changed attribute's actual
output slot and stages a Profile replacement only when an attribute owner
moves or disappears. The rewrite keeps existing payloads when the change
only moves a descriptor. It compacts surviving payloads when a descriptor
is removed. The report counts the entries actually removed.

Space conversion keeps the source Profile in place. Its pending changes
now omit the Profile fields, the empty plan, and the empty retention call.
Fresh Scene construction still admits every Profile owner against the
actual destination tables. Selected geometry keeps the producer callback
boundary, storage admissions and publication order. The patch removes 428
lines net, including retired tests that modeled the old count projection.
Surviving tests observe the actual remapped fields, sorted metadata, retained
source payloads and rejected edits.
[Edit contract](../adr/0032-postprocess-remap-and-derived-data-contract.md)

The affected Core/Postprocess run passes 1,179 tests with six skips under
Rust 1.95.0, run `0624de9f-5554-4ef1-9b61-733015141fbd`. Strict Clippy across
all targets and features in both packages, workspace formatting and the
diff check pass. The [preceding combined verification](2026-11-20-stored-topology-presence.md#current-source-verification)
belongs to `512b4136`.

## Ordinary comparison

The exact linked candidate has SHA-256
`694bcd9d4dfacbddd2963e1c30758a43389f43a2e0ec0066a0f4b63aea664206`.
The 607 source inputs associate the binary with its commit. The paired
reference is `512b4136`. Two reversed ordinary rounds cover 32 unchanged
Prepare and Pipeline paths, with twenty retained fresh children after
three warmups. Every original model and precision check passes. The first
two collection attempts overlapped a separate Cargo session and are
excluded. The finished retry has no repeated gain or regression beyond
both IQRs. OBJ1 memory Prepare moves from 31.146 / 28.854 µs to
27.833 / 26.146 µs, with Assimp at 5.000 / 4.479 µs in the candidate runs.
The measured differences remain within IQR. The change resolves duplicated
edit responsibilities, with an ordinary elapsed improvement still unconfirmed.

Two further complete rounds qualify the combined current runtime across
110 paths on the 14 original models. Baozi is faster on 61 and 60 paths and
within 1.2× on 72 and 76. Five and six paths exceed 3×, with the same three
in both rounds: OBJ1 Prepare file and memory, and STL1 Import memory.
Every Pipeline is within 3×. Numbers below are the same-run medians.
[All medians and IQRs](2026-11-20-edited-profile-ownership-lanes.csv)

| Endpoint | Baozi µs R1 / R2 | Assimp 6.0.6 µs R1 / R2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 26.2500 / 26.5210 | 4.7715 / 4.7290 | 5.501 / 5.608 |
| OBJ1 Prepare, memory | 28.7285 / 24.6250 | 5.0625 / 4.6040 | 5.675 / 5.349 |
| STL1 Import, memory | 61.1255 / 69.3125 | 15.1665 / 14.3120 | 4.030 / 4.843 |
| STL1 Prepare, memory | 0.3755 / 0.4375 | 0.2500 / 0.3125 | 1.502 / 1.400 |
| STL1 Extract, memory | 1.4380 / 1.7710 | 0.5205 / 0.5205 | 2.763 / 3.402 |
| PLY triangle1 Extract, memory | 1.6250 / 2.0630 | 0.5830 / 0.6455 | 2.787 / 3.196 |
| GLB32 Import, memory | 235.2710 / 249.2500 | 149.5205 / 146.6460 | 1.574 / 1.700 |
| OBJ Grid128 Pipeline, memory | 10,180.5420 / 10,273.7090 | 8,505.5625 / 8,594.6455 | 1.197 / 1.195 |
| OBJ16384 Extract, memory | 42.2080 / 42.4165 | 181.1455 / 179.1250 | 0.233 / 0.237 |

The five Darwin whole-child RSS medians range from 0.583× to 1.618×.
Both complete rounds retain every failure against the original timing
ceiling. They describe the integrated executable and its placement on this
host. The paired runs provide the isolated evidence for the source cleanup.
[Peak RSS bytes](2026-11-20-edited-profile-ownership-rss.csv)

## First-use trace

Processor Trace captured both engines on STL1 memory Import and OBJ1 memory
Prepare. The four workers exited successfully with the same geometry and
precision checks as the ordinary runs. Endpoint intervals use verified
function address ranges and contain no trace gaps. The table counts
instructions retired within those ranges and page cache hits in the main
executable's text section.

| Endpoint | Baozi instructions | Assimp instructions | Baozi text hits | Assimp text hits |
| --- | ---: | ---: | ---: | ---: |
| STL1 Import, memory | 81,106 | 85,307 | 37 | 3 |
| OBJ1 Prepare, memory | 23,308 | 7,790 | 17 | 2 |

The captured OBJ1 normal generation subtree accounts for 3,828 instructions
in Baozi and 4,343 in Assimp. Baozi also executes 7,334 in the shared Core
geometry edit subtree, including field ownership and output construction.
The shared application and edit path accounts for the instruction gap in
this case. For STL1, the two engines execute comparable instruction counts.
Baozi's first call spans many more text pages, including shared Scene
construction and Import completion. The prior same-binary page-residency
intervention also reduced first-call latency on this input. The trace counts
describe one instrumented child per engine and endpoint. The ordinary
medians above measure the full effect at the public workflow boundaries.
[Earlier text and stack residency intervention](2026-11-13-import-text-pages.md)

The machine-local trace receipt, endpoint summary and per-function counts use
`edited-profile-current-native-20261120` under
`target/review/format-depth-execution`.

The current archive rehearsal verifies the ten crate archives and all 621
Rust source members. It builds and executes 12 configurations from the
extracted packages. The independent format passes all eight tests, and
the direct glTF conformance consumer passes eight with one export-only
skip. The machine-local archive, executable and timing receipts use
`edited-profile-final-20261120` under `target/review/format-depth-execution`.
The retained paired observations use `edited-profile-pair-retry-20261120`.
