# Compare decoded JSON keys without private SHA partitions

Retain exact decoded-key sorting in the glTF syntax scanner. The existing
4,096-object scaling case improves by 20.1% / 18.0% in two paired rounds, with
each difference larger than both variants' IQRs. There is no repeated change
across the fixed 55 memory endpoints or eight dependency-scaling endpoints.
This is a bounded syntax improvement; the 1.2-times latency goal remains open.

The scanner previously hashed every key while validating its string, retained
32-byte digests in both temporary key representations, sorted by digest, and
compared decoded keys inside each digest group. The digest was a private
partition, not resource identity or public evidence. Replace it with a total
order over the existing decoded scalar iterator, with raw source position as
the tie breaker. Sort only the active object's existing key suffix. Adjacent
equal decoded keys identify duplicates; retain the earliest subsequent raw
position within that object. Parent prefixes, nested-object truncation,
escaped-name equality, Unicode validity and GLB raw-base offsets remain.

Admit comparison work before reading bounded raw windows. Sorting and the
adjacent check share actual raw-byte progress within the object, polling before
the next indivisible scalar pair could exceed 4,096 bytes. Each pair consumes at
most 24 raw bytes, including two escaped surrogate pairs. Objects with zero or
one key have no duplicate-key job. Delete the private hash mode, per-byte SHA
updates, digest fields and hash-only test probes. Real source/dependency SHA
digests and option identity remain in use. No API, dependency, unsafe code,
cache, alternate parser or accounting framework is added. The two source files
change by 154 insertions and 321 deletions.

## Paired results

Use accepted `b7aa582`, the identical absolute isolated build path, Rust 1.95.0,
O3, ThinLTO, one codegen unit, System allocation and unwind. Each endpoint uses
20 fresh children after three excluded warmups. Reverse reference/candidate
order in round two. Preserve the original input, scene and precision checks;
run all builds, tests, samples and collectors serially. Times below are
microseconds; delta is after minus before. Assimp is pinned 6.0.6.

| Endpoint | Round | Before | After | Delta | Assimp | After / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 4,096-object glTF import | 1 | 1,062.375 | 848.979 | -213.396 | 337.938 | 2.512 |
| 4,096-object glTF import | 2 | 1,029.209 | 843.772 | -185.437 | 334.312 | 2.524 |
| 256-object glTF import | 1 | 364.917 | 322.938 | -41.979 | 148.375 | 2.176 |
| 256-object glTF import | 2 | 332.813 | 347.397 | +14.584 | 155.646 | 2.232 |

Only the 4,096-object import has a repeated separated gain. None of the 66
paired memory endpoints has a repeated regression. The 132 rows, including
both variants' IQRs, are in `2026-11-13-json-lexical-keys-lanes.csv`.

## Complete timing and memory qualification

Two additional complete 14-case / 110-path rounds have 57 paths above 1.2
times in each round, with 55 repeated paths. Twenty paths exceed three times
in each round. The 220 rows are in
`2026-11-13-json-lexical-keys-full-lanes.csv`. Selected current memory results:

| Endpoint | Baozi R1 / R2 (us) | Assimp R1 / R2 (us) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ16384 import | 2,757.438 / 2,679.625 | 2,581.667 / 2,595.521 | 1.068 / 1.032 |
| Grid128 import | 12,018.250 / 12,012.604 | 7,503.958 / 7,425.812 | 1.602 / 1.618 |
| Grid128 pipeline | 12,095.750 / 12,202.709 | 8,349.624 / 8,199.833 | 1.449 / 1.488 |
| GLB32 import | 464.021 / 471.250 | 154.646 / 152.625 | 3.001 / 3.088 |
| One-triangle STL import | 103.291 / 107.709 | 16.396 / 16.625 | 6.300 / 6.479 |
| One-triangle OBJ changed preparation | 62.729 / 58.938 | 5.479 / 5.042 | 11.448 / 11.690 |

Five separate Darwin whole-child peak-RSS cases use three fresh children and
the same method for both engines. All remain within the independent
three-times memory ceiling:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,285,696 | 26,869,760 | 0.606 |
| Grid128 | 25,346,048 | 38,060,032 | 0.666 |
| GLB32 | 5,685,248 | 3,031,040 | 1.876 |
| PLY F64 neighbors | 4,177,920 | 4,472,832 | 0.934 |
| STL1024 | 4,456,448 | 2,818,048 | 1.581 |

## Correctness and remaining attribution

The final frozen source passes 2,935 workspace tests with six skips and 30
doctests. Strict all-target/all-feature workspace and consumer Clippy and
formatting pass. The public assets consumer passes 144 tests with one skip;
the scene consumer passes nine, the fuzz library passes 16, and all fuzz
binaries compile. Ten real crate archives pass the offline registry rehearsal
across the maintained feature combinations, including eight independent-format
and owned-output tests. This rehearsal performs no network publication.

A bounded independent review of the frozen comparator, object scope, raw
ranges, admission, cancellation and failure cleanup reports zero concrete
P1/P2 findings; this is a source review, not a performance result. Earlier
563-test and final 112-test focused runs also remain recorded with their exact
source boundaries; the complete final-source workspace run supersedes their
coverage limitation.

The executable SHA-256 is
`44e107969db8efd2e3562ac0869caf0ffa52abd5ce296ef7c6b93a40cd0a9994`.
Build inputs, source freeze, paired/full reports, RSS observations and check
receipts are under `target/review/format-depth-execution/json-lexical-keys-*`.
The ordinary GLB32 and small first-import gaps remain. Continue current-source
CPU attribution and the Assimp parser comparison rather than treating this
scale-specific gain as general format parity.
