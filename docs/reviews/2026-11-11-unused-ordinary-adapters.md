# Remove unused private ordinary owner adapters

The first R11 unit retires seven zero-caller private methods and two dedicated aliases from two
Operation files, deleting 99 lines and adding no implementation. No current public interface or
runtime behavior changes. The existing operation identity, late rejection, wrong-binder, terminal cause,
freeze and physical-owner tests remain unchanged. This cleanup claims no timing or RSS gain;
the accepted `f3bc310` comparison still has 41 repeated timing breaches.

## Compiler and caller evidence

The actual Rust 1.95 compiler run with `--lib --all-features --force-warn dead_code` produces
162 diagnostics, including old private entry points. That inventory is a
locator, not a deletion list: proof fields and Drop-bearing ownership may remain necessary even
when their values are never explicitly read. No source-analysis script or replacement validator
is introduced.

The selected methods and aliases have no production or test caller anywhere in the repository.
They are `pub(crate)` within the private retained implementation; concrete integration exports
do not expose them downstream. Current concrete success/evidence paths use their actual proof
binders and never enter these adapters.

| File | Retired private surface |
| --- | --- |
| `retained/ordinary.rs` | `SuccessStorageParts`, `ValidatedRetainedSuccess::{into_storage_parts, from_storage_parts, terminal_observation, failure_parts}` |
| Same file | `RetainedPublicationAssembly::bind_discarded_failure` |
| Same file | `FailureAssemblyParts`, `RetainedFailureAssembly::into_failure_parts` |
| `retained/ordinary/decision.rs` | `RetainedPublicationAssembly::bind_resolved_failure` |

The dedicated impl blocks are removed with those methods. Shared imports, `service_parts` and
the actual failure-validation mapping kernel remain because real callers still use them.
No new `cfg(test)` layer keeps the removed implementation alive. There is no caller migration
and no test deletion.

The success-decision binder remains: current identity, wrong-binder and later-rejection tests
exercise it. The assembly loan's terminal observation also remains for the real freeze/ledger
boundary. It is distinct from the unused success-owner wrapper removed here. A separate
controlled-evidence branch and its out-of-file implementation are retained together; deleting
only the entry would leave another dedicated dead helper. This bounded cleanup does not imply
that every remaining private warning is an obsolete implementation.

## Verification and limits

The worker's single all-feature Operation check passes. Parent all-feature nextest passes 1,061
tests with no skips; strict all-target/all-feature Clippy, workspace fmt and diff checks pass.
There are no changed tests or source-based exceptions. Physical owner/proof fields, Drop,
fallback/containment, first-cause precedence and original-Scene recovery are untouched.
Independent adversarial review reports zero P1/P2 findings, residual risks or testing gaps for
this exact diff, including hidden-caller, Drop, cause-order and newly orphaned-helper checks.

Workspace, consumers, package artifacts and performance are not rerun for these inaccessible,
zero-caller deletions. The KTD55 receipt remains the source and binary identity of the complete
performance qualification; this report does not manufacture new complete timing evidence for a
maintenance-only source change. Further actual runtime changes still require their own checks.

The initial compiler inventory and focused verification logs are retained under
`target/review/format-depth-execution/operation-unused-production-inventory.log` and
`ordinary-retirement-*`. Exact two-file baselines are in `ordinary-retirement-baseline/`.
The worker's reachability/ownership assessment is
`.git/baozi-review/format-depth-execution/ordinary-retirement-worker.md`.
The independent review is `ordinary-retirement-review.md` in that same private review directory;
both agents are closed.

## Complete the separate controlled-evidence retirement

The next bounded unit removes the previously retained pair together:
`RetainedPublicationAssembly::validate_evidence_controlled_decision` in
`retained/ordinary/decision.rs` and its sole private implementation,
`RetainedPublicationAssemblyLoan::validate_rich_failure_controlled`, in `retained.rs`. The entry has no
production, test, macro or cfg caller; the implementation is called only by that entry. Both
are inaccessible outside Operation. This removes another 130 lines and three methods, with no
new implementation, field/layout change or test migration.

The shared `RetainedFailureWorkControl`, original reservation/control machinery and actual
rich-failure path remain used elsewhere and are retained. Uncontrolled evidence validation,
current concrete success/evidence binders, actual closure sessions and physical owner/proof
fields are unchanged. No current operation can select the removed entry, and no cause-recording
or disposal step on a surviving path disappears. The complete parent/entry pair and its exclusive
protected-binding `validate` forwarder are removed rather than leaving a dedicated helper orphaned.
The protected `build` method and ordinary work
validation remain used and are retained.

Existing Operation nextest again passes all 1,061 tests without changing assertions. The original
first unit's test run is not reused as execution evidence for this later source change. Exact
three-file originals and verification logs use `controlled-evidence-retirement-*` under the same
run root. No performance gain or new full-matrix qualification is inferred from either deletion.
Final three-file strict Clippy and fmt pass. Independent review identified the exclusive forwarding
method during the initial two-file pass; the final follow-up verifies its removal and reports zero
remaining P1/P2 findings or material gaps. The actual retained rich-failure entries are
`RetainedPublicationAssemblyLoan::{validate_rich_failure, try_validate_rich_failure}`. A historical
reserved-validation name supplied in the review prompt does not exist in either baseline or
current source and is not used as evidence. The final review is
`.git/baozi-review/format-depth-execution/controlled-evidence-retirement-review.md`; its agent is
closed.
