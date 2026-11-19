# Locate ASCII STL parsing cost before changing the shared contract

The completed dense-field handoff lowers real ASCII STL Import storage but
does not establish a latency improvement. On production `6a9ba55f`, the separate
16,384-facet ASCII memory Import remains about 9.1 ms against Assimp 6.0.6 at
2.3 ms. This follow-up locates its current CPU cost and tests one representation
change. The experiment has no stable ordinary elapsed benefit and is withdrawn.
Production remains `6a9ba55f`; the original timing goal remains active.

## Current native observation

The existing public `ImportPlan::read_bytes`/drop loop is built against all 603
current ordinary source inputs with Rust 1.95.0, O3, ThinLTO, one codegen unit,
System allocation, unwind and line tables. The library has no instrumentation.
Input and plan are reused. Two serial seven-second children are sampled for
five seconds at 1 ms after setup; all analysis agents are closed, and no build,
test or other collector competes. They complete 799 and 834 imports, with equal
complete Scene snapshot digests before and after each loop.

The diagnostic binary is SHA-256
`5e090f56deb7ee764899aa148f13209bc45f4936ea8c838553d7c7f2f73449e5`,
4,848,184 bytes. This warm CPU observation is not the original first-call
elapsed workload. Every exclusive sample leaf, including entries below the
native summary cutoff, is retained and sums to its root: 3,629/3,830 samples.

| Visible exclusive leaf group | Round 1 samples / share | Round 2 samples / share |
| --- | ---: | ---: |
| `ParseContext::charge_batch` specialization | 822 / 22.651% | 903 / 23.577% |
| ASCII `push_token` | 503 / 13.861% | 493 / 12.872% |
| `TextInputLines::next` and `admit_through` | 483 / 13.309% | 515 / 13.446% |
| `conform_text_input` | 393 / 10.829% | 419 / 10.940% |
| Standard `dec2flt` functions | 283 / 7.798% | 305 / 7.963% |
| Inlined work attributed to `read_stl` | 678 / 18.683% | 697 / 18.198% |

The table does not partition every remaining leaf. Core ancestry contains
33/31 samples, 0.909%/0.809%; inlining prevents treating that as a complete
measurement of all construction work. Likewise, the `read_stl` bucket is not
wholly assigned to a source loop. Service leaves reached through visible
`push_token` ancestry account for another 525/609 samples, overlapping the
table's admission group. Neither a function name nor its sample share proves
all of that cost removable.

For each conventional facet, current STL produces seven physical lines and
21 words. Source calls comprise seven record/line-byte batches, 21
token/token-byte batches, one facet batch and two capacity-fit reserve polls,
excluding shared text-window work, solid boundaries and growth. The token
vector retains capacity between lines; it does not allocate a new vector per
word. Its capacity-fit push checks session/terminal state without polling.
The sampled functions include common admission and STL's chosen call cadence.

## What the mature reference actually does

The reference is Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, read with `git show` rather than
the independently advancing checkout. Its
[ASCII loader](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/STL/STLLoader.cpp#L227-L399)
uses a character cursor, fixed keyword comparisons and twelve
`fast_atoreal_move` conversions per facet. It skips `outer`, `loop`, `endloop`
and `endfacet` as generic identifiers. It does not pair the complete grammar,
match opening/closing names or reject nonfinite numbers at this point.

Assimp also copies its temporary position/normal vectors into final arrays,
duplicates each authored facet normal three times, allocates three indices
separately for every face, and performs the public import's face-type
preprocessing even with zero postprocess flags. These are actual source duties,
not measured cost rankings. Its faster result does not demonstrate that Rust,
missing threads or buffer copying explains Baozi's remaining difference.
The useful reference is its direct representation and placement of parsing
work; omitted checks do not establish an additional numerical guarantee.

## Complete but unsuccessful token representation experiment

One STL implementation file replaces the allocated span directory with five
inline grammar spans, exact total word count and the original name tail.
The longest ordinary production is `facet normal x y z`. Every later word is
still scanned and admitted, preserving arbitrary-length names, internal
whitespace, malformed suffixes, per-word byte limits, cumulative token limits,
columns, the 4 KiB scan checks and lexing-before-grammar rejection order.
Standard F32 conversion, finite checks and geometry ownership are unchanged.

The full STL suite passes 84 tests, including the actual facet-cancellation
prefix, exact/one-short limits and source/precision behavior. Existing name
tests gain tails beyond five words, and a focused malformed-row test checks
arity before numeric conversion. Strict all-target/all-feature STL Clippy and
workspace formatting pass. The initial formatting check finds only one tuple
layout difference; package formatting corrects it before the checks above.
A bounded static review of all three changed files reports no actionable
correctness issue. It does not claim allocation-prefix equivalence or runtime
acceptance of shared helpers.

The ordinary reference is the existing qualified `44b29fc3` executable,
5,400,256 bytes. The candidate is
`9c2e1fd98f5257ba336472a6d12173d5c36dbc28e4857d4af8d5c6c3601a2e0e`,
5,383,840 bytes. Both use the same absolute isolated build-source location,
compiler, settings, caller, fields and clocks. A smaller file is not itself a
speed improvement. The separately declared original ASCII inputs remain
unchanged; neither replaces a case in the original14/110 suite.

Reference then candidate, followed by candidate then reference, retain twenty
fresh-process samples per endpoint after three excluded warmups. All 368
engine/variant/case observations pass the original model/precision oracle.
The [paired export](2026-11-19-ascii-stl-token-paired.csv) retains every median,
IQR and corresponding Assimp measurement.

| Memory Import | Reference R1 / R2, us | Candidate R1 / R2, us | Candidate-round Assimp R1 / R2, us |
| --- | ---: | ---: | ---: |
| ASCII1,024 | 656.3120 / 657.6670 | 652.4380 / 643.9995 | 167.4375 / 168.0620 |
| ASCII16,384 | 8818.8125 / 9062.0835 | 9031.3125 / 9078.3125 | 2229.0210 / 2303.4585 |

There are zero stable gains and zero stable regressions: no endpoint's median
change exceeds both endpoint IQRs in both rounds. This disproves treating the
sampled token helper share as the price of its temporary vector alone. The
candidate is not retained as a performance repair.

Its full three-file patch and exact candidate sources are saved. The current
bytes match the reviewed/tested experiment before only that patch is reversed;
all three files then match their original HEAD bytes. All 603 ordinary source
inputs again match the accepted runtime. User-owned review drafts remain untouched.
No new full workspace, package, complete110 or RSS qualification is claimed for
the rejected candidate. The
[accepted handoff report](2026-11-19-owned-dense-geometry-authoring.md) retains
the current complete result.

## Decision and remaining question

The next responsibility question is whether independently adjustable lexical
token/record quotas and per-token byte-work admissions provide a distinct
protection beyond real input, storage and bounded parser-work limits. Keep
per-token/line length predicates separate: they can protect actual allocations
and noninterruptible numeric parsing. Deleting two counter rows alone would
leave per-word control/admission work intact. A complete replacement needs
current producer coverage, intended public capability changes and one clear
work definition; the sample does not authorize a blind accounting bypass.
No such retirement is selected or implemented by this report.

Machine-local exact build/sample/leaf receipts use
`ascii-stl-current-cpu-20261119`; the rejected source, patch, verification,
paired observations and decision use `ascii-stl-inline-tokens-20261119` under
`target/review/format-depth-execution`. Source-only Baozi/Assimp obligation
reports and the bounded correctness review are under
`.git/baozi-review/format-depth-execution`. They retain the complete source
inventories and distinguish static facts from measured CPU and ordinary time.
