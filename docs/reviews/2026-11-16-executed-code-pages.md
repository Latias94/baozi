# Executed source responsibilities behind first-use pages

The [successful Processor Trace captures](2026-11-16-processor-trace-stl.md) establish a larger
first-use main-image footprint for the current Baozi endpoints than for the recorded Assimp
STL Import. This follow-up resolves every main-code fault's recorded program counter against
the actual executable. It needs no new timing campaign, runtime patch or tracing attempt.

The accepted runtime remains `1beb6119`; documentation HEAD at this analysis is `b4de4acc`.
All binary copies retain their recorded SHA-256 values. No ordinary comparison, endpoint,
precision, field policy or budget changes. The parent U1–U9 goal and its three repeated timing
failures remain open.

## Address qualification

Match each trace's main-image UUID with `dwarfdump --uuid` on its retained executable. Parse
the actual Mach-O load address and section bounds, then use Apple's `dyld_info -function_starts`
to delimit function ranges inside `__TEXT,__text`. Demangle those symbols with the installed
LLVM tool. Resolve an interval's location only when its binary UUID matches that image and its
address falls in that code section and a recorded function range. This excludes imports/stubs
from a nearest-symbol guess.

Function-entry intervals do not cover every basic block. Some faults occur on a later page of
an already entered function, so matching only contemporaneous interval locations leaves seven
STL and eight OBJ pages unnamed. Their VM rows contain actual fault stacks. Resolve those frame
addresses against the same UUID, load address, code section and function-start ranges. This
identifies all code-fault pages without treating statically adjacent functions as executed.

For example, the previously unmatched STL pages belong to `select_format`, `ParseContext::charge`,
`submit_scene`, `ExecutionOrdinaryStorage::before_action`, `SceneHead::build`, deformation build
and placement relations. The dependency closures sharing one page with `charge` are not
therefore executed. The single deformation-build function spans 30,744 static bytes and faults
on a continuation page, despite only 558 self-instructions being exported at its interval.
That is a code-range observation, not a claim that this empty-domain call performs 30 KiB of work.

## Results and limits

| Endpoint | Code-fault pages | Other main-image fault pages | Main-code function ranges represented by interval locations | Sum of those static ranges |
| --- | ---: | ---: | ---: | ---: |
| Assimp STL1 memory Import | 3 | 1 string page | 75 | 27,044 bytes |
| Baozi STL1 memory Import | 45 | 2 constant pages | 246 | 469,588 bytes |
| Baozi OBJ1 memory Prepare | 24 | 0 | 98 | 201,588 bytes |

The [72-row code-page export](2026-11-16-executed-code-pages.csv) records each actual fault PC
and its qualified function. All pages are 16 KiB. The function-range sum counts each represented function once. It includes
its unexecuted branches and alignment, excludes inlined source boundaries as separate functions,
and is **not** a count of executed instruction bytes, newly faulted bytes or removable code.
The Page Cache Hit counts belong to these instrumented calls; they do not price ordinary
faults. The complete original timing results remain the performance authority.

The top recorded main-image frame assigns Baozi's code faults as follows. This is a mechanical
source/function category, not an ownership verdict or a cost allocation:

| Recorded frame category | STL1 Import pages | OBJ1 Prepare pages |
| --- | ---: | ---: |
| Import services | 13 | 0 |
| Core construction/read/edit/relations | 14 | 8 |
| Operation services | 3 | 2 |
| Format adapter | 5 | 0 |
| Postprocess | 0 | 7 |
| Factory/catch wrappers | 5 | 3 |
| Drop glue | 3 | 3 |
| Other | 2 | 1 |

This rules out attributing all first use to one central validation traversal. It also prevents
treating every large factory wrapper as an unnecessary catch: several contain inlined typed
writers, actual failure paths and partial-value cleanup. The
[one-guard settlement trial](2026-11-16-factory-settlement.md) has already failed its ordinary
retention rule and is not repeated.

The next bounded design question is whether the final, already-admitted factory leaf needs the
caller’s operation/phase/unit/dimension types. Its actual work counter, control debt and exact
forecast are narrower than the ordinary execution service. Any replacement must keep the
original typed runtime cause with its existing host and preserve source errors, normal-return
completion, caught-unwind refusal and physical lifetime. Ordinary authoring, escaping node
scratch and nested factory preparation are separate actual consumers; this evidence does not
authorize erasing all of them into one service framework. A complete leaf boundary, if feasible,
still needs a linked-code and ordinary-performance test before a gain can be claimed.

Machine-local artifacts under `target/review/format-depth-execution/` use prefix
`processor-trace-pages-20261116`: each engine's actual function starts, three per-endpoint JSON
maps, the combined summary, map log and CSV. The retained trace directory is recorded in
`processor-trace-temporary-20261116-receipt.json`. Original XML and copied executables stay
unchanged. The mapper is a one-use diagnostic projection of observed tool output, not a new
production verifier or release requirement.

The subsequent [exact-leaf implementation](2026-11-16-exact-factory-leaf.md) reduces linked
`__text` by 58,620 bytes but fails its declared two-campaign ordinary retention filter. Its
valid candidate STL capture still records 45 code faults, versus 45 in the accepted capture.
The complete 19-path patch is withdrawn exactly. This narrows the conclusion: removing this
runtime-family dependency reduces whole-image code, but does not establish a smaller executed
endpoint footprint or a stable ordinary gain. Do not promote a wider erasure from the static
range sum alone.

## Code observed before the endpoint

Reuse the three accepted captures to qualify main-image interval locations and VM code-fault
pages before and inside each original endpoint. Count the union of those observed pages;
do not move the clock or warm up the endpoint. This distinguishes a small number of new
faults from a small executed footprint.

| Endpoint | Pages observed before the call | Pages observed inside the call | Inside pages also observed before | Inside pages not observed before |
| --- | ---: | ---: | ---: | ---: |
| Assimp STL1 Import | 23 | 13 | 10 | 3 |
| Baozi STL1 Import | 39 | 65 | 20 | 45 |
| Baozi OBJ1 Prepare | 106 | 32 | 8 | 24 |

Assimp's three interval code faults do not mean the import uses only three code pages: ten
of its thirteen observed interval pages have already appeared in pre-call work. Baozi's
recorded per-call footprint is still larger. These observations come from interval entry
locations and VM faults, not a complete basic-block coverage export. A page absent from the
pre-call observations is not proof that it was never executed or resident. The equality
between the last column and fault counts in these captures is not a general identity.

The machine-local `native-preendpoint-page-overlap-20261116.json` retains all page sets and
counts. No new trace, ordinary sample, prewarming, code change or inferred fault-cost
subtraction is introduced. The withdrawn exact-leaf candidate's subsequent OBJ capture has
23 code faults and one constant fault, versus the accepted capture's 24 code faults; its
[follow-up](2026-11-16-exact-factory-leaf.md#native-footprint-follow-up) does not establish a
stable ordinary gain or change the withdrawal decision.
