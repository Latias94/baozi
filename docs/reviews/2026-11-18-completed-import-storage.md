# Complete Import evidence into ordinary owned storage

Import's public outcomes now own ordinary top-level vectors and the original
typed failure cause after the original invocation completes. Live admission
and partial-failure destruction still use the original reservations. The final
transfer keeps actual backing and performs no allocation or payload cloning.
This common ownership cleanup reduces result size; it does not establish a
latency improvement or repair the remaining small-model performance gap.

## Ownership and deletion

`finish_scene` consumes the original operation before success or failure
construction. Direct completion retires its accounting and destroys the ledger.
Only then do the outcome constructors consume diagnostic, detection, optional
dependency and loss vectors into ordinary Vec fields. The private error context
still replaces an active cause through its original destruction protocol;
completed `ImportFailure` receives that same cause directly.

Resource-directory capacities and source-scope document attribution remain in
private pending owners until the same completion. Their public value types
carry ordinary directories and selection facts. Partial pending destruction
drops payloads before reservations. Source identity, count admission, original
control/first-cause precedence and real Validate/DraftBuilt do not change.
Independent format-error envelopes and per-row payload owners remain intact.
There is no new allocation, accounting backend, generic proof or compatibility
route.

The original active vector, diagnostic and error-context implementations still
have real consumers before completion. Remove their top-level fields from
completed public evidence rather than deleting admission from those consumers.
Core, Operation and all format adapters are unchanged by this implementation.

## Executed affected verification

Import all-target/all-feature check, strict all-target/all-feature Clippy and
formatting pass with Rust 1.95. All 485 all-feature Import nextest tests pass.
The new `completed_evidence_vector_keeps_its_original_backing_and_payload`
regression holds the actual charge until consuming completion, then verifies
unchanged pointer, capacity and contents, with payload destruction occurring
exactly once at the final Vec drop.

Existing tests retain foreign-session rejection, both real Validate
cancellation paths, resource-directory admission and redaction, detailed
required-dependency failure, live error replacement and either Scene/evidence
drop order. An initial check finds two test-reader migration omissions, pending
resource Debug and pending source-count access. Restore those read surfaces
without weakening assertions; the final checks above follow that repair.

Implementation `f1639b59` matches all 602 ordinary inputs in its later Git
blobs. A bounded independent source review finds no concrete reachable
ownership or typed-cause defect; it is not a formal full-scope review or an
independently executed test receipt. The subsequent
[combined source verification](2026-11-18-custom-field-space.md) passes
workspace 2,945/six existing skips, 29 doctests, strict workspace checks,
independent consumers and fuzz after also repairing the separate Custom-field
space-conversion defect. The combined `c00b1615` source now also passes ten
exact archives/613 Rust members/ten READMEs, twelve package configurations,
independent-format eight and glTF eight/one ignore. Its `cba2e375` executable
completes both full110 and five RSS cases, with eleven timing paths above 3x
in each round and all RSS ratios below 3x. Keep those current results separate
from the Import-only treatment comparison below. New small Extract breaches
and their bounded native/code-page observation remain explicit in that report.

## Result and linked sizes

The previous lexical-trial compiler probe has the same public outcome fields
as the accepted reference before this change. The current probe uses this
candidate's actual ordinary release libraries, with matching Rust 1.95 O3,
ThinLTO and one codegen unit.

| Public type | Previous probe (bytes) | Current probe (bytes) |
| --- | ---: | ---: |
| ImportResources | 184 | 56 |
| SourceScopeRecord | 384 | 320 |
| ImportEvidence | 1,184 | 712 |
| ImportFailure / ImportRunError | 1,184 | 712 |
| ImportReport / ImportResult\<ImportReport\> | 2,536 | 2,064 |
| ImportCause | 72 | 72 |
| ValidatedScene | 1,352 | 1,352 |

The ordinary executable decreases from 5,350,688 to 5,345,856 bytes. Its linked
instruction section decreases from 3,879,332 to 3,872,716 bytes. These are
compiler layout and linked-size observations, not whole-process RSS, dynamic
copy counts or removable microseconds.

## Paired ordinary comparison

Reference SHA-256 is
`d6386fae804235e0a1776e444d879f7493b46a638246481af9966238b2c715dd`;
candidate is
`e736ed65c967ab7e9ada5be6fa248aafc9b7b12c669db04c89fa142f7a2c815f`.
Both use the original eight cases and four memory endpoints, unchanged model
and precision checks, clocks, compiler configuration and pinned Assimp 6.0.6.
Run reference then candidate, followed by candidate then reference, with twenty
measured fresh children per endpoint after three warmups. All original checks
pass. No agent, toolchain job, trace or other collector competes during timing.

| Memory endpoint | Reference R1 / R2 (µs) | Candidate R1 / R2 (µs) | Candidate-run Assimp R1 / R2 (µs) |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 24.9790 / 26.0625 | 26.5205 / 26.2295 | 5.1250 / 4.8130 |
| STL1 Import | 62.6670 / 58.8540 | 64.4585 / 67.8955 | 14.5625 / 15.8120 |
| GLB32 Import | 276.7915 / 291.2085 | 298.8545 / 297.3125 | 170.1040 / 167.1045 |
| Grid128 Pipeline | 10,569.6250 / 10,453.3540 | 10,525.0210 / 10,732.2495 | 8,544.3125 / 8,517.6040 |
| OBJ16384 Extract | 41.6040 / 42.2285 | 43.5625 / 43.8330 | 177.9170 / 177.6670 |

There are zero qualifying repeated gains and zero repeated regressions under
the existing one-microsecond/both-IQRs screen. This is not equivalence.
STL1 Import candidate IQRs are 18.1355 / 27.5210 µs; its reference IQRs are
22.72875 / 19.05225 µs. OBJ16384 Extract increases in both rounds, but only the
first difference exceeds both IQRs. Smaller Extract calls also have nominal
increases below the repeated screen. Preserve those observations rather than
interpreting a smaller result as faster execution. The
[64-row export](2026-11-18-completed-import-storage-paired-lanes.csv) retains
exact medians and IQRs in nanoseconds.

## Native follow-up

Two bounded Processor Trace captures use the exact candidate on original STL1
memory Import and OBJ1 memory Prepare. Both pass original model/precision
checks, exit successfully and contain no endpoint trace gaps. Compare with the
existing exact-reference captures; no ordinary timing is inferred.

| Diagnostic observation | Reference | Candidate |
| --- | ---: | ---: |
| STL1 endpoint instructions | 84,839 | 84,795 |
| STL1 main-image self instructions | 56,272 | 56,775 |
| STL1 qualified memcpy instructions | 11,622 | 11,266 |
| STL1 distinct main-code fault pages | 38 | 40 |
| OBJ1 Prepare endpoint instructions | 28,471 | 28,468 |
| OBJ1 Prepare qualified memcpy instructions | 3,593 | 3,587 |
| OBJ1 Prepare distinct main-code fault pages | 18 | 18 |

The smaller returned representation does not materially reduce these endpoint
instruction totals or observed first-use code footprint. Reduced qualified
memcpy instructions coexist with increased main-image instructions. Counts,
trace cycles and fault pages do not price ordinary time, dynamic copies or
individual removable owners. Do not select another result-layout variant from
`size_of` alone.

Machine-local `completed-import-storage-20261118-*` retains exact inputs,
affected checks, ordinary builds, layout, linked sizes and all paired children.
`completed-import-storage-native-20261118-*` retains captures, qualified
attribution and the explicit reference comparison. Keep the ownership cleanup
separate from the still unresolved principal latency. The parent goal remains
active.
