# Actual storage admission without a private-layout byte quota

Core no longer imposes a second Scene-size quota computed from target-ABI
headers and initialized element lengths. Import's physical output/live budgets,
Postprocess's storage budget and per-field capacity/work admission remain.
Logical entities, references, payload cells, metadata bounds and original-source
qualification remain separate responsibilities.

## Product decision and deletion

This deliberately withdraws a policy, rather than replacing it with an equivalent
physical counter. The bounded necessity review found initialized representation
and allocated capacity to be different quantities; that conclusion stands.
The user authorized reassessing accounting and making pre-release breaking
changes. An additional application limit coupled to private header layout does
not justify seven sets of formulas, cached totals, aggregate subtraction and
error projection beside the actual physical budget.

Remove `SceneValidationLimits::with_max_canonical_bytes`, its getter, field and
default; seven domains' initialized-byte calculations and limit variants; their
aggregate metric/remainder; the public `SceneValidationLimit::CanonicalBytes`;
and Import/Postprocess's extra policy translation. No ignored option, alias,
fallback implementation or replacement proof protocol remains.

Geometry's byte-only owner traversal is also removed. Remaining actions describe
actual shape/name/attribute/source work. Typed Postprocess edits do not call
fresh `GeometryConstruction::measure`, so this change does not revise their
v37 accounting identifier. Inline empty domains no longer face a synthetic
header-only byte refusal; this cut does not claim to remove every empty-domain
allocation or control action.

The former promise that a known complete-Geometry initialized-byte refusal
precedes every field callback is withdrawn with the policy. Each real field
still admits its complete capacity/work envelope before its own first callback.
Earlier admitted fields may complete before a later physical refusal; pending
ownership then releases without publication. Source width, cardinality,
selector/projection products and actual capacity-shape checks remain.

## Correctness and review

The bounded production review covers all 24 changed production files and reports
no actionable finding. It does not replace execution. Initial library checks
pass. The first affected run passes 1,798 tests and fails one newly expanded
physical-budget assertion: the test compared successful reconciled live bytes
with the pre-allocation capacity envelope. These are not necessarily equal.
No production change was made for this failure.

The corrected existing fixture obtains the actual envelope from its existing
work-refusal branch. It succeeds at exactly that physical ceiling and returns
the precise original `LedgerCause::LimitExceeded` at one byte less, with zero
source calls, allocations, attempted/consumed work, publication or outstanding
reservations in that refusal. The targeted rerun passes. Original work-boundary,
source-value, callback-count and cleanup assertions remain. Three tests devoted
solely to the retired policy are removed; remaining multi-contract fixtures
retain their other assertions.

Final current-source validation passes all 2,904 workspace tests with six
existing skips, all 29 doctests, strict all-target/all-feature workspace Clippy,
independent Assets 145 tests/one skip, Scene ten tests, fuzz library sixteen
tests and every fuzz binary check. Formatting and diff checks pass. All 941
frozen qualification inputs remain unchanged.

## Ordinary comparison

Rebuild exact committed counts-only control `20305d6c` and the candidate at the
same absolute isolated source path, using the normal Rust 1.95.0
O3/ThinLTO/one-codegen-unit/System/unwind recipe. Restore only that isolated
overlay after each build and verify that production inputs did not change.
The historical `5221bb03` executable is not relabelled as this control.

Use eight original cases/four memory endpoints, twenty retained fresh children
per engine after three excluded warmups. Reverse reference/candidate order in
round two. Preserve the original fields, clocks, precision/model oracles,
billion-unit allowance and Assimp 6.0.6 pin. End every agent, toolchain and trace
before collection. Report all medians and IQRs, with contemporaneous Assimp
values. The prespecified qualifying screen requires the same direction in both
rounds, at least one microsecond and a difference greater than both IQRs in
each round; IQR is not a confidence interval.

The rebuilt control is SHA-256
`caacefe50cecfdd91117a0325c128eecc627111b42dcfc15fedda04961435a0b`,
5,428,752 bytes. The candidate is
`f93af958a7a31b34531eda1aa2426c1ee01db1db4d0c5a041975e98a62bd2fb6`,
5,409,840 bytes. The whole file is 18,912 bytes smaller; that is not a measure
of executed code, faults or elapsed savings. Each build restores all 1,011
original isolated inputs and verifies all 1,013 current production build inputs.

All four ordinary collections pass their original oracles. The
[64-row export](2026-11-17-retire-layout-byte-quota.csv) keeps all medians,
IQRs, ratios and contemporary Assimp measurements. Selected medians,
microseconds:

| Memory endpoint | Counts-only control R1 / R2 | Candidate R1 / R2 | Assimp with candidate R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 31.9585 / 32.1670 | 32.9585 / 33.0840 | 5.0420 / 5.1460 |
| STL1 Import | 68.5625 / 68.9165 | 60.1250 / 68.0210 | 14.7710 / 14.6040 |
| STL1024 Import | 81.4580 / 88.4585 | 74.6665 / 77.3960 | 37.8335 / 35.6670 |
| OBJ16384 Import | 2,300.7295 / 2,456.7080 | 2,422.3960 / 2,365.4785 | 2,550.7290 / 2,419.2085 |
| Grid128 Import | 10,321.6455 / 10,347.1875 | 10,194.5000 / 10,184.5420 | 7,770.1665 / 7,823.8545 |
| GLB32 Import | 312.1045 / 310.8125 | 296.3545 / 300.7500 | 153.4170 / 165.4375 |

There are **zero qualifying gains and zero qualifying regressions**. Retain
nominal differences: GLB32 Import decreases by 15.7500 / 10.0625 microseconds,
but neither exceeds both collections' IQRs; STL1 Import decreases by 8.4375 /
0.8955 microseconds, also failing the screen. Large OBJ Import increases by
121.6665 microseconds in round one and decreases by 91.2295 in round two.
Do not select the favorable round or describe these data as equivalence.

Keep the complete deletion for the product decision declared before
implementation and measurement. Actual storage admission, source/logical
obligations and all executed correctness checks pass, with no qualifying
repeated regression. This evidence supplies no new principal latency root.

The separate bounded empty-domain ownership review finds no new dynamic owner:
Animation and Deformation already use inline zero-capacity Vec storage, with
geometry-bounded implicit defaults and complete read/edit/drop behavior. Do
not retry the retired build-only empty fastpath. This review ran no tests or
measurements and makes no savings claim.

Machine-local `layout-byte-quota-20261117-*` retains the initial red test,
corrected targeted result, final nine checks, reviewed production fingerprint,
941-input qualification freeze, exact control/candidate source and build
manifests, isolated restoration receipts and four original ordinary reports.
This paired comparison does not replace the complete-110/RSS/actual-archive
qualification at [971c3f05](2026-11-17-inline-factory-qualification.md).
Qualify the final current source separately; the original parent goal remains
active with the known small-call failures and the 1.2x aspiration unachieved.
