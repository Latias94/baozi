# Reject the current borrowed cancellation poll contrast

KTD51 is rejected. Polling the cancellation signal through its original control
owner removes a temporary Arc clone/drop and reduces actual linked code. Existing
behavior, strict lint/format and independent review pass. Two ordinary
55-memory-lane comparisons establish no repeated gain beyond both endpoint IQRs.
The one owned isolated file is restored and all 1,666 accepted input hashes
match. Main runtime remains `ec1ab0e`; U9 and the goal remain open.

## Original owner and actual code

The baseline clones the private `Arc<dyn CancellationSignal>` before synchronous
`catch_unwind` polling. The original strong owner stays in `OperationControl`
throughout that call. `CancellationSignal` already requires `RefUnwindSafe`;
the candidate borrows that signal within the same catch and returns an owned
bool or panic payload. Its borrow ends before any error-arm disposal. No signal
reference escapes and no new allocation, unsafe code, public method, type bound,
control state or owner is added.

The candidate retains cancellation-before-deadline order, every real checkpoint,
final delivery and both disposal boundaries. Method panic, destructor panic and
opaque payload containment remain at their existing owners. The absent-signal
branch still checks the deadline. This is a change to temporary reference
ownership, distinct from the earlier rejected empty-control success shortcut.
Global Requested/trusted cause precedence is unchanged.

Under the same Rust 1.95 O3/ThinLTO/one-unit/System/unwind profile:

| Linked quantity | Reference bytes | Candidate bytes |
| --- | ---: | ---: |
| Instruction section | 5,607,052 | 5,600,920 |
| Actual preparation caller | 21,344 | 20,428 |
| Three matched service-admission bodies, each | 2,584 | 2,344 |
| Fourth matched service-admission body | 2,620 | 2,388 |

The instruction section loses 6,132 bytes and the preparation caller loses 916.
The original signal retain/release instructions disappear from the relevant
callers, while legitimate disposal remains. These are linked-code facts, not
executed default-path instruction counts, a fault explanation or a time saving.

## Behavior and ordinary comparison

Operation, Import and postprocess all-feature nextest passes 1,863 tests with
two existing skips. Strict all-target/all-feature Clippy and workspace fmt check
pass. Existing tests cover sticky cancellation/deadline causes, real Validate
cancellation, method panic combined with destructor panic, opaque payloads,
independent extension disposal, final poll/observe/poll ordering, publication
failure and original owner recovery. Independent correctness review reports no
finding, residual risk or material testing gap. No implementation-mirroring
reference-count test is added.

The reference and candidate build from the same absolute isolated source
directory. Only `crates/baozi-operation/src/coordinator.rs` differs; all 1,666
input hashes match their frozen manifests before and after building. Both
ordinary rounds cover all 55 existing memory lanes, with three discarded fresh
warmups and 20 alternating retained Baozi/Assimp pairs per lane. Round two
reverses reference/candidate campaign order. All semantic, precision and copied
output checks pass. No Cargo, test, profiler or other timing runs concurrently.

No lane has a repeated gain or regression beyond both endpoint IQRs. Candidate
ratios exceed 3x in 24/25 memory lanes across the two rounds; a threshold count
alone does not establish a retained improvement. The
[complete affected export](2026-11-11-borrowed-cancellation-poll-lanes.csv)
preserves medians, IQRs and ratios for both rounds. No complete acceptance matrix
is inferred from this subset.

## Identity and cleanup

Reference SHA-256 is
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`;
candidate is
`e38ce05724f9dd326b2c5f1f51ced0f00dfa81ead56fb504883e8635fb112336`.
Exact patch, frozen source/build manifests, linked inventory, qualification logs,
ordinary reports and cleanup decision use
`target/review/format-depth-execution/borrowed-cancellation-poll-*`.
The review is in
`.git/baozi-review/format-depth-execution/borrowed-cancellation-poll-review.md`;
its agent is closed.

Candidate hashes are checked before restoring its single owned isolated file;
all 1,666 accepted input hashes then match. Main runtime is untouched. No package,
RSS or complete-matrix qualification follows this rejection. The accepted full
checkpoint retains the same 41 repeated timing breaches and five passing selected
RSS observations. Actual removal of temporary ownership is insufficient to
claim progress on the outstanding latency target.
