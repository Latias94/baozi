# Resolve accounting keys through their original domain

KTD55 is retained as `f3bc310`. It replaces catalog-bearing runtime keys with a private domain brand and
nonzero local ID. The original domain now resolves stable semantics. Two ordinary same-path
comparisons establish five repeated OBJ gains and no repeated regression beyond both endpoint
IQRs. Integrated behavior, actual package artifacts and all five prescribed RSS cases pass.
The final two complete timing rounds still have the same 41 repeated breaches of the 3x target.

## Interface and ownership

`StorePhaseKey` and `StoreDimensionKey` shrink from 40 to 16 bytes. Their autonomous
`semantic_id()` accessors and semantic-only hashing/debug promises are removed. Hash and order
identify runtime keys. The full `StorePhaseSemanticId`, `StoreDimensionSemanticId`, catalog,
namespace, revision and canonical byte encodings remain unchanged.

`StoreKeyDomain::resolve_phase` and `resolve_dimension` check the original runtime brand before
reconstructing a full semantic ID. A foreign key cannot acquire the receiver's catalog. Domain
resolution and ledger membership remain different checks: an admitted same-domain key can be
resolved even when it is absent from the frozen ledger; ledger queries still return Unknown.
Admission still checks the complete catalog, including revision.

Plans, retained ledger evidence and finite facts expose their original domain. Copied terminal
headers and dimension/phase snapshots retain complete stable semantic IDs, so they remain
usable after their producer ends. A completed phase from the wrong domain fails the existing
internal invariant rather than silently becoming an absent completion. A bare runtime key
does not retain independent semantic meaning after the final original domain owner ends.

Postprocess resource evidence projects its eleven existing counters, then consumes finite
facts and moves their actual domain into the resulting evidence. Preparation-only prefixes
carry no domain. `resolve_dimension` lets callers interpret a typed runtime error through its
own evidence after the invocation and source have ended. Counter equality is unchanged. This
uses no clone, allocation, registry, intern table, pointer key, boxed error or compatibility
facade. The five production files implement the replacement; twelve more files migrate or
strengthen existing tests.

Original failure ownership, typed error/source chains, physical release, foreign-key errors,
budget/cancellation boundaries, real Validate/DraftBuilt and provisional Requested precedence
remain authoritative. No operation-wide priority rule changes.

## Linked footprint

The exact ordinary release worker uses Rust 1.95, O3, ThinLTO, one codegen unit, System and
unwind behavior, matching the accepted `ec1ab0e` reference. Both workers are built from the same
absolute isolated source path. All 1,666 frozen inputs are checked; the final test-only lexical
scope fixes leave the production binary byte-identical to the initial static candidate.

| Linked instruction metric | Reference bytes | Candidate bytes |
| --- | ---: | ---: |
| Complete `__text` | 5,607,052 | 5,173,300 |
| Bootstrap plus Import finish and entry | 102,288 | 94,804 |
| Consumer prepare plus canonical prepare | 50,268 | 42,548 |
| Former standalone key comparison | 236 | Absent |

Total instructions shrink by 433,752 bytes. The individual `run_import_session` body grows by
1,268 bytes; that cost is included in the aggregate. The resource evidence's retained domain
and actual facts transfer are also included. Layout and linked size alone establish no stack,
memory or elapsed-time benefit.

## Ordinary comparison

Each round covers all 55 memory-input endpoints in the existing 14-case corpus, using three
discarded warmups and 20 alternating Baozi/Assimp pairs per lane in fresh child processes.
Round two reverses reference/candidate campaign order. Every retained child passes existing
semantic, precision and copied-output checks. No Cargo, tests, sampling or second measurement
runs concurrently. Assimp remains 6.0.6 at the recorded pin.

All five repeated gains are below. Values are median microseconds (IQR). A repeated gain or
regression must have the same direction in both rounds and exceed both endpoint IQRs in each.

| Case / stage | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ16,384 / import | 4514.312 (109.698) | 4120.230 (122.928) | 4558.458 (112.772) | 4190.042 (138.093) |
| OBJ16,384 / pipeline | 6427.501 (137.500) | 5924.895 (111.219) | 6498.270 (160.896) | 6008.729 (118.448) |
| grid32 / pipeline | 1702.771 (75.187) | 1617.854 (80.896) | 1735.958 (80.115) | 1631.021 (97.854) |
| grid128 / import | 20944.792 (340.281) | 19905.291 (383.604) | 21012.375 (237.636) | 19793.750 (469.729) |
| grid128 / pipeline | 21983.812 (196.251) | 20795.000 (348.260) | 21990.584 (194.135) | 20731.354 (292.678) |

