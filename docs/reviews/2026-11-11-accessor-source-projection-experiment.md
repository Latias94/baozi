# Selected accessor source projection experiment

KTD21 removed actual repeated glTF source lookups and Attribute ordering, but did not produce a
repeatable ordinary latency benefit. The three owned candidate paths were withdrawn; accepted
runtime remains `abb3878` and the performance goal remains open.

## Candidate

The [normalization attribution](2026-11-11-retention-and-gltf-normalization-attribution.md)
places GLB32's source association at 92.042 us in the diagnostic pipeline. KTD19 reduced host
admission calls inside sorting without deleting actual sorting. This distinct candidate resolves
each selected accessor's source chain once and reuses its sorted, unique ordinal slice. Attribute
owners write the original Primitive ordinal followed by that chain through the same final
owner-range writer. Primitive unions, sparse View/Buffer identities, suspended animation owners,
all actual output transfers and final coverage remain.

The projection uses the selected Accessor slice already present in the ordered source inventory,
not a table sized by maximum source index. It is lazy, bounded to seven ordinals per selected row
and released after association. A miss resolves only the current source and its dependencies
before publishing a row. New metered storage, initialization, lookup and copying are real costs.
No public API, global control, locator schema, source payload, role-specific preflight or prior
experiment changes are included.

For GLB32 the implementation changes the source-derived counts from 224 accessor/base-view
expansions to four, from 672 full-inventory accessor-chain identity searches to eight plus two
inventory partitions and 224 smaller selected-Accessor lookups, and from 96 Attribute sorts to
zero with four miss sorts added. All 714 literal owner relations still survive. These counts are
static consequences of the actual input and candidate, not measured speed or allocation totals.

## Qualification and ordinary result

All 555 glTF nextest tests and strict all-target/all-feature glTF Clippy passed. Existing literal
relation, sparse, suspended animation, scope, cancellation and real transfer-prefix checks were
retained; the high-index fixture exercises compact selection and reuse. Independent source review
confirmed the physical deletion and found one difference from its proposed cancellation design:
first-use `ctx.resize` polls at its existing 4 KiB fill frontier (up to 64 rows on this target),
where the feasibility report proposed a poll for each initialized row. Final readiness still has
its own poll. The rejected candidate was withdrawn without a follow-up variant for that finding.

Two ordinary 40-lane memory comparisons measured the frozen reference and candidate, reversing
their campaign order in round two. Each lane uses three fresh warmups and 20 alternating retained
Baozi/Assimp pairs. All retained pairs pass semantics. No Cargo, tests or sampler ran concurrently.

| GLB32 endpoint | Reference R1 / R2, us | Candidate R1 / R2, us | Reference IQR R1 / R2, us | Candidate IQR R1 / R2, us |
| --- | ---: | ---: | ---: | ---: |
| Import | 854.688 / 863.021 | 860.688 / 872.772 | 80.479 / 92.031 | 79.553 / 94.490 |
| Pipeline | 953.104 / 959.334 | 914.938 / 949.938 | 111.572 / 131.688 | 114.479 / 123.813 |

No gain or regression exceeds both endpoint IQRs in both rounds. GLB32 pipeline medians decrease
by 38.167 / 9.396 us, within dispersion, and remain 5.51 / 5.43 times the Assimp medians.
Twenty candidate lanes exceed 3x in each affected subset. These observations do not establish
progress toward the full 110-lane timing goal.

## Disposition

All three owned files were checked against their frozen candidate hashes, restored in main and
the isolated source and checked against the exact baseline hashes. The candidate binary SHA-256
is `c70bfe61b26c478f89e4ef731c56ebb0e80ef7195f5bd917df51b4e7b95a427f`;
its manifest binds 1,657 inputs and 505 compiled workspace inputs. Candidate source, patch, binary,
checks, raw comparisons, decision and rollback use `accessor-source-projection*`. The independent
design and source review remain under `.git/baozi-review/format-depth-execution/`.

The measured owner-association cost did not translate into a retained improvement through either
KTD19 admission batching or KTD21 physical lookup/sort removal. End this local experiment line.
The accepted [complete checkpoint](2026-11-11-accepted-runtime-checkpoint.md) still has the same
43 timing failures, with RSS and archive checks passing. U9 remains incomplete.
