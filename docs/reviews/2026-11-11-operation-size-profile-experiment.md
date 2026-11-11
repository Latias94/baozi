# Reject Operation-only size optimization at the linked gate

KTD58 stops after compilation. Setting only `baozi-operation` to release `opt-level = "s"`
increases total instructions by 401,564 bytes and the preparation aggregate by 1,268 bytes.
The actual import aggregate shrinks, but the required net and preparation gate fails. No
behavior tests, ordinary timing, RSS or package campaign follows. All three owned isolated
manifests are restored and all 1,666 accepted hashes match; main remains `f3bc310`.

This is a scoped build contrast, distinct from the rejected global O2 experiment. Core, formats,
postprocess and consumer remain O3; Rust 1.95, ThinLTO, one codegen unit, System, unwind behavior,
source path and workload stay fixed. Only the root, asset-consumer and scene-consumer release
profiles receive the same Operation package override. No production Rust or interface changes.

The exact Cargo artifact and frozen source-input manifest identify the actual candidate.
Selected symbol sizes are inferred from adjacent linked text symbols, using the same method
for both workers:

| Actual linked metric, bytes | Accepted | Candidate |
| --- | ---: | ---: |
| `__text` | 5,173,300 | 5,574,864 |
| Import bootstrap | 8,492 | 10,180 |
| Import finish | 28,256 | 27,516 |
| Import session entry | 58,056 | 54,916 |
| Import aggregate | 94,804 | 92,612 |
| Consumer prepare | 21,396 | 23,532 |
| Canonical prepare | 21,152 | 20,284 |
| Preparation aggregate | 42,548 | 43,816 |
| Normalized glTF parser | 38,680 | 42,976 |

An optimizer option named for size does not guarantee a smaller final ThinLTO executable.
The supplied evidence establishes failure of this candidate's linked premise, not a latency
regression or the cause of every expanded function. No broader compiler matrix, flag tuning,
forced outlining or previously rejected runtime rewrite is opened from this result.

Accepted worker SHA-256 is
`f050d39aae036ebd473afe1ba4c75e7a6f1f371995ae7714042c4194555686e8`;
candidate is `61898277f8100883f7b71eaaf0577d46e0f7135da3fd997c27c348a135df441c`.
Saved manifest baselines, candidate profiles/patch, complete source/build hashes, linked inventory
and rejection/cleanup receipts use
`target/review/format-depth-execution/operation-size-profile-*`. Main's default profile is
unchanged. The complete 41/41 repeated timing breaches remain unfinished work in the active goal.