No lane has a repeated regression beyond both IQRs. Other directional median changes are not
promoted to qualified gains. The candidate still exceeds 3x in 25 and 24 memory endpoints,
respectively. The [complete A/B export](2026-11-11-domain-local-key-ordinary-lanes.csv) preserves
every lane, including first-round grid32 import's wide candidate IQR and direction reversal.
This 55-lane experiment does not replace the required final two 110-lane rounds or whole-child
RSS observations.

## Integrated behavior and artifacts

The isolated four-package all-feature qualification passes 2,566 tests with six existing skips.
After two test-only Clippy findings, explicit lexical scopes end the actual facts/resource owners
before copied semantic assertions; neither lint allows nor removed assertions hide those findings.
The two final owner-lifetime tests pass and the resulting production binary remains byte-identical.
Strict all-target/all-feature lint and format pass. The independent contract review reports zero
P1/P2 findings, including foreign/unknown distinctions, original authority movement, copied
snapshot lifetime, terminal completed-phase invariants and the unchanged error-priority rule.

After exact integration, workspace nextest passes 3,680 tests with six existing skips and all 78
doctests pass. Asset-consumer nextest passes 142 with one existing skip; scene-consumer nextest
passes nine with `BAOZI_EXPECT_FORMATS=obj,stl,ply,gltf`. Strict workspace and both consumer
all-target/all-feature Clippy and all three format checks pass. No validation failure requires a
runtime change.

The offline package rehearsal creates ten new `.crate` archives and passes all twelve consumer
configurations plus eight independent third-party-format tests. Every one of the seventeen changed
source paths extracted from those actual archives matches the frozen candidate hash. The package
receipt names all archive digests and the retained staging directory. Old package archives are
not reused as qualification for this runtime.

## Complete timing and memory checkpoint

Both final 14-case/110-lane rounds pass every semantic, precision and copied-output check.
Each has 41 Baozi/Assimp median ratios above 3x: eight import, eighteen prepare, ten extract
and five pipeline identities. The repeated identities are the same as the accepted `ec1ab0e`
checkpoint. The [complete export](2026-11-11-domain-local-key-complete-lanes.csv) retains both
engines' medians and IQRs for every endpoint. The five targeted gains therefore qualify this
replacement without closing U9 or the active goal.

The same-round positive difference `Baozi median - 3 * Assimp median` indicates the scale of the
remaining target, not a removable-work price:

| Remaining memory endpoint | Required reduction R1, us | Required reduction R2, us |
| --- | ---: | ---: |
| GLB32 import | 320.728 | 303.666 |
| GLB32 pipeline | 288.040 | 293.979 |
| STL1 import | 169.562 | 187.625 |
| OBJ1 prepare | 120.710 | 119.668 |

Import and pipeline overlap, so their required reductions must not be added. This gap scale does
not turn required validation or ownership into removable overhead. Subsequent locating reports
and rejected contrasts retain their own source identities rather than replacing this checkpoint.

Separate Darwin `/usr/bin/time -l` whole-child RSS observations use three retained pairs for
each prescribed memory/pipeline case. They are ineligible for timing. All semantics and all
five absolute memory gates pass:

| Case | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16,384 | 18,251,776 | 26,836,992 | 0.680 |
| grid128 | 30,785,536 | 38,027,264 | 0.810 |
| GLB32 | 6,340,608 | 2,932,736 | 2.162 |
| F64-neighbor PLY | 4,833,280 | 4,407,296 | 1.097 |
| STL1024 | 5,144,576 | 2,752,512 | 1.869 |

A contemporaneous five-case capture of the original frozen reference gives candidate-minus-
reference medians of -409,600 / +770,048 / -344,064 / -245,760 / -212,992 bytes in that order.
Grid128's increase is below both its 1,196,032-byte reference IQR and 950,272-byte candidate
IQR. No increase exceeds both endpoint IQRs. These three-pair observations support no blanket
memory-improvement claim and do not identify the cause or persistence of every peak-RSS byte.
They show no additional beyond-dispersion increase requiring another native attribution capture.

## Evidence custody

Reference binary SHA-256 is
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`;
candidate is `f050d39aae036ebd473afe1ba4c75e7a6f1f371995ae7714042c4194555686e8`.
Final 17-file patch SHA-256 is
`3f8372f73faef4f532773f79570f7f16b3df398cc1b2c06159126316e8914888`.
Saved originals, exact patches, source/build manifests, static inventory, focused checks and
ordinary raw observations remain under `target/review/format-depth-execution/domain-local-key-*`.
The independent contract review remains at
`.git/baozi-review/format-depth-execution/domain-local-key-review.md`.
The exact integration receipt, eleven integrated-check results, new archive hashes, full two-round
matrix, RSS comparison and final keep decision are retained beside those artifacts. Both later
documentation and architecture sidecars are closed. The architecture follow-up finds no newly
priced whole-pass or repeated-owner deletion on the remaining small paths; it does not justify
replaying rejected candidates or weakening the completion target.
