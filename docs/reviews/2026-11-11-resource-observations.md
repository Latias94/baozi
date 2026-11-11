# Resource observations instead of replay proofs

This implements S4 of the
[ordinary Scene session plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md).
The preceding runtime is S1, commit `9058646`. The reference remains Assimp 6.0.6,
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Fixed accounting rows, checked construction,
edit migration and final acceptance remain subsequent work.

## Product boundary and deletion

`ImportResources` replaces `SuccessfulInputManifest`. It records the primary resource, actual
acquired rows and each admitted dependency request with its declaring origin, role, requirement,
safe reference and available target or typed unavailable outcome. Report-local IDs do not merge
distinct authorities when their labels or bytes match. Complete snapshot length, SHA-256 and
honest identity stability remain. Sealing admits the two output vectors, completes the real
relation closure and final poll, then moves the actual payloads created during acquisition.
It does not clone all paths and strings into another report mirror.

The old quotient classes, canonical multiplicity/order, transcript encoder, aggregate graph
digest, replay/negative/namespace proofs and six proof-only accounting dimensions are removed.
Immutable-memory IO no longer fingerprints the entire namespace, and `baozi-io` no longer
depends on `sha2`. Its normalizer/profile and resolution contract remain. `AssetIo` also drops
the obsolete `Any`/`'static` restriction, permitting a borrowed local provider. That regression
failed compilation with the old bounds before the implementation changed.

Success owns only `selected_detection()`. Failed outcomes retain the bounded full detector
evidence, including a late cancellation after parser success. Rejected host paths and references
containing credentials or query data have no public spelling or Debug/Display leakage. The safe
origin, normalized target, typed failure and original byte length remain available. Per-request
authorization still precedes cache lookup. Same-session first-failure caching, recursive cycle/
depth limits, required/optional loss rules, full-snapshot SHA reuse and physical release remain
actual obligations.

A narrow Core rejection accessor preserves original runtime Ledger detail through Import.
Existing exact live-byte and work-limit tests now observe the actual dimension/value/limit
instead of a generic terminal classification. The operation's provisional Requested / first
trusted cause precedence is unchanged.

ADR 0010/0029/0036/0041/0046/0047, format onboarding and Rust consumers use the replacement
contract. ADR 0041 keeps its existing filename so inbound links survive; its body describes the
observational API and contains no hidden replay replacement. The Import accounting catalog
advances from revision 4 to 5 because the proof-only dimensions are removed. All seven maintained
lockfiles only remove the `baozi-io -> sha2` edge; no package versions change. The native filesystem
closure baseline is regenerated from locked, target-filtered metadata, removing only the nine
newly unreachable normal dependencies in each profile.

## Verification and review closure

The integrated source passed on Rust 1.95.0 with normal build/test parallelism:

| Check | Result |
| --- | --- |
| Workspace all-features nextest | 3,691 passed; 6 existing skips |
| Workspace all-features doctests | 78 passed |
| Workspace all-targets/all-features Clippy, `-D warnings` | Passed |
| Workspace cargo fmt | Passed |
| Assets public consumer, all features | 142 passed; 1 existing skip |
| Scene public consumer, including independent format | 9 passed |
| Fuzz library | 16 passed |
| glTF conformance consumer | 8 passed; 1 existing skip |

The integrated workspace run is `b9b0ca66-6425-447b-bedc-cb4206cba8db`; the final follow-up
Import run is `df223411-900a-4965-b1e8-9953060784c5`.

Eight native Codex review lenses completed with one confirmed stale fuzz consumer and one
redundant reverse-adjacency field. The independent `registry_detection` binary check reproduced
E0599: this binary is outside the tested root workspace and `fuzz --lib` did not compile it.
The fix checks only selected evidence on success, retains full evidence on failure and preserves
forward/reverse registration-order comparison. The unused reverse link and its maintenance are
deleted; the actual forward adjacency and cycle/depth checks remain.

