# Bound existing JSON member-name SHA work

KTD36 does not advance to a production hash replacement. A fixed replay of the existing
per-key SHA initialization, scalar updates and finalization costs about 1.75/7.39 µs
amortized for GLB1/GLB32. First-replay medians are 3.19/8.98 µs in this separate executable.
Neither estimates the exact scanner-exclusive share or a realizable import saving.

## Role and behavioral limits

The member digest partitions duplicate candidates; decoded scalar comparison decides actual
equality. Equal decoded spellings, including escapes and surrogate pairs, must reach the same
partition. The fingerprint also orders candidate groups within an object. Changing it can
select a different duplicate error range, change metered sort/group work, or expose larger
collision groups. The current physical-control probes observe the real SHA mutation across
the raw 4,096-byte poll boundary. Passing equality examples alone would not qualify an
unexamined replacement.

The separate complete-input SHA-256 has a content-identity responsibility and is unchanged.
No alternative hash, primary digest change, new dependency or collision-test framework is
introduced. The bounded read-only source review is machine-local at
`.git/baozi-review/format-depth-execution/json-key-hash-followup.md`.

## Fixed existing-work replay

The original corpus hashes bind both GLBs. Standard-library JSON decoding records every raw
member-name occurrence and its decoded scalar stream. A separate recursive traversal verifies
the occurrence multiset. All keys in these two inputs are literal unescaped ASCII, so every
real scanner update is exactly one byte; this finite corpus needs no guessed escape behavior.
Fixtures also carry independently calculated expected SHA-256 for every occurrence.

The diagnostic example uses the format crate's **existing** `sha2` dependency under Rust
1.95 release opt-level 3, ThinLTO and one codegen unit. Fixture decoding, scalar chunk
preparation and output allocation are outside timing. Each replay initializes and finalizes
a new hasher for every occurrence and calls `update` at each original scalar boundary.
An output barrier is outside each key's update loop. Expected digests are checked after timing;
the diagnostic does not warm SHA before its first replay. Only the clock is primed.

Each child then runs 256 complete replays under one outer batch clock. Three discarded and
20 retained fresh children per input, with alternating case order, give 46 children. Every
child verifies the exact key/update/canonical-byte counts and expected digests for its first
and batched replay. No Cargo, tests, profiler or second measurement runs concurrently.

Values are median microseconds (IQR):

| Input | Original bytes | Key occurrences | Update calls / canonical bytes | First replay | Amortized replay |
| --- | ---: | ---: | ---: | ---: | ---: |
| GLB1 | 904 | 51 | 393 / 393 | 3.187 (0.323) | 1.745 (0.074) |
| GLB32 | 3,012 | 206 | 1,664 / 1,664 | 8.979 (0.844) | 7.394 (0.382) |

Replay includes loop, chunk traversal and output-store overhead. Scanner interleaving,
inlining, cache state and code layout differ; these values must not be subtracted directly
from the historical scanner's 26.354/57.792 µs medians. The historical scanner also validates
syntax/Unicode, admits work and builds index/source data. Duplicate qualification's separate
8.126/36.209 µs does not become hash time merely because it uses digest ordering.

This bounded cost and the unresolved behavior/collision obligations do not justify a hash
replacement for the present timing gap. Keep the algorithm and physical-control tests. The
next format question concerns actual repeated owner-source writes/comparisons, not a catalog
cache or revival of the rejected source-run admission and accessor projection variants.

## Evidence and cleanup

The replay binary SHA-256 is
`4ce6691881810ae4f1a47f022a0ecde5981c98091c56569c128b1b1948bd94fd`.
Exact fixture bytes/hashes, expected digests, preserved example source, actual build command,
46 child responses and the summary are under
`target/review/format-depth-execution/json-key-hash-replay/`. The summary explicitly records
`timing_eligible: false`.

The sole new example is removed after verifying its exact preserved hash; all 1,666 accepted
source inputs match before and after the build. No product source or manifest is changed.
Accepted production remains `ec1ab0e` with its full 41/41 timing breaches and five passing
selected RSS cases. U9 and the active goal remain incomplete.
