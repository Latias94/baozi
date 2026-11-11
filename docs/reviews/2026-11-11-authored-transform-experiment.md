# Reject the current sealed-transform representation candidate

KTD45 removes real repeated numeric validation but is rejected by ordinary timing.
The candidate passes focused behavior, strict lint and independent review, yet
two 55-memory-lane rounds establish zero repeated gains and one GLB32 extraction
regression. Its ten owned isolated files are restored and all 1,666 accepted
input hashes match. Main runtime remains `ec1ab0e`; U9 remains open.

## Actual representation round trip

`AuthoredTransform` already has private representation and checked constructors
for finite affine matrices and valid authored TRS. Baseline `StoredTransform`
expands that value into raw matrix/TRS fields. Its `authored()` reconstructs the
same value through `try_matrix` or `try_trs` during central validation, spatial
queries and edit correspondence. The accepted worker contains an actual
`StoredTransform::authored` body at `0x10006bc00`, with finite/affine comparisons
and quaternion arithmetic. This is executed numeric work, not merely duplicated
source declarations.

The candidate stores `Synthetic` or the original `AuthoredTransform`, returning
that immutable qualified value directly. Fresh materialization and Space outputs
keep their original representation and component bits; conversion math still
constructs its output through the checked constructor. Animation still requires
an authored TRS. The raw stored variants and reconstruction helper disappear.

Central validation continues to inspect actual retained root/source-node shape,
hierarchy, counts, ranges, attachment references and complete tables at the real
Validate boundary. Its fault test changes an authored row to Synthetic, because
an invalid raw transform is no longer constructible in that representation. No
skip flag, inherited Scene proof, cache, new allocation or alternate reader is
introduced. Unique public numeric rejection and conversion tests remain.

The candidate has five production and five fixture/test changes. Existing Core
and postprocess all-feature nextest passes 1,029 tests with six existing skips;
strict all-target/all-feature Clippy passes after unused raw-math imports are
removed. Independent correctness review reports no findings, residual risks or
testing gaps. No protocol-only replacement tests are added.

In the frozen candidate, the reconstruction callee is absent and the actual
world-transform caller has no raw revalidation call. Required world arithmetic
remains. This confirms deletion but does not establish the endpoint's cost.

## Ordinary comparison and disposition

Reference and candidate use the same absolute source directory, Rust 1.95,
opt-level 3, ThinLTO, one codegen unit, System and unwind behavior. All input
hashes match before and after building. Two 55-memory-lane A/B rounds use three
discarded warmups and 20 alternating retained Baozi/Assimp pairs per lane,
reversing campaign order in round two. All children pass semantic, precision and
copied-output checks. No Cargo, tests or profiler runs concurrently.

No lane improves beyond both endpoint IQRs in both rounds. GLB32 extraction
regresses by that criterion, with median microseconds (IQR):

| Worker | Round 1 | Round 2 |
| --- | ---: | ---: |
| Accepted | 10.605 (0.771) | 10.396 (0.823) |
| Candidate | 12.146 (0.479) | 11.938 (1.041) |

The [affected export](2026-11-11-authored-transform-lanes.csv) retains all lane
medians and IQRs. Candidate ratios exceed 3x in 24 memory lanes in each round;
this subset does not replace complete acceptance. No precise mechanism is
assigned to the extraction increase from this comparison.

Reference SHA-256 is
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`;
candidate is
`bd6cfdd2bed3978bf541017d7d85ece85228bf28ba0bdbdbbb26eb001c73a208`.
Exact patch, before/after source hashes, static receipt, focused logs, ordinary
reports and cleanup decision use
`target/review/format-depth-execution/authored-transform-*`.

Candidate hashes are checked before restoring all ten owned files. All accepted
hashes match afterward; main was never modified. Do not repeat final package,
RSS or full-matrix campaigns for this losing implementation. The structural
round trip is removable, but this implementation does not advance the measured
target. Accepted complete timing still has 41/41 breaches, all 41 repeated, and
all five selected RSS checks pass.
