# Price the current normal-output initialization before changing its interface

Current small OBJ preparation does not spend its outstanding tens of microseconds initializing
normal rows. A bounded current-source diagnostic measures that complete initialization/action
loop at approximately 0.042 us. A separate 1,024-face nonindexed GLB initializes 3,072 rows and
spends 4.625 / 4.7295 us in that interval. These different shapes do not support one common
zero-initialization explanation or a broad output-owner rewrite.

No production change is retained. The active goal and its remaining small-model timing gaps
are unchanged.

## Actual boundary and method

The source is committed `b9c929b`. In the established isolated ordinary source copy, only
`NormalValues::new` receives diagnostic clocks. The total interval starts before its actual
`ScratchVec::new` reservation/allocation; the nested initialization interval starts immediately
after allocation and ends after the existing bounded zero-row pushes. Both F32/F64 branches
retain their original bodies, actions and control. One stderr record follows both stopped
intervals. There are no per-row clocks, uninitialized values, unsafe storage operations or
omitted source/output checks.

The nested interval includes the real action machinery and zero stores, not just a memset.
The total also includes reservation, capacity admission and allocation. Neither is an exact
removable-time estimate. The added clocks change code generation and layout; stderr formatting
is outside both intervals but remains inside the enclosing diagnostic Prepare clock. That
outer clock therefore cannot replace ordinary timings or price the uncovered remainder.
Values near 0.042 us are close to the platform clock resolution and must not be treated as
precise arithmetic prices.

The four cases use complete fresh memory Import/Prepare calls and the maintained analytical
and precision validator. Two rounds reverse case order. Each excludes three fresh children
and retains twenty, completing **184 children and 184 full analytical/precision checks**.
Every call creates a new import, Scene and operation. Each successful child emits exactly one
normal-output initialization record with the expected actual row count and F32 width.
The GLB is the existing independent-normal supplemental corpus; it does not replace any of
the original fourteen cases. No builds, tests, agents or other samplers overlap collection.

Rust 1.95 O3/ThinLTO/one-codegen-unit/System/unwind and original consumer endpoints remain.
Diagnostic executable SHA-256 is
`3ce159a5565dcd6df9fdb5f1f58311e2d635d15716481df1e48e315bc28992b4`.
The exact private overlay and manifest are retained; all original isolated source inputs are
restored afterward and committed main stays unchanged.

## Results and decision

Times are microsecond medians, round one / round two:

| Complete workflow | Actual output rows | Initialization/actions | Total output creation |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 3 | 0.0420 / 0.0420 | 0.9580 / 0.8750 |
| OBJ1024 Prepare | 3 | 0.0410 / 0.0415 | 0.2500 / 0.2500 |
| OBJ16384 Prepare | 3 | 0.0420 / 0.0420 | 0.3335 / 0.2920 |
| Nonindexed GLB1024 Prepare | 3,072 | 4.6250 / 4.7295 | 5.6040 / 5.7080 |

OBJ1 initialization IQRs are 0.0410 / 0 us, and total-creation IQRs are 0.1250 / 0.1870 us.
The nonindexed GLB's initialization IQRs are 0.32325 / 0.22975 us; total-creation IQRs are
0.4265 / 0.18775 us. The [24-row export](2026-11-15-normal-output-initialization.csv) retains
all interval and outer-diagnostic summaries with IQRs. Outer Prepare medians include logging
and are deliberately not used as source-treatment performance results.

The repeated OBJ workloads have many faces but only three source vertices. The already shipped
uniform indexed algorithm creates vertex-domain output, so it initializes three rows, rather
than an expanded Corner array. Reopening its old expanded representation would undo that repair.
For the larger nonindexed output, safe sequential append could potentially avoid an initial
write pass; this observation bounds the current interval rather than qualifying such a change.
The random-access grouped route still needs its own initialized output, and the exact-output,
control, failure and safe-storage contract would need to be designed before implementation.
No output-interface rewrite is selected as a repair of the small OBJ gap.

## Correct the stale candidate record

A local continuity entry incorrectly still marked the earlier grouped output treatment as
pending. Current `Output::publish_rows` already converts and validates once per bounded group,
and its literal width/first-write test already exists. The adopted treatment and original
ordinary results are in [the 2026-11-13 report](2026-11-13-normal-group-output.md), commit
`d62cba0`. It is not a new candidate.

A mistaken rename-only trial was compiled and passed the 355 Postprocess tests before its
complete diff and historical artifacts exposed the duplication. The three owned source files
were restored byte-for-byte to `b9c929b`; no benchmark child was launched for that trial and
no speedup or new implementation is claimed. A reused historical artifact prefix overwrote
the old standalone binary and some build metadata. The unchanged original report copies
recover the original manifest; committed source association recovers explicit derived input
metadata. The old binary is unavailable and its wrong replacement is removed from the
historical path after preserving it separately. Original raw timing reports and tracked
exports are unchanged. The incident record distinguishes original evidence from recovered
derivatives; no historical result is relabeled as current-source evidence.

A separate source audit also closes the repeated singleton-action proposal: the ordinary
one-frame/replenishment treatment already shipped, and the later arity-only trial was rejected.
Its live-policy, unfinished-action and physical-prefix obligations remain real on the current
interface. Repeating those treatments supplies no new candidate. A second bounded initialization
reader was stopped without a report; no conclusion or verification is attributed to it.

Machine-local `normal-values-initialization-20261115/` retains the new unique-prefix source,
build manifest, 184 complete responses and checked summaries. The stale-state incident is in
`normal-output-stale-state-20261115/incident.json`; the singleton source memo is
`.git/baozi-review/format-depth-execution/streamed-action-row-necessity.md`.
The last full ordinary/RSS/package checkpoint remains `1348c17`; this diagnostic adds no
runtime requalification, performance improvement or completion claim.
