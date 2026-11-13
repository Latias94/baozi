# Current retained-factory protocol: no selected performance change

Runtime `409802d` remains unchanged. This investigation checks whether final storage factories
repeat enough type-independent protocol to justify another common-layer refactor. It does not
reopen the rejected whole-output-executor erasure or change the final timing workload.

## Linked and source findings

The qualified ordinary binary is
`ad3bfd1ff68736ea66af018cd569b749002a052fa3ab7461d9a65aeddfe0d5e2`.
Its 44 named factory/control symbols have 153,804 bytes of next-text-symbol spans. These spans
include alignment, typed builders and unwind cleanup; they are not a duplicate-protocol budget.
Bounded disassembly of the largest closures finds actual deformation, animation and appearance
allocation, writes and semantic checks. Four surviving named prepared-factory shells are
1,928–2,260 bytes each; other shells can be inlined. This does not establish their total cost.

The source read separates typed header layout, concrete preparation/build calls, typed rejection
and value destruction from work, storage and account operations. The latter already reach shared
numeric implementations. Concrete values must still be destroyed while their actual backing
reservations are live. A new object coordinating the complete factory lifecycle would add a
borrow and cleanup protocol without a demonstrated material target.

One small duplication remains: the factory resizes physical bytes, then reconciles the complete
physical byte/allocation shape. The second operation can be a no-change return; a second counter
lock is conditional on a real allocation-count reduction. No actual frequency or material saving
has been established. Consolidating that responsibility is an optional reservation-interface
cleanup, not a selected performance change.

## Bounded current-source diagnostic

An isolated overlay times four regions of each real factory call:

- Entry checkpoint, complete capacity fold, semantic-byte charge and backing admission.
- Transition after preparation: execution state, pending-work settlement and Producer admission.
- Runtime/panic recording and ordinary/factory work settlement after the catch returns.
- Actual-shape reconciliation, typed shared-owner binding and logical attribution transfer.

Preparation and concrete build callbacks are excluded, including nested factories invoked during
preparation. The successful build's action/string-completion eligibility checks are also outside
the four regions. Consequently these are four non-overlapping protocol regions, not a complete
factory-time decomposition. There are no per-action clocks, skipped work or import warmups.
Diagnostic emission happens after the existing comparison call returns.

Both rounds use 23 fresh children per case, excluding the first three. Case order reverses in
round two. All **184 original analytic and precision observations pass**, with matching counts
for all four regions. No Cargo, tests, sampling or second collector overlaps collection.
Values below are diagnostic medians in microseconds, round one / round two. The sum is formed
within each observation before summarization; it is not the sum of independently computed medians.

| Input | Factory calls | Capacity | Admit | Resolve | Bind | Four-region sum |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| OBJ1 | 13 | 1.812 / 1.854 | 1.332 / 1.353 | 0.417 / 0.457 | 2.604 / 2.644 | 6.230 / 6.274 |
| GLB32 | 138 | 6.331 / 6.185 | 3.877 / 3.897 | 2.586 / 2.457 | 10.041 / 9.853 | 22.676 / 22.021 |
| STL1 | 12 | 2.355 / 2.002 | 1.040 / 0.876 | 0.375 / 0.334 | 2.084 / 1.896 | 5.789 / 5.086 |
| STL1024 | 12 | 1.855 / 2.439 | 0.813 / 0.980 | 0.314 / 0.334 | 1.771 / 2.292 | 4.711 / 6.066 |

Timer/TLS overhead and changed code layout are included. These values are neither ordinary
latency qualification nor estimates of removable time. The four-region STL1 sum has IQRs
1.186 / 2.697 us. It does not explain the approximately 100-us ordinary first-import endpoint.
Deleting actual admission or physical ownership would change behavior and would not follow from
these measurements.

## Decision and evidence

Keep the existing factory. No source change, dependency, public API or test is added. The evidence
does not support a material shared-factory refactor. The next independent question concerns
public immutable geometry readers' use of construction-time semantic projections; it has no
presumed performance result.

Machine-local `current-retained-factory-linked.json`, three bounded assembly files and
`current-factory-spans-*` under `target/review/format-depth-execution/` retain the identities,
source hashes, diagnostic overlay and all observations. The bounded source read is
`.git/baozi-review/format-depth-execution/current-retained-factory-protocol-read.md`.
The diagnostic binary is
`cb4fa5fee29fff540c344a674ac96249006814ff27e24718b7c0b34145aea91e`.
Its build uses the established absolute isolated source path, Rust 1.95, O3, ThinLTO, one codegen
unit, System allocation and unwind. All 1,666 isolated baseline inputs are verified restored;
main source hashes remain unchanged. An initial artifact-generation attempt stopped on a binary
fixture's UTF-8 decoding before applying the overlay; binary differences are subsequently recorded
separately from textual diffs. No product compilation or correctness failure occurred.

The final ordinary [110-path and memory results](2026-11-13-gltf-active-reader.md) remain current:
18 paths exceed 3x in both rounds, and the 1.2x aspiration is unmet. This diagnostic closes only
the proposed factory attribution, not the overall optimization goal.
