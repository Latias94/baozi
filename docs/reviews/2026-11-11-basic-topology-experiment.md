# Reject the current single-field topology shortcut

KTD38 is rejected. The isolated candidate changes only `PrimitiveRef::topology` to borrow
the existing centrally validated stored enum, preserving all other getters, raw views,
payload qualification, handles and central validation. It eliminates two complete primitive
read call sites from the actual preparation caller but produces no repeated ordinary gain.
The exact one-file overlay is removed; accepted production stays `ec1ab0e`.

## Scope and premise

This is a fresh current-source contrast after KTD35 removed the unconditional default-success
control destructor. Historical broad direct-getter measurements remain negative evidence;
that earlier candidate changed multiple metadata/payload getters together with empty-metadata
handling and recorded different source checkpoints. Those observations neither qualify nor
replace the one-field same-path comparison here.

The current public `PrimitiveRef` is already tied to one immutable validated Scene and row.
The topology enum itself needs no index/polygon payload cursor. The candidate reads that enum
directly through the existing storage owner; it adds no new API, type, cache, proof, allocation,
unsafe code or accounting policy.

Both workers are built at the same absolute source path with Rust 1.95, opt-level 3, ThinLTO,
one codegen unit and System. Exactly one existing file differs from the accepted reference,
and all 1,666 input hashes are verified before/after the candidate build. In linked code,
topology-only TriangleList/preserve branches use the stored enum load and bypass a full
`PrimitiveRef::read`. The complete caller has five rather than seven full-read call sites;
it grows from 21,344 to 21,460 bytes. Neither static fact is a latency result.

Core/postprocess all-feature nextest passes 1,029 tests with six existing skips. Strict
all-target/all-feature Clippy passes. No new test duplicates an unchanged observable contract.

## Two ordinary comparisons

The complete 14-case corpus supplies 55 admitted memory lanes. Each of two rounds measures
both builds with three discarded warmups and 20 alternating Baozi/Assimp pairs per lane;
build order reverses in the second round. All retained children pass the maintained semantics,
precision and copied-output checks. No Cargo, tests, profiler or second measurement runs
concurrently.

Representative preparation values are median microseconds (IQR):

| Case | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 2.521 (0.750) | 2.479 (0.625) | 2.438 (0.573) | 2.417 (0.594) |
| grid2 | 2.687 (0.968) | 2.417 (0.563) | 2.688 (0.843) | 2.521 (0.729) |
| GLB1 | 2.729 (0.657) | 2.500 (0.708) | 3.042 (0.823) | 2.604 (0.271) |

None of the 55 lanes has a gain or regression exceeding both endpoint IQRs in both rounds.
Candidate/Assimp breaches remain 25/24 in this affected subset. It is not a final 110-lane
qualification and cannot replace the accepted source's complete checkpoint.

This result does not support more topology metadata shortcuts as the next response to the
remaining fixed latency. Deleting real instructions or full-view reads is insufficient when
the absolute ordinary change stays within dispersion. No broader getter, handle or validation
rewrite is inferred from this negative result.

## Cleanup and evidence

The frozen candidate, exact one-file patch, input/build manifests, bounded caller assembly,
focused tests/lint, four ordinary reports and decision remain under
`target/review/format-depth-execution/basic-topology-*`.
Before cleanup, candidate hashes match the frozen overlay. The single geometry file is
restored from its verified accepted bytes, then all 1,666 accepted hashes match again.
Main geometry was never modified. No consumer/package/memory/full-matrix campaign is repeated
for a losing candidate.

The accepted runtime and its [complete qualification](2026-11-11-control-extension-owners.md)
remain unchanged: 41 breaches in each full round, all 41 repeated, with five passing selected
RSS cases. U9 and the active goal remain incomplete.
