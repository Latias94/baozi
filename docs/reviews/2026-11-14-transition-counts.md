# Count the current import transition work

The corrected count-only audit identifies very frequent parser control checks on
large OBJ inputs. Grid128 performs 451,057 parser admissions, including 133,364
empty admissions used for explicit polling, and 455,071 total control-kernel
calls. These are counts, not exclusive time or removable-time estimates. The
remaining small STL first-use gap and large format-processing gaps are different
problems.

## Correction and method

The first audit double-counted ordinary actions at the wrapper and begin_action
entry, omitted control polls made directly by the coordinator, and put empty
parser admissions into the grouped-batch column. Those original receipts remain
machine-local under `current-transition-counts-*`; their action, poll and grouped
counts are superseded by this V2 audit. The earlier text also overstated semantic
verification: checking a successful status and scalar width alone was not the
maintained analytic output validator.

V2 counts control at the one shared `poll_operation_control` kernel and counts
ordinary action entries only at `StoreActionExecution::begin_action`. That latter
metric excludes copy actions using the separate `run_copy_unit` path; it is not
the total of all actions or work units. Retained factory builder actions are
counted separately. Parser admissions are partitioned into zero, one, or more
than one dimension. All three categories sum to the total parser admissions.

The isolated source is `f683494`; its executable library source equals the
accepted `23fa047` runtime. Nine cases run in five fresh memory-import processes
each, using each case's declared fields and normal policy. All 45 observations
pass `run_asset_profile.validate_observation`, including its existing analytic
geometry and precision assertions. Per-case counts are identical across all five
processes. Output counters are captured immediately after the import endpoint;
post-import observation and owner destruction are excluded. Instrumentation
changes execution; no diagnostic time is used as ordinary latency evidence.

## Corrected counts per import

[The CSV](2026-11-14-transition-counts.csv) contains all fourteen counters.

| Case | Control polls | Parser admissions | Empty | Singleton | Grouped | Action begins | Builder actions | Factories |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| STL1 | 156 | 9 | 4 | 2 | 3 | 53 | 73 | 12 |
| STL1024 | 221 | 14 | 6 | 2 | 6 | 53 | 266 | 12 |
| OBJ1 | 286 | 83 | 36 | 37 | 10 | 58 | 94 | 13 |
| OBJ16384 | 150,454 | 149,835 | 65,923 | 34,753 | 49,159 | 58 | 18,016 | 13 |
| Grid128 | 455,071 | 451,057 | 133,364 | 185,582 | 132,111 | 58 | 234,352 | 15 |
| GLB1 | 897 | 541 | 221 | 312 | 8 | 116 | 259 | 14 |
| GLB32 | 3,918 | 3,207 | 841 | 2,296 | 70 | 1,170 | 973 | 138 |
| PLY1 | 305 | 110 | 61 | 37 | 12 | 45 | 69 | 12 |
| PLY F64 | 305 | 110 | 61 | 37 | 12 | 45 | 72 | 12 |

All cases enter 26 root regions and six progress reports. Service regions are
15/19 for STL1/1024, 30/82/122 for OBJ1/16384/Grid128, 110/181 for GLB1/32 and 31
for both PLY cases. Ordinary reserves are 20/24, 35/87/127, 78/149 and 36/36,
respectively. Empty Vec capacities do not imply heap allocation requests; these
are API entries at the named sites.

## Consequences

The fixed STL session has distributed real construction, control and owner work;
its fixed action begins and factories barely change with payload size. Bounded
floating writes already reduced the larger STL's persistent writer cost. Counts
alone do not price which remaining fixed responsibilities could be removed.

Large OBJ input instead performs hundreds of thousands of parser admissions and
polls. Most are outside the retained builder. The separate CPU evidence already
locates OBJ text/line/token processing, index interpretation and service calls;
those areas deserve format-specific analysis. GLB has its own typed JSON and
per-primitive construction costs. Neither large-format profile is explained by
thread count or by the small STL session envelope.

The empty-poll candidate tested deletion of the empty ledger charge while keeping
control checks. It had no repeatable ordinary gain. V2 makes its scope clearer:
STL1 has only four empty parser admissions, not 147. It does not establish that
all parser accounting, all control calls or their frequency cost nothing.
Rearranging a borrow or deleting one empty charge is not a solution to the broad
first-use executable footprint.

Keep actual budgets, physical lifetime, trusted first causes and real final
control. A future parser batching change must identify the enclosing bounded work
that makes each removed intermediate checkpoint unnecessary. Do not weaken those
obligations based on a count, nor create another counter/proof framework.

V2 diagnostic SHA-256:
`bb64b785ca33dcdc3509df22949b00f097627740b1e4a7257ce762fd69293c74`.
Rust 1.95 release, O3, ThinLTO, one codegen unit, System allocator and unwind are
unchanged. Exact overlay, source inputs, build and all 45 original stdout/stderr
pairs use `target/review/format-depth-execution/current-transition-counts-v2-*`.

## Position-only consumer experiment

A separate one-file consumer candidate replaced the Position-only selection loop
with `PrimitiveRef::positions()`. Assets145/one existing skip, strict assets Clippy
and fmt pass. Two complete fourteen-case memory-extraction comparisons establish
zero repeatable gains and zero repeatable regressions. Both reference and candidate
have six paths above3x in each round. The preceding conversational comparison with
one over3x path was incorrect: that was the earlier import experiment, a different
endpoint. Restore only the owned consumer hunk and verify all610 accepted release
source inputs match. No library, parser or consumer change remains.

Candidate SHA-256 is
`8b06bcb1afe19b4e06177e6fbb83f1646de3fffc0cbd89ca25df2b33c6a49325`.
`position-only-consumer-ordinary-summary.json`, its four raw reports and the paired
CSV retain the experiment. Its collector mistakenly wrote three small aggregate
files under the preceding direct-list prefix; those direct-list aggregates are
recovered from their unchanged original raw reports. The complete direct-list
110-path report was never overwritten. This is a reporting correction, not another
timing run or a performance result.
