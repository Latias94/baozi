# Locate single-triangle extraction in the Assets consumer

On `512b4136`, PLY triangle1 memory Extract takes 1.8955 / 2.0210 µs,
compared with Assimp 6.0.6 at 0.6250 / 0.5625 µs in the two ordinary rounds.
The task owns one draw, three F32-source positions widened into the consumer
output, and one placement. Both engines time extraction after import and
preparation and before observation. Their output remains usable after Scene
destruction. [Ordinary medians and IQRs](2026-11-20-stored-topology-presence-lanes.csv)

One Processor Trace capture per engine uses the exact ordinary executables
and original memory request. The verified function-start intervals and image
UUIDs establish the call boundaries. Both targets exit zero and pass the
original model and precision checks. No gap interrupts either Extract call.

| Extract capture | Instructions | Main program self instructions | Main text faults |
| --- | ---: | ---: | ---: |
| Baozi `512b4136` | 2,003 | 956 | 1 |
| Assimp 6.0.6 | 2,094 | 990 | 0 |

The Baozi Page Cache Hit covers its 16 KiB executable page at image offset
`0x20000`. The stack points to `comparison::extract` near offset `0x20298`,
where the consumer assembles its completed draw. The captured service
duration is 8,875 ns and belongs to this traced invocation. Ordinary
medians stay independent of that diagnostic duration.

The Baozi raw vector growth subtree includes 1,173 instructions from the
caller's output allocations. The single-node world table uses inline
storage and occupies 172 instructions, including local matrix derivation.
Assimp traverses the tree and writes placements into the output array at
each node. The application Assets loader already has a separate path that
retains authored node transforms and instance relations for later evaluation.
Its optional detached spatial snapshot needs the owned world matrix table.
The one-triangle result identifies a consumer code page and owned-output
work, with no evidence of a duplicate PLY validation pass in Extract.
[Baozi extraction](../../tools/consumers/assets/src/comparison.rs#L566)
· [Assimp extraction](../../tools/consumers/assimp/src/main.cpp#L551)
· [Owned spatial snapshot](../../tools/consumers/assets/src/buffers.rs#L413)

The `ply-extract-current-20261120` machine-local receipts under
`target/review/format-depth-execution` name the exact binaries and exports.
The separate retired package-cache cleanup releases 1,535,905,792 bytes
and verifies all twenty archived package digests across both rehearsals.