After those narrow follow-ups, Import nextest passed all 458 tests, every fuzz binary compiled,
strict all-target fuzz Clippy and strict all-target/all-feature Import Clippy passed. The registry
fuzzer passed seven explicit seeds and 256 address-sanitizer runs using the installed
`nightly-2026-11-06`. The existing output-capacity rejection test now exercises both the first
output admission failure and failure of the requests table after acquired-table admission,
preserving the original payload pointers, rows, unsealed state and live-byte baseline.
There was no repeated full workspace run after these narrow follow-ups.

The report-only review is complete with verdict `Ready with fixes`; its two findings are closed
by the subsequent source changes and verification, rather than rewriting the original receipt
to claim a different reviewed tree. Machine-local receipts are:

- `/tmp/compound-engineering-501/ce-code-review/20261111-214750-dde6d5d9/review.json`
- `.git/baozi-review/format-depth-execution/resource-observations-findings-closure.json`
- `target/review/format-depth-execution/resource-observations-final-verification-2.json`
- `target/review/format-depth-execution/resource-observations-followup-verification.json`

## Ordinary performance

These are two rounds of the existing 55 **memory** endpoints, not the final 110 memory/file
campaign. Each endpoint/engine uses three warmups and twenty fresh retained children. Reference
and candidate order alternates between rounds. Builds, tests and sampling do not overlap. The
corpus, precision/semantic comparisons, Assimp f32/f64 builds and endpoint definitions are
unchanged. All four campaigns pass; every endpoint/engine completes all twenty measured children.

Both Baozi binaries use the same absolute build-source path, Rust 1.95.0, opt-level 3, thin LTO,
one codegen unit, the system allocator and unwind. The build verifies all 1,670 source inputs before
and after compilation and restores the isolated source's original 1,666-input baseline.
The main working tree is not rolled back.

| Binary | SHA-256 |
| --- | --- |
| Reference, `direct-session-contained-baozi-probe` | `7594c77a20b2c6a04c97983f86d6b9e9496a28da8fc8d8167e2ac40b41521ccf` |
| Candidate, `resource-observations-baozi-probe` | `556227f6b71f53ef2b8486f48dbdab0a5bf37445e0dcce2d2cec92561098673b` |

Two endpoints improve in both rounds by more than both Baozi binaries' IQR in each round;
none regresses by that repeated criterion. Medians below are microseconds:

| Qualified memory endpoint | Reference -> candidate, round 1 | Reference -> candidate, round 2 |
| --- | ---: | ---: |
| OBJ repeated 16,384, import | 4,027.417 -> 3,829.000 | 4,012.458 -> 3,804.188 |
| OBJ repeated 16,384, pipeline | 5,872.646 -> 5,664.292 | 5,856.229 -> 5,648.438 |

The candidate still exceeds 3x Assimp in **24/55 endpoints in round 1 and 23/55 in round 2**;
23 identities breach in both rounds. The reference breaches in 24/55 in each round. One-facet
STL import remains 172.063 / 173.709 us, or 9.65x / 9.72x Assimp. Shared GLB32 import remains
658.438 / 618.729 us, or 4.65x / 4.19x. These numbers do not qualify overall acceptance.

S1's previously observed one-face OBJ extraction regression remains unresolved. The new candidate
measures 3.230 / 3.188 us, or 4.31x / 3.93x Assimp; its change from S1 does not exceed both IQRs.
No new repeated regression is evidence that S4 did not add one under this criterion, not evidence
that the inherited extraction gap disappeared. Other nominal median improvements are not claimed
as stable gains.

The [complete subset export](2026-11-11-resource-observations-memory-lanes.csv) records all 55
endpoints' medians, IQRs and ratios in both rounds. Machine-local build/collection artifacts under
`target/review/format-depth-execution/` are `resource-observations-build-manifest.json`,
`resource-observations-source-inputs.json`, `resource-observations-candidate.patch`,
`resource-observations-ordinary-summary.json` and the four
`resource-observations-memory-{reference,candidate}-{1,2}/report.json` campaigns. No new RSS
campaign or complete 110-endpoint campaign was run for S4. Both full rounds and the same five
Darwin whole-process RSS comparisons remain required after the remaining architecture work.
