# Keep material and binding semantics at their checked construction owner

Current accepted runtime `c15490b6`, qualified by `67ef5b93`, remains the reference.
The separate empty-motion trial is retired at `4c3da7a5`. This change addresses
an actual shared invariant and obsolete internal entry points; it does not assume
that the remaining tiny-model latency comes from material validation.

## Invariant and actual callers

`MaterialAuthoring::try_from_parts` and
`MaterialBindingAuthoring::try_from_parts` already validate cross-field semantics.
Their semantic fields are private, borrowed keys are immutable and the only
subsequent material modifier changes its borrowed name. Built-in and independent
format callers use those checked constructors. The wider unchecked `new` methods
are used by 43 internal fixture/test expressions in seven files. Those expressions
are not a released compatibility or arbitrary-public-input obligation.

The initial appearance writer repeats the same semantic checks. It separately
owns names/text capacity and actual output writes; destination relations own
texture/image/sampler references and material binding ranges. Retire only the
equivalent semantic recheck after closing every construction entrance.

## Complete cut

Replace each store-visible unchecked `new` with
`try_from_semantics(...)->Result<Self, AppearanceBuildError>`. The existing public
`try_from_parts` assembles its private semantics and delegates to that checked
constructor. Semantic validation and value creation share this one owner.
Keep private fields and immutable getters; add no trusted flag, proof token,
second type, compatibility constructor or optional checking mode.

Migrate valid internal fixtures through checked construction. Move the unique
invalid factor/binding assertions to the actual constructor result, retaining
specific error payloads. Keep malformed names, reference ranges and destination
relations as real writer/closure failures. Remove the now-unreachable initial
writer semantic variants and their public projections after checking all
production sources; preserve the original `AppearanceBuildError` detail at its
real constructor boundary.

No parser, precision, color/strength interpretation, source identity, budget,
cancellation, actual physical ownership, edit rollback or comparison caller
changes. The initial writer continues to meter and copy its actual rows and text.
Other edit writers and their distinct transformation checks remain.

## Ownership and verification

The parent owns production constructors, the initial writer, semantic error
definitions/projections and documentation. One worker owns the seven identified
test/fixture files. It may edit those files directly but runs no toolchain,
formatting, sampling or nested agents. The parent serializes Cargo with the root
target and reviews all worker changes before final verification.

First compile and exercise actual constructor errors, initial appearance
construction, public reads and edits. Then run affected Core/Import/format and
consumer checks, strict lint, doctests, formatting and the meaningful existing
budget/cancellation/lifetime cases. Simplify and review the final concrete cut.
Preserve initial failures and source identities rather than rewriting receipts.

Measure the normal original caller with two reversed original32-memory-path
comparisons after all workers/builds/tests end. The purpose is one construction
invariant and deletion of unreachable error/fixture paths, so a neutral ordinary
result is not described as a speedup. Any actual stable regression must be
explained or fixed before acceptance. Complete final-source110/RSS/package
qualification remains required for the parent; its original three major timing
breaches and the 1.2x aspiration remain open.

## Completed result

Both checked construction owners are closed, all43 old fixture entrances migrate
and the two equivalent writer checks/error variants/projections are removed.
Names, bounded writes and real destination relations remain. The scoped independent
review has zero confirmed findings. Core749/four skips, workspace2,931/six skips,
29docs, strict workspace, public consumers, fuzz and formatting pass.

Ten actual archives match616 Rust members and ten README files; twelve feature
configurations, independent-format8 and glTF8/one skip execute. Pinned Assimp
controls pass10 F32/seven F64 cases. Both reversed original32 comparisons pass all
oracles and establish zero stable gains/regressions under the existing screen.
The [result report](../reviews/2026-11-18-checked-appearance-input.md) retains
GLB32's nominal increases and IQRs without claiming equivalence.

Two complete original110 rounds pass all oracles but retain the same three major
timing breaches. All five RSS ratios pass3. Retain the actual invariant/deletion
improvement, with no stable speedup or isolated heap-saving claim. All605 runtime
and1,070 qualification inputs remain unchanged; the parent goal is unfinished.
