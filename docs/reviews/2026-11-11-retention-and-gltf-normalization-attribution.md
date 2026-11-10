# Shared storage and glTF normalization attribution

The accepted runtime's shared storage envelope does not account for most of the remaining tiny
import or changed-preparation cost. In GLB32 normalization, source inventory and actual owner
association together cost more than geometry construction. These are measured boundaries,
not established removable work or ordinary speedups.

## Source and method

Production source remains `abb387816309d4c714e5bccc88c90f075b2ab977`; documentation HEAD was
`a69332924a8772a66a705c585e0a374d8b26c6f0`. An isolated diagnostic wraps the actual
`try_retain_storage_prepared` body and its real factory call. Dynamic endpoint ancestry separates
import retention from preparation retention. It also wraps the complete glTF geometry
normalization call, covering every selected primitive.

Four existing corpus cases each run three discarded fresh children and 20 retained fresh
children, with rotating case order: 92 children, including 80 retained. All pipelines preserve the
existing selected fields, normal policies and actual native-owner cleanup. Only marker clocks/TLS
are prewarmed. The existing collector validates every observation against analytic source facts,
scalar widths and copied-output constraints. All 92 pass. No Cargo, tests or sampler run
concurrently.

The first diagnostic executable SHA-256 is
`65a28554843f74588e124612adb061b65337bddc7b0e5baab18151167f420675`.
Its build binds 1,657 frozen inputs and 506 compiled workspace inputs, verified before and after
the build. Actual nesting subtracts child times per observation; self times below are measured
that way, rather than subtracting independently aggregated medians.

## Shared retention

Values are retained-child median microseconds with IQR in parentheses. Retention/factory columns
aggregate all actual calls in the named endpoint. The outer retention body includes factory work;
the last column excludes it.

| Endpoint | Whole endpoint, us | Calls | Retention inclusive, us | Factory, us | Retention self, us |
| --- | ---: | ---: | ---: | ---: | ---: |
| STL1 import | 235.167 (41.052) | 10 | 27.417 (6.729) | 13.894 (4.020) | 13.250 (2.615) |
| OBJ1 import | 290.667 (65.574) | 10 | 30.521 (10.024) | 16.688 (5.644) | 13.833 (4.378) |
| OBJ1 changed preparation | 150.583 (5.751) | 3 | 20.207 (1.208) | 11.000 (0.615) | 9.271 (1.176) |
| GLB1 import | 479.438 (62.062) | 10 | 33.584 (5.844) | 21.020 (3.478) | 12.751 (2.937) |
| GLB32 import | 873.979 (73.698) | 10 | 54.458 (6.280) | 42.500 (4.197) | 12.812 (2.490) |

Unchanged preparation performs zero storage-retention calls. Its path does not execute the
changed Scene's factory or central validation.

The envelope still includes actual backing/work admission, factory containment, work settlement,
capacity reconciliation and binding of the real shared physical owner. The self-time observation
does not prove these responsibilities redundant. Its scale does not support another shared
executor redesign as the next response to the much larger endpoint gap. Previous rejected
execution-layout candidates remain closed.

## glTF geometry and source ownership

The first capture measures GLB32 geometry normalization at 71.271 us (IQR 4.021), within 251.771 us
(11.303) total normalization. The actual remaining parent self time is 180.500 us (7.574). That
remainder includes other domain construction, selected source inventory and actual owner-source
association; it cannot initially be labelled provenance cost.

A second isolated capture adds children around source inventory and association. GLB1 and GLB32
each use the same three discarded warmups and 20 retained fresh children, with alternating order.
All 46 pipelines pass the existing semantic checks. This separate executable has SHA-256
`6da5a66330d18833e9b9afb8da75d5a5cfb05994680d7ae0d7a36dc2e727f5dd`;
it has its own frozen source/build manifest. Values below belong to that capture.

| Normalization boundary | GLB1 median (IQR), us | GLB32 median (IQR), us |
| --- | ---: | ---: |
| Inclusive normalization | 67.896 (15.907) | 246.001 (7.344) |
| Complete geometry child | 12.479 (3.417) | 70.167 (2.905) |
| Selected source inventory child | 24.959 (2.906) | 59.626 (2.718) |
| Actual owner association child | 9.584 (1.376) | 92.042 (2.396) |
| Remaining parent self | 21.166 (6.979) | 22.667 (5.928) |

GLB32 has 32 primitives sharing four accessors/views and a 102-byte BIN payload. Geometry
construction rereads shared streams into distinct current output owners. Association retains
different relations for primitive, attribute and other canonical owners, even when they reference
the same source declarations. Neither repeated source IDs nor accessor identity alone authorizes
deleting those output relations, changing role-specific checks, or moving pre-I/O failures.

The source phases are now located costs. They still contain multiple algorithms and required
writes. A current-source native sample can help distinguish searches, sorting, duplicate
expansion, locator construction and service admission before selecting one implementation.
Warm native samples cannot replace these fresh-child observations or qualify ordinary latency.

## Native follow-up and bounded candidate

