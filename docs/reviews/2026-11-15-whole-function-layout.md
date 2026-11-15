# A fixed whole-function order does not supply a stable ordinary repair

One linker-only layout treatment has zero repeated gains and zero repeated regressions in
two reversed rounds over the existing twenty-four memory endpoints. Its actual order applies,
and `__text` stays exactly 4,126,012 bytes in both executables. Retire this diagnostic order;
no release configuration, production code or training profile changes.

The [endpoint VM observation](2026-11-15-first-use-vm.md) identifies predominantly external
new resident memory, while [PGO](2026-11-15-profile-guided-counterfactual.md) changes layout,
inlining and other compiler decisions together. This contrast tests only one reproducible
whole-function placement using the same separate eight-model/thirty-two-call profile. No
original fourteen-case comparison input trained that profile, and no ordering is selected or
revised from its held-out timing. A neutral treatment does not prove that every layout has
zero effect or refute the external-memory observation.

Freeze all 880 current release inputs at runtime `d7f2322`. First reproduce ordinary SHA-256
`5951a16c761b0432c682cf57fc026e02bc2eef3e8c83a26203c18016f2f8c9ef` exactly at the established
absolute isolated path. Rust1.95/LLVM22.1.2 retains O3/ThinLTO/CGU1/System/unwind. Then add only
`-C link-arg=-Wl,-order_file,<fixed file>` to the actual consumer link, without profile-use.
Candidate SHA-256 is `43e33f652b46fdf3bbb1a42143de6885575ed5d99b4d69dc6abc61d531676c01`.
Whole-file size changes 5,681,392 to 5,681,440 bytes despite equal text bytes. Both builds
have zero warnings, and the owned isolated copy is restored exactly; main source is untouched.

Instrumentation-profile JSON output is unsupported in the installed LLVM tool. Preserve
that failed query, use its ordinary full text counters, and do not treat covered-name output
as block counts. Match exact existing mangled symbols only, strip the instrumentation module
prefix, score by original maximum block count and sort descending with lexical ties. This
finds 1,272 hot symbols from 1,936 unique covered names. Matched maximum-count weight is 52.45%
of all unique profile weights; that is not dynamic endpoint coverage. Inlined/absent bodies
and unmatched names remain outside the ordering, without guessed name matching or retraining.

All 1,272 requested symbols remain in the candidate. Their adjacent requested-order fraction
changes 67.98% to 99.92%. The selected Prepare execution, Import session and edit materialization
bodies keep respectively 5,394/8,602/4,343 non-NOP instruction mnemonics in the same sequence,
and unchanged 21,576/34,408/17,372-byte next-symbol spans. These are bounded shape checks, not
a full proof that every encoded instruction is identical: relocations, padding and link
relaxation can differ. Source algorithms and ordinary code-generation flags remain fixed.

Use the unchanged comparison runner, original analytical/precision oracles, twenty retained
fresh children after three excluded children per path/engine, reference/candidate then
candidate/reference. All four twenty-four-path reports pass. The [48-row export](2026-11-15-whole-function-layout.csv)
keeps each control/treatment median and IQR plus its own Assimp observation. Values below
are microseconds, round one / round two.

| Memory endpoint | Ordinary control | Fixed function order |
| --- | ---: | ---: |
| OBJ1 Prepare | 38.7710 / 37.2500 | 27.1455 / 29.4375 |
| Grid128 Import | 10,475.6250 / 10,400.7290 | 10,361.3125 / 10,322.6875 |
| STL1 Import | 86.7295 / 78.1455 | 95.0210 / 96.8335 |

OBJ1 Prepare nominally falls 11.6255 / 7.8125 us. Its first delta is below candidate IQR 12.41625 us;
its second is below control/treatment IQRs 8.5415 / 9.39575 us. It therefore fails the repeated
ordinary improvement rule. No path has a same-direction change exceeding both IQRs in both
rounds. Do not use nominal differences to retain the order, open a second ordering, claim a
compiler-wide cure, or replace current complete qualification. No additional VM/RSS/full110
campaign follows this neutral diagnostic. Ordinary source, package and final-goal evidence
remain at d7f2322, with the same four repeated small timing breaches.

Machine-local `link-layout-20261115-*` retains the fixed profile extraction/order, all source
and binary hashes, exact ordinary control, linked shape checks, raw observations and pairs.
The next source question must identify an actual success/failure responsibility boundary,
rather than another compiler-layout sweep.
