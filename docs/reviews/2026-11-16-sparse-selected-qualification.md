# Current sparse-selected source: complete qualification

Runtime `89ff7ea98b62e004aba65b5bc2bcb3dc705368b3`, normal executable
`defaeee1522a2d946cd1a1f9649fa12a3dff21183f909392152513abf578ce7b`,
passes every original model/precision oracle in two complete 110-path rounds.
The same three identities exceed 3x in both: OBJ1 Prepare file/memory and STL1
Import memory. Five same-method whole-child RSS cases pass 3x. New actual
archives and independent consumers pass. The parent performance goal and 1.2x
aspiration remain unachieved.

The separate [source comparison](2026-11-16-sparse-selected-publication.md)
confirms the shared sparse-batch representation improvement at 8,192 primitives;
it does not explain the tiny changed-Prepare first-call difference. Current
complete qualification below is an absolute comparison, not a paired delta
against a different date's qualification.

## Original timing and remaining gap

Use all fourteen original cases/110 paths, twenty retained fresh children per
engine/path after three excluded warmups, original engine alternation,
endpoint clocks, fields, normal policy, billion-unit allowance and F32/F64
oracles. Keep Rust 1.95.0 O3/ThinLTO/CGU1/System/unwind and Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. All agents, builds, tests and
recorders end before serial timing/RSS. Verify source and binary hashes before
and after collection. No prewarming or compiler/profile change is introduced.

The [220-row export](2026-11-16-sparse-selected-complete.csv) retains all
absolute medians, IQRs and ratios. Selected medians follow, microseconds:

| Endpoint | Baozi R1 / R2 | Assimp R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare file | 34.1460 / 33.8540 | 4.9165 / 5.3960 | 6.945 / 6.274 |
| OBJ1 Prepare memory | 36.7500 / 35.4585 | 5.2915 / 5.3335 | 6.945 / 6.648 |
| STL1 Import memory | 87.5830 / 72.6460 | 16.1040 / 16.3540 | 5.439 / 4.442 |
| STL1 Pipeline memory | 113.5835 / 117.7920 | 37.9790 / 39.2915 | 2.991 / 2.998 |
| GLB32 Import memory | 315.5005 / 323.7705 | 166.3750 / 159.8335 | 1.896 / 2.026 |
| Grid128 Pipeline memory | 10,265.0000 / 10,295.3750 | 8,628.2500 / 8,698.6040 | 1.190 / 1.184 |
| OBJ16384 Import memory | 2,268.2495 / 2,433.3330 | 2,419.8960 / 2,528.3545 | 0.937 / 0.962 |

Rounds one/two have six/three paths above 3x, with three repeating. The three
additional round-one cases are STL1 Extract file (1.6045/0.5205 us), STL1
Extract memory (1.4585/0.4380 us) and PLY triangle1 Extract file
(1.5625/0.5205 us). Keep them in the failed per-round acceptance; do not discard
them because they do not repeat. Above 1.2x there are 43/41 paths, 41 repeating.
The two reversed source-to-source 32-path comparisons have zero qualifying
gains/regressions. IQR is spread, not a confidence interval or an equivalence
test. Neither observation licenses claiming the tiny endpoints are repaired.

## Whole-child memory

After timing, use the unchanged five pipeline/memory cases, three fresh children
per engine/case and Darwin `/usr/bin/time -l` for both. All original oracles
pass. The [five-row export](2026-11-16-sparse-selected-rss.csv) includes byte
medians and IQRs. These are whole-child peaks, separate from the sparse
operation's metered storage facts.

| Case | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.0938 | 25.6250 | 0.589 |
| Grid128 | 24.3906 | 36.2813 | 0.672 |
| GLB32 | 4.7813 | 2.9219 | 1.636 |
| PLY F64 neighbors | 3.6875 | 4.2656 | 0.864 |
| STL1024 | 3.7656 | 2.6875 | 1.401 |

All five pass 3x. GLB32 and STL1024 remain above 1.2x. These absolute
measurements do not independently attribute an RSS reduction to the source
change or identify heap-only ownership costs.

## Committed source, behavior and actual packages

All 939 qualification inputs and all 1,013 isolated comparison inputs match
committed 89ff7ea9 bytes. Normal executable identity and source association
remain exact across the precommit measurements and commit. Its implementation
report retains final refined workspace 2,904/six skips, strict workspace
all-target/all-feature Clippy, Assets 145/one skip, Scene ten, fuzz sixteen and
fmt, plus the earlier same-public-interface 29 doctests/all fuzz binary checks
and the subsequent refinement's focused/full checks. It keeps actual failed
assertions and corrections rather than relabelling earlier executions.

Current offline package rehearsal creates **ten actual Cargo archives**. Their
member sets and bytes match **443 Rust source members**, including both new
publication-module files. Twelve feature consumer configurations build and
execute against the extracted packages. The independent external-format suite
passes eight and direct glTF conformance passes eight with its existing
export-only ignore. This is current artifact-consumer execution, not workspace
feature unification, compile-only checking or historical archive substitution.
No registry upload, package publication, push or PR occurs.

The bounded product completion audit found no concrete missing runtime
capability in the admitted format-depth/extension slices. Its remaining stale
onboarding work identifier was corrected, then deliberately migrated with all
active consumers to v37. Current consumers retain exact domains/precision,
source identity, explicit preparation and owned detached output. This does not
claim every dialect or deferred format feature. R10 and the performance portion
of U9 remain open under the original criteria.

Local `sparse-selected-publication-dense-20261116-*` retains exact normal
build/source association, two-source observations, public scaling, complete
timing and RSS. `sparse-selected-publication-final-20261116-*` retains the
committed freeze, package rehearsal, exact archive-member verification and
combined qualification receipt. All jobs are terminal and all agents closed.
