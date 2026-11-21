# Small preparation calls and terminal ownership

The complete comparison on `fdcbe624` has four paths above three times the
Assimp median in both rounds. This follow-up tests two changes to preparation
and repairs the typed error from terminal storage settlement.
[Complete timing and memory](2026-11-21-selected-detector-and-temporal-layout.md#complete-timing-and-memory-on-fdcbe624)

## Preparation trials

Both experiments use the pinned Assimp 6.0.6 builds and the saved ordinary
Baozi executable from `fdcbe624`. Each pair retains 20 fresh children per
engine and path after three excluded warmups. Round two reverses the order
of the Baozi builds. The existing input, model and precision checks pass
on all selected paths. The table gives medians in microseconds for rounds
one and two.

| Change and path | Reference Baozi | Trial Baozi | Trial-round Assimp |
| --- | ---: | ---: | ---: |
| Separate result arms · STL1 file Prepare | 1.1460 / 1.0000 | 0.8125 / 0.9995 | 0.2915 / 0.2705 |
| Separate result arms · STL1 memory Prepare | 1.0000 / 0.9375 | 0.7710 / 0.9165 | 0.2500 / 0.2500 |
| Separate result arms · GLB1 memory Prepare | 1.3120 / 1.2500 | 1.0410 / 0.9170 | 0.4170 / 0.3545 |
| Shared execution loan · OBJ1 file Prepare | 22.3335 / 22.8750 | 27.0210 / 26.5205 | 4.3540 / 4.4375 |
| Shared execution loan · OBJ1 memory Prepare | 24.2705 / 22.5625 | 27.0830 / 27.1250 | 4.1665 / 4.5835 |

STL1 preserves topology and fields. Baozi answers from the Scene's topology
summary, with zero discovery actions and allocations. The ordinary executable
still calls `memcpy` with 320 bytes after read-only control and before forming
the public result. The earlier `31d9ba67` executable contains the same copy.
The trial splits the no-effect and rejection arms before final read-only
control. On 18 paths, GLB1 memory Prepare alone improves beyond both IQRs
and the 150 ns threshold in both rounds. The STL1 difference varies by round.
The release binary still contains a 320-byte copy within the Prepare function.

The second trial lends the original execution through generation and Core
field installation. Core alone retains the mutable Scene and the pending
rollback owner. The preparation exit and build entry polls remain separate.
No difference exceeds both IQRs and one microsecond in the same direction
twice across the 24 Prepare and Pipeline paths. The OBJ1 Prepare medians
increase in both rounds. Both trials remain isolated.

The local artifacts use `read-only-result-20261121` and
`lexical-prepare-region-20261121`. The original release inputs and the isolated
source are hash-verified after each build.

## Preserve the first seal rejection

The regression leaves 32 B of scratch live at sealing. Final progress runs
and the observer's destructor releases its 24 B reservation. A separate
owner keeps the remaining 8 B alive. The previous settlement reports 8 B as
its typed error. `25717d0f` preserves the first seal's 32 B detail when the
ledger cannot finish after cleanup. The test checks that the observer runs
once, no generation is issued and the other owner can still read and
release its original storage.

The focused regression fails with 8 B before the repair. The repaired
Operation suite passes 243 tests on Rust 1.95.0. The terminal cause precedence
and final progress delivery use the existing rules.

## Keep one owner for progress and detection

The progress table owns its actual allocation. Growth admits the old and
replacement backings together and releases the old charge after freeing it.
Completion reads the original work and storage rows directly. The numerical
owner no longer keeps a second progress capacity or reconstructs administrative
bytes again during sealing. The poll owner records the first control failure
and when the invocation observes it. The import selector keeps the detector
callback, caught-unwind settlement, evidence recording and progress delivery
under one numerical loan, with a real checkpoint before recording.
[Operation contract](../adr/0047-operation-ledger-evidence-and-resource-accounting.md)

The combined source at `6f7d308a` passes 749 all-feature Operation and Import
tests, strict Clippy for both crates and workspace formatting. Initial
compilation exposed tests which still used the replaced private control slot.
They now check the original owner and the same disposal results. Strict
Clippy also found an extra borrow in a progress allocation test. The production
source and verification receipts use `owned-control-progress-20261122`.

Two reversed rounds of 72 paths match the original model and precision checks.
Grid128 memory Import is the one repeated gain beyond both IQRs and the
practical timing floor. It drops from 10.4420 / 10.1058 ms to
10.1425 / 9.8532 ms. Assimp measures 8.0786 / 7.9115 ms in those rounds.
STL1 memory Import is 64.6460 / 55.7080 µs before and 67.9795 / 59.3130 µs
after. Assimp measures 20.3125 / 17.9790 µs. There are zero repeated
regressions and no demonstrated small-model improvement from this change.

## Finish known unchanged requests before building selection state

For a scene-wide request, the existing topology summary can determine that
no fields or topology can change. An empty explicit selection also needs no
discovery. Both now finish before constructing the selection cursor and its
workspace. The same initial control check, final event and final checkpoint
run. Explicit nonempty targets still resolve in caller order. A changed selection
still uses the original reversible edit.

The isolated release comparison measures 18 paths against `6f7d308a`, with a
150 ns practical floor for read-only preparation and one microsecond for
OBJ1 normal generation. Fourteen paths improve beyond both IQRs and the
applicable floor in both rounds. No path repeatedly regresses. Medians below
are microseconds. The first isolated build failed because both result closures
tried to move the same resource evidence. The second returns each branch
directly and passes every original model and precision check.

| Path | Reference Baozi | Summary-first Baozi | Trial-round Assimp |
| --- | ---: | ---: | ---: |
| STL1 file Prepare | 1.3960 / 1.3750 | 1.0835 / 1.0210 | 0.5420 / 0.4160 |
| STL1 memory Prepare | 1.3340 / 1.3750 | 1.0415 / 1.0420 | 0.5420 / 0.4590 |
| F64 PLY memory Prepare | 1.4160 / 1.3750 | 1.0410 / 1.0000 | 0.5415 / 0.5410 |
| OBJ1 memory Prepare | 28.2290 / 27.5830 | 28.2710 / 28.5210 | 5.9585 / 6.1875 |

The all-feature Postprocess suite passes 377 tests with two skips. The
paired raw results use `early-summary-20261122-r2`; the later production
comparison uses its own executable and source receipt.

## Resolve repeated OBJ material declarations and complete probes

The parser keeps the current bound material ID while it waits for geometry to
use a new declaration. A same-name declaration then reuses the bound ID after
one interruptible comparison. Assimp compares the active material name before
looking it up as well. Baozi keeps first-geometry use order, empty declaration
reset semantics, and its existing MTL and texture acquisition order.
[Assimp material selection](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/Obj/ObjFileParser.cpp#L691-L729)

The 64-material fixture with 4,096 repeated declarations imports within two
million work units and retains all material names, ordered bindings and face
counts. A separate extensionless file places its first point on line 65.
The partial probe stays inconclusive. The complete probe now finds the point
within its already admitted byte window. Removing the extra line limit fixes
the false contradiction. The regression returns `NoMatch` before the fix.
All 216 OBJ tests pass. Strict OBJ and Postprocess Clippy and formatting pass.
