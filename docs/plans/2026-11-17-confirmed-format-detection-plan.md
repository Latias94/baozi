---
title: Confirm hinted formats before content fallback
type: refactor
date: 2026-11-17
status: implemented
parent: 2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: f64e840432b3e14f19b38f0495cf26b5a8aabebe
---

# Confirm hinted formats before content fallback

Replace the default whole-registry competition after a hinted detector has
actually confirmed the input. Applications should not invoke unrelated format
extensions merely to look for a higher confidence after that confirmation.
Keep content fallback for missing, incorrect and weak hints, and actual
ambiguity handling for competing formats that share an extension.

## Product decision

The existing authorization permits revisiting detection and making pre-release
breaking changes. Retire the promise that every enabled detector participates
in a global confidence contest for every automatic read. This is an explicit
selection-policy change, not an equivalent implementation of that promise.
Do not retain an alternate exhaustive mode, compatibility option or provider
policy matrix. The parser still owns full format and source qualification.

The default route is:

1. Forced selection still consults only that detector and preserves its
   contradiction, fault and inconclusive handling.
2. A preferred detector runs first. An actual `Likely` or `Certain` match
   confirms it. Weak, negative, fault or inconclusive results do not confirm it.
3. If not confirmed, run the remaining detectors whose declared extension
   matches the source, in stable format-ID order. A unique strongest `Likely`
   or `Certain` match confirms that cohort; an equally strong tie is ambiguous.
4. If the hint remains unconfirmed, run every not-yet-consulted detector once
   and use the existing confidence/preference/extension rules over all real
   results. In particular, extension-only `Maybe` does not hide another format's
   strong content match. No extension still requires a strong content match.
   Ambiguity between weak extension matches contains only those eligible
   extension IDs; unrelated unhinted `Maybe` rows remain evidence.

There is no parse-retry fallback: after a detector confirms a format, parser
failure remains that format's truthful failure. Same-cohort ties are independent
of registration order. Unrelated, uncalled extensions neither consume detector
work nor create detector fault/poison evidence. Called faults, original work
and memory budgets, bounded polls, final control and first-cause rules remain.

## Representation and deletion

`ReadHint` becomes a borrowed projection of the session's original `AssetPath`.
Remove its path clone and the corresponding artificial scratch reservation;
the session already owns that source through every synchronous callback.
Direct detector callers retain their own source while lending the hint.

Iterate the frozen registry directly. Remove the temporary Vec of cloned
registry entries. The one evidence collection records only actual detector
calls, in invocation order, and remains owned on failure. Grow it before the
next real cohort, under its actual storage budget. Reuse existing registry
lookup when selecting an entry; do not add another index, key directory,
attempt bitmap or cached confidence table.

Automatic/preferred detection reports actual completed calls with no predicted
total while fallback remains undecided. Forced detection has one known
candidate. Completion evidence still advances only at real selection success.
Never manufacture outcomes for skipped detectors or claim a complete registry
scan when only a confirmed cohort ran.

## Validation and measurement

Migrate the real selection, evidence, progress and budget assertions. Retain
the full unhinted competition cases. Cover preferred confirmation, weak and
wrong-extension fallback, shared-extension ambiguity, registration permutations,
unrelated detector isolation, called detector failure/poison, cancellation at
actual boundaries, bounded storage and post-selection terminal evidence.
Preserve all precision/source/publication/failed-edit contracts.

The main thread owns production dispatch, integration, all toolchains and
measurement. A bounded read-only sidecar checks Assimp 6.0.6's actual routing
and the full policy/consumer obligations. No new dependency, unsafe operation,
format, affinity, compiler treatment, prewarming or endpoint clock change is
introduced.

Run affected Import and format tests/lint, independent/fuzz consumers and final
workspace checks at this architecture checkpoint. Build the exact committed
`f64e8404` control and candidate with the normal Rust 1.95.0 recipe through the
same isolated absolute source path. Collect two reversed original 55-memory-path
comparisons, including Prepare/Extract, with the original fields and oracles after all agents
and builds end. Retain complete medians/IQRs and contemporaneous Assimp values.
Latency benefit is unknown; policy simplification must not be reported as a
speedup without measured support. Resolve qualifying repeated regressions.
The parent's full 110-path/RSS requirements remain unchanged and unfinished.

The earlier borrowed-candidate and decisive-Certain experiments remain rejected.
This change intentionally replaces the global-winner policy rather than claiming
those runtime treatments were accepted. Their observed downstream regressions
are why the new comparison includes every original memory endpoint.

## Implemented result

The [implementation report](../reviews/2026-11-17-confirmed-format-detection.md)
records the complete new policy, borrowed source hint, removed candidate mirror,
actual invocation-order evidence and migrated public documentation/fuzz oracle.
The read-only policy recommendation's sorted-evidence suggestion is deliberately
replaced by real invocation order; stable cohorts preserve insertion-independent
results without a second ordering pass. Production review reports zero defects.

All 2,910 workspace tests/six skips, 29 doctests, strict workspace and fuzz lint,
independent consumers, all fuzz binaries and formatting pass on 944 frozen
inputs. The registry target also completes 512 address-sanitized runs from nine
explicit route seeds. Exact `f64e8404` control and candidate pass all original
oracles in two reversed complete 55-memory-path comparisons. One integrated
gain qualifies, Grid128 Pipeline (6.257% / 5.117%), with zero qualifying repeated
regressions. Nominal increases and unresolved small-call gaps remain explicit.

Retain the complete default replacement. The ordinary candidate is SHA-256
`0041225c40aa39b9f3408a5943a11aeb5830d9ca65ec47b797d81bdf050a7876`.
The [current complete qualification](../reviews/2026-11-17-confirmed-detection-qualification.md)
now passes all original model/precision oracles in two full 110-path rounds,
five same-method RSS cases and actual package consumers. Ten archives match
444 Rust members and twelve feature configurations execute. Three/four timing
paths remain above 3x, with the same three repeating; 39/40 exceed 1.2x. The
parent's original requirements remain active.
