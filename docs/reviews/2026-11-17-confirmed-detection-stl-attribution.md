# Current STL execution after confirmed format detection

One original STL1 memory Import capture of qualified runtime `4491346b` executes
**86,746 instructions**, versus **86,220** for pinned Assimp 6.0.6, a ratio of
**1.0061**. Baozi still faults **37 distinct main-executable code pages**, versus
**three** for Assimp. Both endpoints run on performance cores. This locates the
remaining first-use execution footprint on current source; it establishes no
ordinary latency improvement or removable time budget.

The [current complete qualification](2026-11-17-confirmed-detection-qualification.md)
remains the timing authority. Its two STL1 memory Import medians are
**64.5005 / 61.1875 us** for Baozi and **15.5205 / 15.3335 us** for Assimp,
ratios **4.1558 / 3.9904**. The parent goal remains active and unmet.

## Identity and successful recording

Use the preserved normal Rust 1.95.0 executable, SHA-256
`0041225c40aa39b9f3408a5943a11aeb5830d9ca65ec47b797d81bdf050a7876`,
5,409,024 bytes. Runtime source is `4491346be9d4f9e0c01a253a03aab710bf8697c6`;
documentation HEAD at entry is `b529353fc3f17037e6f5d43aa0917300e3a7c4d2`.
Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`, probe
`f56e9b791d2a16121d221c1d75e7df7a2f0d3bc895afa65f5fd7166eda180d71`.
All **1,068 distinct current ordinary/qualification inputs** still match their
frozen hashes. Both original probes and their private copies match their build
identities.

The host Processor Trace setting is enabled and usable. Reuse the established
bounded recorder with one own-worker launch per engine, a five-second recording
limit, original corpus bytes, fields, normal policy, memory Import, billion-unit
work allowance and endpoint clocks. All agents, toolchain jobs and other
collectors have ended before recording. No source instrumentation, signing,
prewarming, affinity or compiler treatment is introduced. The previously stalled
OBJ Prepare recording route is not retried.

Both recorders exit zero, in 7.159 and 5.114 seconds. Both targets exit normally
with status zero, and the original complete observation/precision oracles pass.
Actual TOC, instruction intervals, VM and gap exports succeed. Endpoint
membership uses the UUID-qualified own location or an actual ancestor frame
inside the verified function-start range. Each interval's self columns are
summed once. Neither endpoint has a trace gap.

## Actual instructions and code faults

| One diagnostic Import | Baozi | Assimp |
| --- | ---: | ---: |
| Total instructions | 86,746 | 86,220 |
| Exported cycles | 99,687 | 52,823 |
| Main-executable instructions, including stubs | 54,654 | 12,905 |
| Instructions mapped to main `__TEXT,__text` | 53,898 | 11,705 |
| Instructions outside the main executable | 32,092 | 73,315 |
| Distinct main code fault pages | 37 | 3 |
| Other main-image fault pages | 2 const | 1 cstring |
| Endpoint trace gaps | 0 | 0 |

Every listed main code fault is a Page Cache Hit at a distinct aligned
16,384-byte address intersecting the actual `__TEXT,__text` section. The
[40-row code-page export](2026-11-17-confirmed-detection-code-pages.csv) requires
an actual VM backtrace PC inside each faulted page. Image UUID/load address and
Apple function starts identify its containing function. All forty pages have
such a PC. A containing function can include inlined code; this is a callsite
attribution, not exclusive source-module ownership or a per-page cost.

| Containing function's source family | Baozi code fault pages |
| --- | ---: |
| Import | 12 |
| Core | 11 |
| Operation | 8 |
| STL | 2 |
| Other Rust helpers/destructors | 4 |

Selected verified Baozi instruction ranges:

| Function | Self instructions | Inclusive instructions |
| --- | ---: | ---: |
| Import session body | 2,498 | 81,997 |
| Import operation plan | 2,138 | 4,111 |
| Core materialization | 2,050 | 44,123 |
| Operation execution poll, one instance | 1,776 | 1,776 |
| Geometry retain preparation closure | 1,460 | 11,191 |
| Operation reservation resize, one instance | 1,456 | 2,607 |
| Import scene tail completion | 1,201 | 14,597 |
| Profile retention | 1,170 | 6,616 |
| Format selection | 344 | 5,558 |
| Geometry destination relation pass | 145 | 327 |

Inclusive subtrees overlap and must not be added. Total instructions include
both application and external runtime work. The engines execute different mixes
of that work; near-equal totals do not establish equal instruction costs or
general language performance. Instrumented cycles and elapsed intervals are not
ordinary medians. The historical `971c3f05` capture's 97,111 instructions and 41
code faults belong to another executable and call. Their differences from this
capture do not isolate one accepted optimization's benefit.

## Scheduling and design implications

Exports of these same two recordings' actual thread-state, CPU-state and
context-switch tables independently cover both complete endpoint intervals.
Baozi runs throughout its 397,959 ns interval on **CPU 13 (P Core), Default
priority 31**, with no context-switch event inside. Assimp runs on **CPU 4
(P Core), Default priority 31**, with 59,167 ns Running and an actual 500 ns
interrupt. Preserve that interruption; there is no replacement recording.
This excludes an efficiency-core assignment or Baozi descheduling as the
explanation for these two diagnostic calls. It does not establish ordinary
campaign scheduling equivalence, identical clock frequency or a multicore gain.

The current evidence does not support explaining the ordinary fourfold STL
difference as fourfold computational work, a Rust/C++ language penalty, or a
missing asynchronous route. The broad first-use code footprint remains an
observed distinction. Earlier controlled first-use experiments support pursuing
that distinction, but do not price deletions on this current executable.

A bounded source follow-up finds one repeated geometry obligation:
`GeometryConstruction::build` already validates mesh-instance node ownership
when writing the destination, while `GeometryStorage::validate_relations` checks
that owner again. The latter also owns the still-necessary material and
logical-mesh target checks. Moving those unique checks to their private write
sites could close that entire geometry pass; removing the pass alone would
lose validation. This capture observes only 327 instructions in that pass's
inclusive subtree and supplies no ordinary-time price for such a change.
It does not select that small cleanup as the principal performance repair.
The broader seven-domain relation review has not completed; no zero-finding
verdict is inferred from the interrupted sidecar.

No new production candidate is implemented here. Current complete timing, RSS,
tests and actual-package qualification remain attached to the unchanged runtime.
Machine-local `confirmed-detection-stl-native-20261117-*` retains launch receipts,
actual worker observations, schemas, UUID-qualified attribution, scheduling and
source verification. All recordings and analysis jobs have ended. No push, PR or
package publication occurs.
