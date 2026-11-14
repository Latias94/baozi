# Reject isolated profile-origin action batching

Status: measured treatment rejected; all production, candidate-only test and
label changes removed. The accepted runtime remains `ccafc13`, with preparation
action contract v27. No compatibility path or batch-cost helper remains.

## Located work and one treatment

The [current preparation attribution](2026-11-14-preparation-action-residual.md)
places 40/42 action-management self samples under actual profile-state building
in the 256-mesh case. An independent real-count diagnostic confirms 1281 input
origins, all 1281 retained, no metadata descriptors and 2562 actual state-write
actions. The row writer separately admits owner mapping and appending for every
kept record. OBJ1 uses the existing no-rewrite sharing route.

The treatment changes only this origin writer. Each bounded action performs
the same ordered owner mapping, output membership, logical/physical capacity
checks and exact `{ owner, source }` write. It adds no allocation or cache,
and leaves metadata writing, source payload sharing, profile planning, final
relation closure, geometry and normal arithmetic unchanged.

A conservative cost includes two partition-search comparison bounds plus
eight fixed row units. For mapping count M, the comparison bound is
`ceil(log2(M)) + 1` when M is nonzero, and zero otherwise. Chunk length is
`min(32, floor(256 / row_cost))`, so the actual cancellation frontier remains
bounded. Candidate-only tests cover 65 rows, rejection before the second
batch, capacity exhaustion after 64 writes, exact source indices and absence
of nested scalar admissions.

The candidate migrates current action labels to v28. It passes 1079 Core and
Postprocess all-feature tests with six existing skips, run
`2ddfcb6c-91b9-43e2-b90e-c29195b14476`, strict affected all-target/all-feature
Clippy and formatting. These are checks of the experimental candidate.

## Complete ordinary public workflow measurements

The reference is qualified sparse-query runtime `ccafc13` and ordinary binary
`a46e6eaeaf61f7cccf30da8233b95fcc10ef245643485905851af56526f3f9af`.
Candidate:
`a4b091e0421312434c5e78971a59b6120655ce7f5197314a2d2d68952de5d186`.
Both binaries are 6154784 bytes. Rust 1.95/O3/ThinLTO/one-codegen-unit/System/unwind,
the complete public caller, clocks and original semantic/precision oracles stay
unchanged. Every variant/path/round uses 20 fresh retained children after three
excluded children; two rounds reverse variant order. Builds, tests and sampling
do not overlap collection.

| Supplemental workflow | Reference us R1/R2 | Candidate us R1/R2 | Candidate's Assimp us R1/R2 |
| --- | ---: | ---: | ---: |
| Named-mesh GLB32 Prepare | 72.771 / 72.500 | 70.729 / 64.500 | 10.375 / 10.229 |
| Named-mesh GLB256 Prepare | 257.917 / 262.9585 | 248.3335 / 245.896 | 43.5205 / 44.0835 |
| Named-mesh GLB256 Pipeline | 1554.521 / 1557.7705 | 1560.646 / 1556.7915 | 533.3955 / 535.500 |

The 256-mesh Prepare reduction is nominally 3.716/6.489%. Round one's 9.5835 us
difference does not exceed the candidate 11.20875 us IQR; its reference IQR is
9.083 us. Round two's 17.0625 us difference exceeds both 10.94775/11.7915 us
IQRs. This is zero repeated qualified gains. The four supplementary paths
have zero repeated qualified regressions. Eight original OBJ/GLB/F64-PLY
Prepare/Pipeline controls likewise have zero repeated gains or regressions.
Every maintained semantic and precision oracle passes.

The [eight supplementary paired rows](2026-11-14-origin-row-batches-meshes.csv)
and [sixteen original control rows](2026-11-14-origin-row-batches-controls.csv)
retain all absolute medians, IQRs and contemporary Assimp controls.

## Decision and remaining question

Reject this isolated batching implementation. A real repeated protocol and
lower conceptual action count do not establish a stable first-call workflow
improvement. Keep the original observations without rerunning the unchanged
treatment to seek a favorable result. The cost helper, writer helper,
candidate-only test and current v28 migration are all removed; v27 remains
the actual contract.

Before removal, the complete owned diff and all frozen candidate inputs are
checked. Only the 17 reviewed paths belonging to this treatment are restored
to their accepted bytes. All 611 ordinary runtime/consumer input hashes then
match `ccafc13` exactly. The earlier accepted qualification remains attached
to that runtime; candidate tests are not presented as a fresh restored-source
full run. No new consumer/package/full 110/RSS qualification is claimed.

The profile write remains a concrete cost source, but source-owned identity
remapping and actual record reconstruction remain part of this experiment.
The next responsibility question concerns why inserting generated attributes
forces a whole profile-origin rewrite, and which identity/address relationships
actually changed. Another batch size or empty-action executor experiment does
not answer it. The small-model first-use contribution also remains separately
unresolved; the no-rewrite OBJ1 control cannot be repaired by this origin writer.

Machine-local `origin-row-batches-*` preserves the frozen source treatment,
verification, ordinary reports, complete rejected patch and decision receipt.
