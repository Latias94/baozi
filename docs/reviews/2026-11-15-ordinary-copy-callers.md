# Price actual ordinary copy calls before changing their owners

The current small-model endpoints perform many real external copies, but their accumulated
copy-function entry durations are small: OBJ1 Prepare observes 37 calls / 42,743 bytes at
0.5417/0.6042 us, and STL1 Import observes 94 calls / 88,370 bytes at 1.6042/1.4375 us.
These do not establish copying as the principal cause of the remaining first-use difference.
No Scene boxing, error indirection, transaction split or terminal ownership change is selected.

The type check also corrects a tempting explanation: the repeated 1.7-KiB values are successful
edit candidates and actual owned state, not 1.7-KiB error values. `SceneGeometryEditCandidate`
is 1,760 bytes; `SceneEditRejection` is 56 bytes. Keeping that distinction prevents another
error-transport redesign based only on large memcpy operands.

## Observe the qualified ordinary executable

Use the unchanged `7d63212` ordinary candidate from the
[single-entry qualification](2026-11-15-single-entry-quiescence.md), SHA-256
`ca5ccbd1078dbbb2a7c0311ad06b8b86e3e41190f0e15e48ffcb443a467b5caa`.
No Rust production code, consumer, dependency, compiler flag or public clock changes.
Clock traces and actual disassembly verify the original memory Import and Prepare boundaries,
including Prepare's elapsed-call parent. Prepare still follows a complete real import.

Inject a native observer around external `memcpy`/`memmove` entries. Call the original routine
with its original arguments, recording only caller offset, operation kind, count, byte count,
min/max length and accumulated elapsed ticks in 256 fixed slots. Exclude nested entries.
Initialize the fixed storage and timer before the original start clock; do not touch the target
image's code pages. Stop observing before reporting. No model bytes, strings or object contents
are logged, and no source/destination payload is inspected.

The concrete ordinary callers are synchronous and single-threaded. The observer uses one static
nested-entry guard for those callers; it is not a general concurrent interposer or product tool.
Two tick reads per entry, hook branches, caller aggregation, clock quantization and changed
process state can perturb the result. Inline copies are absent from the entry counts. Entry
durations exclude caller setup, hook aggregation and surrounding ownership/destruction.
Do not subtract these observations from a different binary or observer's endpoint clocks.

Two rounds reverse case order. Each case/round excludes three complete children and retains
twenty. All **92 complete analytical/precision validations pass**, and every non-time summary
agrees within the case. Caller/kind/count/byte/min/max signatures are identical across every
child of a case. No agent, build, test, sampler or competing collector overlaps collection.
The [four-row export](2026-11-15-ordinary-copy-callers.csv) retains medians and IQRs.

Microseconds:

| Endpoint / round | Observed endpoint median | Endpoint IQR | Accumulated copy entry median | Copy calls | Copy bytes | Distinct sites |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| OBJ1 Prepare / 1 | 32.1040 | 11.9060 | 0.5417 | 37 | 42,743 | 37 |
| OBJ1 Prepare / 2 | 36.3540 | 7.1045 | 0.6042 | 37 | 42,743 | 37 |
| STL1 Import / 1 | 95.6460 | 21.39575 | 1.6042 | 94 | 88,370 | 91 |
| STL1 Import / 2 | 97.0415 | 21.24975 | 1.4375 | 94 | 88,370 | 91 |

These wall intervals include the observer and are ineligible for ordinary speedup claims.
The timer timebase is 125/3 ns per tick; individual entries can legitimately observe zero.
Accumulated per-child totals are summarized directly rather than summing site medians.

## Identify actual state rather than infer it from byte counts

Map all unslid caller addresses into the original executable's actual symbol ranges and retain
instruction windows at the largest calls. Most large OBJ operands occur under
`prepare::execute_selected`, with 1,760-, 1,752-, 1,704- and 1,696-byte transfers.
The actual `stage_changes` return and `materialize_request` construction each copy a
1,600-byte block. These move staged domain-owner headers; they are not another copy of all
Position/Normal arrays. The existing selected writer shares unchanged payload allocations.

STL's largest calls under `run_import_session` move 3,952-, 3,008-, 2,504- and 2,496-byte
aggregate state. Actual Scene construction/publication also transfers 1,968-byte owners.
Different operands can contain overlapping fields or variants, so their byte totals cannot be
reported as distinct live Scene storage, heap allocation or duplicated numerical payload.

Compile a layout-only caller against the exact four release rlibs from the ordinary Cargo
artifact receipt, preserving their hashes. Rust 1.95 ThinLTO consumes those actual artifacts;
this is neither a reconstructed layout estimate nor a new library build.

| Actual type | Bytes | Alignment |
| --- | ---: | ---: |
| `ValidatedScene` / `SceneCandidate` | 1,968 / 1,968 | 8 |
| `SceneGeometryEditCandidate` / `SceneSpaceEditCandidate` | 1,760 / 1,656 | 8 |
| `SceneEditRejection<PostProcessDimension>` | 56 | 8 |
| `SceneEditDirectCompletion<SceneGeometrySelectionEvidence>` | 304 | 8 |
| `PreparationCause` | 64 | 8 |
| `PostProcessRunError` / `PostProcessInvocationFailure` | 184 / 184 | 8 |
| `ImportReport` / `ImportRunError` | 3,232 / 1,240 | 8 |
| `StoreRuntimeError<PostProcessDimension>` | 56 | 8 |

These private Rust layouts describe this target/build, not a public ABI guarantee. A layout
coincidence alone does not associate every anonymous operand with a particular source variable.
Source call chains, candidate types and the actual success path support the narrower
interpretation above. Prior direct-builder, fallible-scope and inline-domain experiments
already have neutral decisions; larger aggregate operands do not reopen those treatments.

## Keep the failed observation attempts

The initial observer aborts before a model clock. Its disassembly shows TLS resolution at
memory-hook entry, including the nominally unarmed branch; that can reenter memory operations
during runtime initialization. The concrete single-thread observer removes TLS from its guard
and completes clock tracing. A 64-slot preflight then exhausts its fixed capacity on STL;
retain that failure and the original source/library, increase the fixed array to 256, and use
only the distinct completed observer. Final observer SHA-256 is recorded in its receipt.

The first direct layout link sends Rust LLVM 22 bitcode to the host LLVM 21 linker and fails.
One malformed retry inserts flags between a flag and its argument and also fails. Retain both
original receipts. The corrected caller explicitly uses Rust ThinLTO and one codegen unit,
links the same rlibs successfully, and prints the actual sizes above. No target toolchain,
library flag, dependency or main-tree lockfile changes to repair these private diagnostics.

Machine-local `ordinary-copy-callers-20261115-*` retains observer versions, initial gates,
clock traces, preflight, all 92 children, summary, complete symbol/site mapping, actual
disassembly and layout source/rlib identities. Current production remains `7d63212`; no
source test or full timing/RSS/archive campaign is repeated for report-only findings.

The original goal remains unfinished. The next bounded question is whether the original work
kernel's existing producer-open/integrity state already enforces quiescence, making repeated
whole-dimension scans unnecessary. That requires an actual mutation-path audit, including
low-level Ledger consumers and real failure cleanup, rather than another duplicate-entry,
cache, accounting batch or layout experiment.