A separate diagnostic executable repeats complete public GLB32 pipelines, with new importers,
requests, Scenes and copied output owners each time. Markers stay inactive before the final
pipeline. The first 100,000-iteration child exceeded its post-sample 45-second timeout and was
killed and reaped; its three-second sample remains diagnostic evidence without a final
observation. A second 10,000-iteration child completed successfully. Its final output passed the
existing analytic expectations; the repeated outputs were not independently serialized and
validated. The second sample has 2,213 stacks in the driver and 354 under normalization.

One source-association call branch contains 104 stacks in `complete_owner`, with 53 and 28 in its
two heapsort positions and 15 in deduplication. Their descendants include `ParseContext::charge`,
execution-state checks and attempted-work admission. These are warm call-stack counts, not
exclusive fresh times or additive percentages. They identify a concrete repeated service path:
source-owner ordinal sorting and deduplication enter host admission for each integer comparison.
The actual owner/source rows must still be written.

This supports one local candidate: admit a source-shaped sorting bound once per owner run and
the deduplication length once before that pass, while retaining the current fallible sorter and
polling at most every 64 comparisons and at phase exits. Comparisons remain real integer work;
only their repeated host service entry is removed. The fixed bound changes the unpublished
micro-work contract and must be documented and tested. No global operation, owner directory,
source locator, decoder, profile relation, comparator profile or publication rule changes.

The entire 92.042 us association stage is only an upper bound on this candidate's opportunity.
The comparison-service subset is unpriced in fresh time; no particular endpoint gain is promised.
A focused behavior check and two ordinary affected comparisons decide retention. A losing
candidate is removed with its exact owned changes. This is distinct from the rejected locator
buffer and executor-layout experiments.

## KTD19 result: candidate withdrawn

The complete candidate changed only source-owner ordinal ordering, its coupled admission tests,
and the glTF work description. Sorting admitted the checked `2 * n * bit_length(n)` bound and
deduplication separately admitted `n - 1`. Extras retained per-comparison admission. The current
fallible algorithms, physical-comparison countdown, exact relations, capacities, final polls and
suffix-truncation order were preserved. Global Operation precedence was not changed.

All 554 glTF nextest tests and strict all-target/all-feature glTF Clippy passed. Independent
complexity/contract review found no production P1/P2; its in-flight transfer-test budget finding
was resolved before the successful full glTF run and frozen ordinary build. The candidate was
not promoted to workspace/archive qualification without a performance result.

Two ordinary 40-lane memory comparisons each cover the three GLB sizes and seven unchanged
control cases, with three fresh warmups and 20 alternating retained Baozi/Assimp pairs per lane.
Each round measured both the frozen accepted binary and candidate; round two reversed their
campaign order. No Cargo, tests or sampler ran concurrently. All retained observations passed
semantics. Ratios divide the engines' own medians, rather than inverting or reusing a paired ratio.

| GLB32 endpoint | Reference R1 / R2, us | Candidate R1 / R2, us | Reference IQR R1 / R2, us | Candidate IQR R1 / R2, us |
| --- | ---: | ---: | ---: | ---: |
| Import | 910.001 / 890.209 | 870.188 / 880.313 | 96.979 / 120.427 | 79.980 / 67.406 |
| Pipeline | 930.292 / 961.896 | 901.688 / 924.854 | 107.344 / 108.584 | 120.375 / 127.459 |

The pipeline medians decrease by 28.604 / 37.042 us, but neither exceeds both endpoint IQRs.
No improvement or regression qualifies in either round. Candidate/Assimp GLB32 pipeline ratios
remain 5.30 / 5.31. Twenty / twenty-one of the 40 candidate lanes exceed 3x; these affected
subsets do not replace the accepted full110 checkpoint.

The experiment is rejected. All three owned paths in main and the isolated copy were checked
against their frozen candidate hashes, then restored to the recorded baseline bytes and checked
again. The proposed work allowances and their test changes are not retained. Source, patch,
binary, tests, review and raw comparisons remain available under `source-run-admission*` in the
existing private and target evidence roots. The candidate binary hash is
`9430fdd0c6b184c28e85a710beb2b583c808f44fd2a03aa2c614030bfccae9fe`;
its manifest binds 1,656 inputs and 505 compiled workspace inputs.

This rejects repeated-service batching as implemented. It does not make source association free
or authorize losing actual owner relations. A later candidate needs a concrete reduction in
repeated physical work, with an explicit replacement owner, rather than another allowance or
code-layout variation. Accepted runtime remains `abb3878`; the goal remains incomplete.

The stage spans and native samples are diagnostic only. Different marker layouts cannot be
compared as ordinary performance variants. Parent and child medians must not be added. The accepted
[full 110-lane checkpoint](2026-11-11-accepted-runtime-checkpoint.md) still has 43 repeated timing
failures, and the goal remains active.

Machine-local source snapshots, build manifests, binaries, raw observations, summaries and
decisions use `target/review/format-depth-execution/retention-stage-attribution*`.
The bounded independent source analyses are
`.git/baozi-review/format-depth-execution/remaining-time-targets-reassessment.md` and
`gltf-normalization-attribution-followup.md` in the same private directory.
The native source, build manifest, executable, both samples and timeout/success receipts use
`retention-native-attribution*`. All nine owned isolated overlays were hash-checked and cleaned;
main runtime source was never changed by these diagnostics.
