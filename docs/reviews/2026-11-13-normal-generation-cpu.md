# Locate current normal-generation CPU work through the public consumer

The exact F32 determinant is the largest visible exclusive function within the current generation
subtree: **41.33% / 41.70%** of OBJ16384 generation samples and **29.64% / 32.16%** of the
missing-normal Grid128 samples. The grouped output publisher contributes **2.39% / 2.44%** and
**2.40% / 0.81%** respectively. This directs the next algorithm read toward exact determinant
execution rather than another output, descriptor or whole storage-owner rewrite.

These are CPU-sampling proportions within one visible call subtree, not percentages of fresh
import latency, absolute time, arithmetic-only work or promised savings. The exact expansion
performs required cancellation-sensitive arithmetic. An optimization must preserve its product,
TwoSum, zero-elimination and final-estimate order; replacing it with Assimp's ordinary edge cross
would change the numerical contract.

## Actual public caller and source identity

Source is committed `d62cba0c06d5739ab17b63caf0192bc3a34104b9`. A small independent driver calls
the maintained `baozi_asset_consumer::comparison::measure_file` with StagePrepare, memory IO,
missing normals and the original fields/work budget. Each iteration performs the real complete
import, prepare, observation and destruction. It does not reconstruct retired APIs, call a private
kernel or omit a required service. Its seven-second loop only keeps the process alive for sampling;
its completion count is not a benchmark.

The first complete summary of each child passes the maintained collector's original analytic and
precision validation. All four children and 5,001 subsequent full calls finish successfully. They
are not 5,005 separately oracle-checked outputs; the four initial observations carry those checks.
The process is deliberately warm during sampling. The official fresh-child timings remain in the
[ordinary group-output report](2026-11-13-normal-group-output.md) and are not relabeled.

The diagnostic driver uses Rust 1.95, O3, ThinLTO, one codegen unit, System and unwind, with no
allocation instrumentation or library-source overlay. Every resolved dependency name/version/
registry/checksum matches the maintained assets consumer's lock. The initial isolated lock chose
syn 3.0.10 instead of 3.0.9; it is pinned to 3.0.9 and rebuilt before any sample is collected. The
initial unsampled executable and its manifest remain separate. The actual sampled SHA-256 is
`897ec27fd44b42c06a60c5ef7f7bfd6f47e478c506dcdbfb752e40e130965340`.
All 610 original runtime source inputs match the ordinary d62cba0 build; the driver/manifests/lock
have their own recorded hashes. A different caller path and linker context mean this binary is
diagnostic-only even though the library source and dependency selection match.

## Four serial samples

Two rounds each sample OBJ16384 and the existing missing-normal Grid128 derivative, reversing
case order in round two. `/usr/bin/sample` observes each live child for five seconds at 1 ms after
its validated ready line. No Cargo, tests, ordinary collector or other profile overlaps sampling.
All four sample commands and children exit successfully. Preceding static linked-code evidence is not used to manufacture sample counts.

The parser derives complete exclusive leaf weights from the actual call tree, verifies nonnegative
weights and exact root/self totals, then selects only leaves with an actual visible
`normals::input::generate` ancestor. Inlined bodies remain attributed to their emitted caller/leaf.
Nested inclusive samples are not added. Full-process roots include real import/observation/drop;
only the selected generation subtree is the denominator for the function proportions below.

The [four exported rows](2026-11-13-normal-generation-cpu.csv) contain literal counts. Values are
round one / round two:

| Task | All root samples | Visible generation samples | Determinant self / generation | Position read self / generation | Publisher self / generation |
| --- | ---: | ---: | ---: | ---: | ---: |
| OBJ16384 | 3770 / 3766 | 1004 / 1024 | 41.33% / 41.70% | 10.76% / 8.59% | 2.39% / 2.44% |
| Missing-normal Grid128 | 3774 / 3769 | 749 / 737 | 29.64% / 32.16% | 8.28% / 6.11% | 2.40% / 0.81% |

The cached candidate's run_action frame is also substantial, but contains inlined membership,
area accumulation and other real body work. Its complete frame cannot be classified as controller
overhead. StoreActionExecution begin/complete and normal observe frames are separately visible;
those remain real budget and cancellation mechanisms. Function sizes or stack edges do not provide
a removable-time estimate. No fraction is multiplied by ordinary latency to predict a speedup.

## Decision boundary

Read the actual six-product F32 determinant and its linked dynamic-axis/expansion-loop operations
before selecting a bounded change. Constant axes, a fixed-step implementation or simpler exact
expansion state are questions, not accepted treatments. Preserve vertex-identity canonicalization,
opposite-face bit cancellation, extreme/subnormal values and the F64 branch. Do not introduce
model/coordinate caches, a floating error cutoff, a second numerical backend or larger budgets.
The independent private cross-slice cleanup has a different justification: no production caller
requests uncached Smooth or cached Flat. It must retain the same actual cached arithmetic,
allocation and control costs; its removed branch's 96-byte copy is not measured production cost.

Machine-local `normal-stage-public-profile-*`, `normal-stage-public-cpu-*` artifacts retain the
exact build/lock/source identities, first outputs, commands, raw stacks and per-leaf summaries.
The minimal driver lives under `.git/baozi-review/format-depth-execution/normal-stage-public-profile`.
No product source changes in this investigation. The current ordinary source remains d62cba0,
with 17 repeated paths above 3x and the 1.2 aspiration open; this CPU investigation closes neither.
