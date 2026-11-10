# Structured source locations

The glTF and GLB importers now retain original source coordinates and byte ranges directly
(`189b988`). GLB32 memory import improved by about 14% in both contemporaneous comparisons.
All 110 semantic lanes and all five whole-process RSS comparisons pass. Forty-one timing lanes
still exceed 3x in both complete rounds, so U9 remains open.

## Cutover

`StructuralSourceObjectLocator` stores a kind, original ordinal, optional parent ordinal and
nonempty half-open byte range. Its constructor rejects an overflowing end; glTF bounds the range
against the declaring primary snapshot. GLB offsets include the JSON chunk base. External buffer
and image resources keep their own `Indexed` identities. The copied JSON metadata in the asset
consumer retains the typed locator, resource identity and exact payload after dropping the Scene.
Other producers can use `Indexed` or a genuine extension `Namespaced` locator as before.

The authoring API, retained row, public reader and draft snapshot share the structural value.
Core counts the actual numeric fields and keeps the range invariant from construction. It no
longer allocates, copies or visits the retired glTF schema/value text. Source and resource order,
owner relations, digests of source bytes and final control stay on the existing paths. The
canonical Scene snapshot encodes the new locator fields and distinguishes an absent parent from
parent zero. Draft-v1 glTF Scene snapshot digests intentionally change.

Actual Rust 1.95 release layouts on aarch64 Darwin:

| Type | Previous bytes | Current bytes |
| --- | ---: | ---: |
| glTF selected source row | 328 | 128 |
| Retained Core source row | 120 | 128 |
| Owned source locator | 96 | 96 |
| Source locator reader | 40 | 48 |

The 46 selected GLB32 declarations previously retained 3,714 logical schema/value bytes. That
text is gone; the 46 retained rows each cost eight extra bytes. STL, OBJ and PLY indexed rows
also grow by eight bytes without removing locator text. These figures describe logical bytes
and actual row layout, not allocation capacity or process RSS.

## Correctness and package consumers

Rust 1.95 workspace nextest passed 3,677 tests with six existing skips, and all 78 doctests
passed. Strict all-target/all-feature Clippy and formatting checks passed in the workspace and
asset consumer. The asset consumer passed 142 tests with one existing skip, including exact
owned metadata after Scene destruction. The import suite still verifies Validate cancellation
after `DraftBuilt`, validation-storage cleanup, detailed ledger rejection and late cancellation
supplementing the original semantic failure.

The offline registry rehearsal built ten `.crate` archives and ran 12 consumer configurations
plus eight tests of the independent parser and owned application output. All 19 changed crate
source entries in the archives match the frozen comparison source. The archive checks and
source hashes are in the local `structured-source-location-package-receipt.json`.

## Ordinary timing and memory

Two 40-lane memory comparisons ran the reference `abb3878` and candidate sequentially, reversing
their order in round two. The same maintained [Assimp 6.0.6 protocol](../testing/assimp-comparison.md)
uses three fresh warmups and 20 retained alternating Baozi/Assimp pairs per lane. All pairs
pass semantics. Neither Cargo nor any tests, profilers or other measurements ran concurrently.

| GLB32 endpoint | Reference R1 / R2, µs | Candidate R1 / R2, µs | Change R1 / R2, µs |
| --- | ---: | ---: | ---: |
| Import | 886.604 / 889.042 | 765.792 / 767.625 | −120.812 / −121.417 |
| Prepare | 3.416 / 3.458 | 3.271 / 3.208 | −0.145 / −0.250 |
| Extract | 10.250 / 10.709 | 11.562 / 11.334 | +1.312 / +0.625 |
| Pipeline | 930.458 / 968.645 | 854.687 / 866.417 | −75.771 / −102.229 |

GLB32 import is the only change whose magnitude exceeds both endpoint IQRs in both rounds.
Its reference IQRs are 95.177 / 97.459 µs and candidate IQRs are 106.468 / 92.615 µs. GLB32
extract increased in both rounds; only the first increase exceeded both IQRs. No repeated
regression qualified, including the index-only controls. This measures the whole cutover and
does not assign all of the import gain to any one allocation, copy or validation loop.

Two additional complete rounds used the same candidate executable over 14 cases and 110
file/memory lanes, including the F64 PLY control. All retained pairs pass semantics. The
[lane export](2026-11-11-structured-source-location-lanes.csv) preserves both rounds' medians
and IQRs. The GLB32 file pipeline is 2.880 / 2.806x Assimp, down from 3.176 / 3.300x in the
[prior checkpoint](2026-11-11-accepted-runtime-checkpoint.md). STL1 file pipeline straddles
3x at 3.406 / 2.913x. The 42 / 41 breaches include 41 repeated lanes: eight import, 18 prepare,
ten extract and five pipeline. GLB32 memory pipeline still takes 4.86 / 4.74x in the focused
comparisons.

Separate `/usr/bin/time -l` measurements use three retained memory-pipeline pairs per case
with zero warmups. These are whole-child peaks; the results are ineligible for timing.

| Case | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ repeated 16,384 | 15,908,864 | 26,836,992 | 0.593 |
| OBJ grid128 | 31,817,728 | 38,027,264 | 0.837 |
| GLB32 | 6,684,672 | 2,949,120 | 2.267 |
| F64-neighbor PLY | 5,013,504 | 4,407,296 | 1.138 |
| STL repeated 1,024 | 5,292,032 | 2,752,512 | 1.923 |

The exact candidate binary SHA-256 is
`227694b19fb41ff17f39d985711c2def8a163abb82014140620e5d70af5afdf8`.
The build manifest verifies 1,658 frozen tracked inputs before and after building the Cargo
artifact with Rust 1.95, ThinLTO, one codegen unit and the System allocator. Raw records, manifests,
layout diagnostics and the exact patch are under `target/review/format-depth-execution/structured-source-location*`.

## Next attribution

Small imports still spend time before authoring. In the earlier
[caller capture](2026-11-11-runtime-stage-attribution.md), STL1 spent 21.0 µs within session
attachment and 15.3 µs in terminal publication. The current import path still creates canonical
and evidence destination assemblies at attachment, each with attribution and commitment backing.
The [typed-terminal cutover](2026-11-11-typed-terminal-carriers.md) removed empty *source*
batches; these *destination* batches remain. `try_bind_typed_output_rows` appends the inline
commitments to the destinations and absorbs the existing evidence batch. This source trace names
real startup/terminal work, but the inclusive spans do not establish how much it costs.

The next feasibility pass should determine whether one primary commit can preflight and settle
the real evidence and commitments in place, with no destination batch backings or absorption.
The ordinary Store and transcript APIs also use publication assembly. Reuse their real ledger
checks and do not add a parallel Scene validator, account graph or failure precedence rule.
Retain fallback admission, the late cancellation frontier, original errors and joint eligibility.
