# Send only changed geometry into the edit transaction

Parent: [existing-format depth](2026-11-10-1234-refactor-format-depth-extension-plan.md).
Baseline runtime: `1a2b82f93c2071c95a9c8e12035477ef5677032f`.

The integrated Prepare capture locates 29,645 instructions versus Assimp's
7,918, while the actual Normal generation subtrees are 3,620 versus 4,471.
Those overlapping subtree counts do not price a proposed deletion. A concrete
source inspection finds an independent ownership problem: Postprocess already
stores changed payloads separately but copies every selected ID, backfills the
unchanged prefix, and submits a full Core selection row for every unchanged
primitive. The only escaping obligation for those unchanged requests is the
public selected-target count. Unchanged primitive resolution is generation-wide
and does not depend on retaining those rows.

Move the observed selection count to `GeometryPreparationReport`, owned by the
preparation which actually visits/validates the selection. Pass only changed
replacements into the ordinary Core transaction. Remove Core's old count-only
summary/getter after its last production consumer moves; the actual field,
reconstruction, metadata and remap facts remain. There is no count override,
trusted bypass, new Core entry point or validation framework. Remove
the unused ID backing, prefix cursor/backfill, first-index state and their
protocol-only fault hooks. Preserve real changed-buffer cleanup and denial,
control and failed-edit assertions at the surviving boundaries.

All explicit targets still resolve in caller order before duplicate/topology
checks. Canonical processing, first changed spatial binding, source precision,
field/morph/tangent dependencies, actual budget admission, final control and
atomic publication remain. The application report retains the full observed
selection count, while Core receives only the edits it can apply. No-op whole
requests retain the original generation and zero edit storage.

Use the existing 4,095 Points plus one Triangle case to record operation peak
before/after at the original 2,883,584-byte budget. An additional 128 KiB
public-operation regression must fail on the baseline and pass after the cut
without losing any selected-count or field-write facts. The full Assets
workflow retains its separate coordinate-conversion budget and output checks;
its maximum across operations is not the Normal operation's peak.

Main owns production Postprocess changes and the public budget regression.
A disjoint source worker may migrate the two internal preparation test files;
only main runs Cargo/fmt/tests/builds and measurements. Run Postprocess tests,
strict lint and relevant Assets workflows, followed by integrated verification
on frozen source. Use two reversed original32-memory comparisons to identify
actual elapsed changes. Retain this cut for removing demonstrated unnecessary
storage even if the tiny-call latency result is neutral; do not call it the
principal timing repair without measured evidence. Current complete110/RSS
and package qualification remains associated with the baseline until refreshed.

## Execution checkpoint

The baseline reproduces the 128 KiB denial at a 1,409,444-byte ScratchBytes
request. The original fixed-budget case peaks at 1,409,724 live bytes. After
the cut it peaks at 1,020 live/740 staging bytes, preserving the 4,096 observed
targets, one reconstruction, exact fields and a zero-staging second no-op.
Operation 244 and Postprocess 366/two skips pass. Full workspace nextest passes
3,059/six skips on the frozen 1,080-input source, run
`7d3f65b8-fdb5-4de4-a82f-8bfbde0a40a3`. All ten final verification steps pass,
including 32 docs, strict workspace/Assets Clippy, Assets 159/one skip, Scene 10,
fuzz 16/all bins and formatting. Ordinary paired measurement remains pending.
Its reference and candidate both contain the independent `b51dbf85` retained-
release repair, isolating the preparation deletion. No elapsed improvement is
inferred from the capacity reduction.

The initial reversed32 pair has zero repeated elapsed gains and one repeated
Grid128 no-op regression (1.5840/1.6250→2.1665/2.1460 us). Its raw results are
retained. The entry returns from the existing summary without executing changed
preparation. A bounded trace export times out; static entry/stack reductions do
not explain that runtime result. Final Core count cleanup is separately tested
and must receive its own ordinary comparison. Do not silently relabel the first
candidate or discard the regression. Final Core/Postprocess 1,154/six skips,
strict all-target/all-feature checks and formatting pass after the three-file
count removal. That does not replace final elapsed observations.

Final runtime `a667a919` / binary `05cf908c` completes its own reversed32 pair,
ten exact archives/618 Rust members plus twelve extracted configurations, two
complete110 rounds and five RSS cases. The reversed pair remains0 gains/1
Grid128 no-op regression beyond both IQRs; removing the count duplicate does
not repair it. Current complete medians reach65/66 paths within1.2x, with5/5
above3x and4 repeated. All five RSS ratios remain below3x. The final capacity
recheck remains1,020 live/740 staging bytes. The
[report](../reviews/2026-11-19-changed-preparation-only.md) records every failing
path and both versioned paired exports. The representation cut is retained for
its demonstrated storage/ownership correction, with no elapsed gain claim.
Parent U9 and the original timing goal remain active; the no-op regression's
specific elapsed cause remains unresolved.
