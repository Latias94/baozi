# Current STL execution after factory and closed-writer cleanup

One original STL1 memory Import capture of fully qualified runtime `971c3f05`
executes **97,111 instructions**, versus **85,477** for pinned Assimp 6.0.6,
about **1.136x**. Recorded main-executable code faults cover **41 distinct
pages versus three**. The ordinary complete campaign still measures
**68.7915/74.2500 microseconds versus 15.5625/15.8955** in its two rounds.
The diagnostic instruction ratio does not explain that elapsed difference
by instruction count alone.

This follows the [current complete qualification](2026-11-17-inline-factory-qualification.md)
and the neutral [closed-writer paired comparison](2026-11-17-closed-factory-writers.md).
It records current executed paths after all three accepted cleanup units.
It establishes no new ordinary latency gain or removable time budget.

## Original endpoint and identities

Use the preserved normal Rust 1.95.0 executable, SHA-256
`5221bb0350f666325876ca6f0113cc73cc1d9f89518adf132a34bf5880fe57cd`.
Assimp stays at `a79ff6bbce54d3e01186a918dc6374ed55317426`, probe
`f56e9b791d2a16121d221c1d75e7df7a2f0d3bc895afa65f5fd7166eda180d71`.
Copy the exact probe and original corpus bytes to one private temporary
artifact directory. Keep the same fields, normal policy, memory Import,
precision oracle, billion-unit allowance and endpoint clock.

Reuse the existing successful Processor Trace method: one own-worker launch
per engine, five-second recording limit, bounded finalization, actual
TOC/interval/VM/gap exports and verified function starts. The only helper
changes are artifact namespace, actual current manifest, runtime label and
question. Every agent, toolchain and ordinary collector has ended before
recording. Both recorders and workers exit zero; the original model/precision
oracles pass, target exits are verified and neither endpoint has trace gaps.
There is no source instrumentation, signing, prewarming, affinity or compiler
treatment. The stalled OBJ Prepare recording route is not retried.

Membership is the own location or an actual ancestor frame within the
UUID-qualified endpoint function range. Sum each interval's self columns
once. Mapped text ownership uses actual function-start ranges; inclusive
subtrees overlap.

## What executes and faults

| One original diagnostic Import | Current Baozi | Assimp |
| --- | ---: | ---: |
| Total instructions | 97,111 | 85,477 |
| Exported cycles | 107,819 | 52,735 |
| Instructions in main executable, including stubs | 62,069 | 12,850 |
| Instructions mapped to main `__TEXT,__text` | 61,250 | 11,650 |
| Instructions outside main executable | 35,042 | 72,627 |
| Distinct main code fault pages | 41 | 3 |
| Endpoint trace gaps | 0 | 0 |

Each reported code fault is a Page Cache Hit at an aligned, distinct
16,384-byte address intersecting the actual main `__text` section.
Baozi also faults three main constant pages; Assimp faults one main cstring
page. The different external-image instruction totals remain part of the
whole endpoint and cannot be omitted by comparing only application images.

Intersecting and merging the already exported VM event intervals gives
345,623 ns of main-code-fault coverage within Baozi's 421,001 ns trace
interval, about 82.1%. Its complete observed VM-event union covers
376,083 ns, about 89.3%. Assimp's corresponding values are 36,084 ns
(55.2%) and 49,085 ns (75.0%) within 65,417 ns. Overlapping intervals
are merged rather than added. The complements are not asserted to equal
CPU execution time, and instrumentation can affect the events themselves.
This describes the recorded timeline; it is not ordinary fault latency,
a source-stage price or the savings from removing a code page.

The exported cycle ratio is about 2.045x in these instrumented calls. Neither
it nor fault-event durations are an ordinary elapsed-cost estimate.

A subsequent export of the same traces' actual thread-state, CPU-state and
context-switch tables checks exact target PIDs against the verified endpoint
intervals. Both calls stay on **CPU 10 (P Core), Default priority 31**.
Baozi has **584 ns Interrupted** within its 421,001 ns trace interval,
about 0.139%; Assimp is Running throughout its 65,417 ns interval. The two
table views independently cover both complete intervals. Keep the actual
Interrupted/Running events: an initial parser expectation of fully Running
was rejected by this data, and no replacement recording was made.

This rules out P/E-core placement as the explanation for these two native
calls. Their scheduling, cache state or instruction cost are not established
for the ordinary campaign. Zero decoder gaps and a recorded interrupt are
compatible observations. Earlier CPU9/P-core and zero-switch findings remain
tied to their earlier captures.

Selected actual Baozi function ranges:

| Executed function | Self instructions | Inclusive instructions |
| --- | ---: | ---: |
| Operation execution poll | 3,072 | 3,072 |
| Import session body | 2,614 | 91,595 |
| Core materialization | 2,256 | 46,328 |
| Import operation construction | 2,138 | 4,779 |
| Operation reservation resize | 1,456 | 2,607 |
| Geometry retain preparation closure | 1,451 | 11,148 |
| Import scene tail completion | 1,245 | 15,360 |
| Profile retain | 1,170 | 6,583 |

Do not add the nested inclusive columns or treat a function's whole subtree
as a deletable wrapper. The observed 1,296 `from_utf8` self instructions are
an aggregate within the endpoint, not a current FormatId-only attribution.
Source inspection confirms that `FormatId::as_str` reconstructs text from
its validated ASCII array; a bounded consumer review must account for its
const/runtime identities and actual storage obligations before selecting a
representation change. These counts alone do not select it as the main gap.

A bounded review of the direct identity consumers finds no complete
representation change under the existing construction/admission boundary.
Dynamic IDs remain owning and registry-independent, and late error-owner
inspection has no storage-admission argument. Ordinary owned text would
introduce allocating clones; sharing avoids clone allocation but leaves
fresh dynamic construction unresolved. Scene profile text already has its
own admitted String pool and is not a collection of cloned FormatIds.
Retain the current representation rather than introduce an additional
allocation protocol for this unpriced, small part of the observed work.
No production change or timing experiment follows from that review.

The historical `89ff7ea9` capture had 99,212 instructions and 42 code-fault
pages. The current 97,111/41 observations are from another executable and
capture after the combined source changes. They do not isolate the benefit
of one deleted field or turn the 99,216-byte whole-file reduction into a
first-use latency saving. The ordinary paired result remains neutral.

Machine-local `closed-factory-stl-native-20261117-*` retains launch receipts,
actual worker oracles, observed schemas, UUID/function data, qualified self
counts and fault addresses. Recordings have terminated; production source
and complete-qualification inputs remain unchanged. The remaining first-use
path and source responsibilities require further attribution. The parent
goal remains active with its original timing failures.
