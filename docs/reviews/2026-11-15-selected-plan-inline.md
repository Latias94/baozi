# A single Selected-plan inlining decision does not explain the preparation gain

The ordinary-source contrast for the private `GeometrySelectionPlan::try_new` constructor
has zero repeated gains and zero repeated regressions in two reversed rounds over the
existing twenty-four memory paths. Retire the sole `#[inline(always)]` annotation. The
maintained production source again matches `ae3b62d` byte for byte; release flags are unchanged.

The [previous profile-guided counterfactual](2026-11-15-profile-guided-counterfactual.md)
inlines this constructor and improves small OBJ preparation, but changes many other compiler
decisions. This isolated treatment tests only the observed constructor decision, without
changing its algorithm, actions, capacities, checks, errors or ownership behavior. It does
not price the planning work or refute the combined profile result.

Build with Rust 1.95.0, O3/ThinLTO/CGU1/System/unwind at the established absolute isolated
source path. The reference binary is SHA-256
`d305deab29c3732b19380c958d2aed716a4d28fc9c061aa48bac1eb501638266`,
5,681,632 bytes. The candidate is
`f6ea96a9c468e7c5c2442870e7aeea66c3df49bc841ec5b0445a617ff6c70e30`,
5,682,592 bytes. Exactly one of the 880 frozen release inputs differs.

Linked inspection confirms the constructor body is folded into `materialize_request`:
the separate 11,224-byte body disappears and the caller's next-symbol span changes
17,372 to 18,544 bytes. A separate 396-byte constructor closure remains. The first
inspection assertion incorrectly treats that closure as the constructor and reports an
error, while the shell proceeds to collection. A corrected exact-body matcher confirms
the intended treatment without changing or rebuilding the candidate. Preserve both the
initial error and the explicit correction receipt; neither is a product behavior failure.

Every path/engine retains twenty fresh children after three excluded children. Round one
runs reference then candidate; round two reverses them. All original analytical and
precision oracles pass. All forty-eight pairs, their IQRs and each observation's own
Assimp values are in the [export](2026-11-15-selected-plan-inline.csv).

Values below are microseconds, round one / round two.

| Memory endpoint | Ordinary reference | One inline hint |
| --- | ---: | ---: |
| OBJ1 Prepare | 37.7920 / 40.0835 | 38.3545 / 38.9380 |
| Repeated16384 Prepare | 577.7710 / 549.7290 | 556.0000 / 566.1040 |
| Grid128 Import | 9,885.7705 / 9,975.5205 | 9,900.6245 / 9,829.4165 |

No path's improvement or regression exceeds both variants' IQRs in both rounds. Save the
owned patch and decision receipt, verify the frozen candidate source, reverse only that
one reviewed hunk, and verify the file equals HEAD. No broad source restoration or
compiler-hint sweep is performed. No additional behavior tests are needed for this
removed annotation; complete endpoint oracles qualify the experiment. The ordinary
110-path/RSS qualification and unfinished parent goal are unchanged.

Machine-local `selected-plan-inline-20261115-*` artifacts retain source inputs, build,
linked treatment correction, all raw observations, reconciled pairs and the retired patch.
