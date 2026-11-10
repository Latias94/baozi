# Central profile validation without value replay

The withdrawn KTD20 candidate removed central profile loops that establish no value invariant: reading every byte of a
String or opaque byte pool, and applying an always-true predicate to every i64/u64 value.
The actual central validator, its structural and semantic predicates, and storage ownership
remained in place. The cleanup passed behavior qualification but was withdrawn after a repeated
GLB32 extraction regression. Accepted runtime remains `abb3878`, with the v8 work contract.

## Actual invariants and work

Lineage and metadata text pools are Strings. Their UTF-8 validity comes from that owned Rust
type; descriptor boundaries and text grammar are separately checked by the central validator.
Opaque bytes have no restricted value domain, and every i64/u64 value is valid. The removed
loops only returned each byte or `true`, so no payload value could reject validation.

Metadata booleans are stored as u8. Their `<= 1` predicate remains, as do finite F32/F64 checks.
Central validation still verifies actual pool lengths, segment prefixes/nonces, source and parent
references, computed depths, owner membership, exact range coverage, UTF-8 character boundaries,
grammar, metadata ordering and scalar/vector/matrix widths. Existing corruption tests continue
to reject bool byte 2, NaN/infinity, aliases, gaps, foreign owners, bad text boundaries and tails.

`ProfileMeteredCounts::validation_work` loses exactly five terms: lineage text bytes, metadata
text bytes, opaque metadata bytes, metadata i64 values and metadata u64 values. Those counts
remain available for actual shape, capacity and coverage checks. Construction still accounts
for real writes and retained storage. Fresh and edited central plans use the same revised
formula; provenance-depth scratch initialization remains separate.

The candidate's public direct-operation work contract advanced to
`typed-scene-preparation-actions/v9`. Numeric work totals and precise budget/cancellation indices
can change because obsolete actions disappear. Every surviving action and final control boundary
retains its original admission/cleanup rules. Global terminal-cause precedence is unchanged.
This is separate from the withdrawn KTD16 Selected-inheritance proposal and KTD19 owner-sort
allowance experiment; neither implementation is revived.

The existing [native capture](2026-11-11-retention-and-gltf-normalization-attribution.md) locates
the replay beneath the actual profile validator. In one warm call branch, 133 sampled stacks
belong to the profile validator and its byte-walk positions have 59 stacks each. These sampled
locations are not additive fresh times or a promise of a particular latency gain.

## Qualification checkpoint

The first workspace run passed 3,674 tests with one old expected-work fixture failure and six
existing skips. Its fixture expected 25 actions including ten raw text bytes; the revised actual
count is 15. The fixture and existing no-phantom-work test were updated, along with all active
v9 expectations in public consumers and the lifecycle fuzz helper.

The corrected candidate passes 3,675 workspace nextest tests, with the same six skips, 78
doctests, strict all-target/all-feature workspace Clippy and workspace fmt. The real asset
consumer passes 142 tests with its one existing skip, the scene consumer passes nine tests, and
the fuzz library passes 16 tests. Both public consumers pass strict all-target Clippy. This
includes the retained scalar/owner semantics; it is not a performance or archive acceptance claim.

The import signal/observer Validate cancellation tests, actual DraftBuilt boundary/storage
release test, pre-callback format-failure storage test and semantic-rejection/late-control test
all pass in the workspace run. No Operation source changes are part of this cleanup.

Independent read-only counterexample review confirmed the narrowed five removals and identified
the real byte-backed-bool counterexample, which is retained. It also traced the common work
planning and public v9 contract obligations. Its report is
`.git/baozi-review/format-depth-execution/profile-value-replay-feasibility-review.md`.

The frozen candidate starts from documentation HEAD `fbeb602`; accepted runtime before it is
`abb3878`. Twelve owned candidate paths and the plan are frozen in
`target/review/format-depth-execution/profile-value-replay-source/`. The current check receipts
and logs use `profile-value-replay-*`; ownership and continuation state live under the existing
`.git/baozi-review/format-depth-execution/` root.

## Ordinary result and withdrawal

Two ordinary 40-lane memory comparisons measure the frozen candidate and reference, with three
fresh warmups and 20 alternating Baozi/Assimp pairs per lane. The second round reverses the
reference/candidate campaign order. Both rounds pass all retained semantics. No gain exceeds both
endpoint IQRs twice. GLB32 pipeline medians decrease by 66.979 / 56.292 us, within dispersion.

GLB32 extraction is the one repeated regression: 10.334 / 10.167 us for the reference versus
12.271 / 12.021 us for the candidate. Increases of 1.937 / 1.854 us exceed both IQRs. A separately
saved direct Baozi/Baozi contrast alternates the same two uninstrumented binaries, using the same
real extract endpoint for 92 fresh children across file/memory, all semantically successful.
Candidate medians are slower by 1.333 us in memory and 1.625 us in file mode, each beyond both
endpoint IQRs. This diagnostic contrast does not replace ordinary Assimp qualification.

The linked extractor retains its address, 6,188-byte size and 1,547 instruction mnemonics.
Selected reader bodies retain size and instruction mnemonics at different addresses; call/data
operands differ. No direct extra validator is executed inside the timed extraction. The present
data do not distinguish code placement from other preceding import/allocation effects. They do
reproduce the endpoint regression, so the candidate fails its predeclared retention gate.

All 12 owned candidate paths were checked against the frozen hashes and restored to their exact
baseline bytes in main and the isolated copy. No v9 change was retained. The preserved candidate
binary SHA-256 is `17d1ae485d1ff352eeeac72dd82bbbc3adbdc99b5ce5659ed07cca7b07cf51b6`.
The build manifest binds 1,656 inputs and 505 compiled workspace inputs. The affected decision,
raw ordinary reports, direct contrast, linked inspection and rollback all use the
`profile-value-replay-*` prefix. No full110/RSS or archive rehearsal was run for the rejected
source. The accepted checkpoint still has 43 repeated timing failures and the goal remains active.
