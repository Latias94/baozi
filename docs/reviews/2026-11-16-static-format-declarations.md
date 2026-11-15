# Keep literal format declarations in their original storage

Baozi's four first-party formats now retain checked constant declarations instead of rebuilding
the same owned strings, normalized lists and capability/dependency trees for every new importer.
External formats can use the same declaration interface, while the existing dynamic builder
continues to support metadata owned at runtime. Registry publication/retry, callback containment,
poisoning, default compilation and request layering remain unchanged.

This repairs a concrete interface problem identified by the
[registration observation](2026-11-16-format-registration-cost.md): fixed literal declarations
were required to pass through a dynamic construction product on every call. Assimp 6.0.6's
STL/OBJ/PLY/glTF loaders return their immutable `aiImporterDesc` declarations directly. Baozi
adopts that ownership principle without adding a builtin-only path or removing the declaration
rules that independent formats rely on.

Two reversed comparisons of 32 original memory paths establish **one repeated gain and zero
repeated regressions**. GLB32 Extract returns from 7.3125/7.5210 to 5.7920/5.7290 us, near the
contemporary Assimp 5.8750/5.8540 us. There is no extraction-algorithm change, so this observation
does not identify the execution cause of its earlier regression. Ordinary small Prepare and
Pipeline decreases remain within dispersion. The main Import/Prepare gap remains unresolved.

## One descriptor interface, two real storage needs

`FormatDescriptor::from_static(&'static StaticFormatDescriptor)` is a checked const constructor.
The declaration contains static strings/slices and existing typed identities, dependency roles
and text-profile values. Literal lists must already be in unique canonical order. Const checks
enforce grammar, limits, duplicates, required fields and profile compatibility. Invalid literal
claims cannot become a descriptor. Each first-party format defines one constant descriptor;
its existing `Format::descriptor` callback returns a clone of that static-reference value.

The private representation distinguishes the original static declaration from an owned
descriptor held inline. Dynamic construction still consumes and normalizes caller-owned data,
with the same detailed errors and field ordering. It acquires no additional Box around its
metadata. Readers borrow their actual backing, keep exact iterator lengths and stable order,
and compare descriptor values independently of their storage representation. Capability and
dependency lookups use the validated static order or the existing owned map, respectively.

Format and dependency-role IDs retain their existing fixed 64-byte representation and original
distinct grammars. New const literal construction uses those same byte predicates; it introduces
neither ID allocation nor authority. `TextProfile::from_static` checks the original nonempty
sets, required rejection mode and recovery constraints, sharing field predicates with the
dynamic builder. Text hard caps keep their exact values. Unicode controls, media grammar and
documentation paths preserve the original dynamic rejection meaning.

This change does not cache a registry, move defaults to registration, select a parser by trusted
hint, add a proof/validation mode, or alter a format's parse/storage path. Runtime extension
metadata remains supported. A consuming `freeze(self)` was considered separately but not selected:
it would remove real repeated-publication and retry capabilities without evidence that those
owners dominate setup. The replaced first-party runtime metadata construction is removed.

## Original ordinary comparison

Both sources use the unchanged comparison caller, corpus, endpoint clocks and output/precision
validators. Rust is 1.95.0, opt-level 3, ThinLTO, one codegen unit, System allocator and unwind.
For each lane/engine exclude three fresh children, then retain twenty. Round 1 runs reference
then candidate; round 2 reverses that order. No agents, builds, tests or other samplers overlap
collection. Medians below are microseconds, with the two rounds kept separate.

| Memory path | Reference R1/R2 | Candidate R1/R2 | Candidate Assimp R1/R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 38.0835 / 39.1660 | 34.7495 / 35.5210 | 5.1455 / 5.2090 |
| GLB32 Extract | 7.3125 / 7.5210 | 5.7920 / 5.7290 | 5.8750 / 5.8540 |
| STL1 Pipeline | 135.3540 / 121.8125 | 120.0210 / 115.4790 | 35.7085 / 38.3120 |

The [64-row export](2026-11-16-static-format-declarations-memory.csv) includes all lanes,
reference/candidate/contemporary Assimp medians and IQRs, absolute deltas and decisions. The
GLB32 extraction improvement exceeds both sources' IQRs in both rounds. OBJ1 Prepare and STL1
Pipeline do not, despite lower medians in both rounds. They are not counted as stable gains.
The earlier OBJ16384 extraction tradeoff remains around 53 us, with no new repeated regression.

## Reobserve setup within complete Pipeline calls

Reuse the [same-call caller](2026-11-16-pipeline-call-boundaries.md) on this source, with the
same Rust overlay, output validation and original native diagnostic binary. Two reversed
STL1/STL1024 rounds again retain twenty fresh children after three exclusions per case/engine.
All 184 diagnostic children plus four plain controls preserve original non-time outputs and
exact per-child interval sums. No worker, build, test or other sampler overlaps collection.

| STL1 diagnostic interval | Baozi R1/R2, us | Assimp R1/R2, us |
| --- | ---: | ---: |
| Whole Pipeline | 126.2085 / 117.9795 | 35.3750 / 34.1045 |
| Setup | 25.6250 / 23.1255 | 12.8750 / 12.3960 |
| Import | 93.3330 / 88.1040 | 15.0415 / 14.6045 |
| Prepare | 0.6875 / 0.5835 | 0.2500 / 0.2920 |
| Extract | 1.6045 / 1.4795 | 0.4795 / 0.4790 |
| Cleanup | 5.0415 / 4.9795 | 6.8750 / 6.4375 |

The prior source's corresponding setup observation was 37.1665/33.7920 us, with its own
contemporary Assimp 14.5210/13.4580. The new diagnostic is consistent with less setup work;
its code, data and execution context changed, so subtracting those medians is not an isolated
declaration price or an ordinary saving. The 16.333/16.376-us descriptor-hook observation
also remains a locating interval, not a predicted improvement. Component medians need not
sum to the outer median even though each child's intervals sum exactly.

The [56-row same-call export](2026-11-16-static-format-declarations-pipeline.csv) preserves
all intervals and their IQRs. On this source, setup still has a difference and the much larger
Import interval remains. The observation does not support another cleanup rewrite or identify
the remaining Import execution cause. It does not replace ordinary qualification.

## Complete current-source qualification

Both final ordinary rounds cover all original 14 cases and 110 paths. They have 43/44 paths
above Assimp 1.2x and four above 3x in each round. The same four remain: OBJ1 Prepare for
file/memory and STL1 memory Import/Pipeline. The original goal remains active. Relative counts
alone do not show whether a design change improved a particular endpoint; absolute values and
the paired source comparison remain necessary.

| Final memory path | Baozi R1/R2, us | Assimp R1/R2, us |
| --- | ---: | ---: |
| OBJ1 Prepare | 35.7290 / 37.5210 | 5.4585 / 5.5205 |
| STL1 Import | 89.5210 / 92.2500 | 15.4585 / 16.2085 |
| STL1 Pipeline | 125.2295 / 119.8330 | 40.0210 / 37.7295 |
| Grid128 Pipeline | 10517.7295 / 10748.1455 | 8565.2290 / 8610.2085 |
| GLB32 Import | 344.5835 / 355.3545 | 157.8330 / 166.2290 |
| GLB32 Extract | 5.7295 / 5.8125 | 5.9795 / 6.2710 |
| OBJ16384 Extract | 52.8330 / 54.3540 | 184.5000 / 188.1045 |

The [220-row export](2026-11-16-static-format-declarations-complete.csv) retains all medians,
IQRs and ratios. GLB32 Extract's paired improvement also appears in this full observation;
the historical OBJ16384 extraction difference remains unresolved. Neither observation changes
the Import/Prepare priorities or proves a particular compiler/runtime cause.

Five unchanged same-method Darwin whole-child RSS cases all remain below the original 3x
ceiling. Their peaks include loader, runtime, allocator, Scene and detached output. GLB32 and
STL1024 still exceed the user's 1.2x aspiration. The
[RSS export](2026-11-16-static-format-declarations-rss.csv) retains exact median bytes.

| RSS case | Baozi median, bytes | Assimp median, bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15892480 | 26853376 | 0.592 |
| Grid128 | 25640960 | 38043648 | 0.674 |
| GLB32 | 5095424 | 3047424 | 1.672 |
| PLY F64 neighbors | 3981312 | 4456448 | 0.893 |
| STL1024 | 4063232 | 2818048 | 1.442 |

## Validation and executable identity

Workspace has 2,901 passes/six skips; all 29 doctests, 56 related descriptor/registry/text tests,
strict workspace/Assets/Scene Clippy, fmt/diff, Assets 145/one skip, Scene ten and fuzz 16 plus
all binaries pass. The bounded source review finds no confirmed correctness defect, including
static/dynamic value equality and iterator lengths, dynamic error precedence, Unicode control
handling, exact first-party claims and true static borrowing. It ran no builds or measurements.

Initial all-target compilation found a temporary role-array lifetime in the new const test
fixture; a named constant fixes that fixture without changing production checks. Strict Clippy
then identified the private static/owned enum size difference. A documented local lint exception
retains inline owned metadata rather than adding a second allocation after registry ownership.
The original failed receipts remain. Rust 1.95 accepts every real first-party const declaration.

Ten actual package archives contain all 441 Rust source members with exact frozen bytes. Twelve
independent feature builds/executions pass, as do eight independent format tests and eight
glTF conformance tests/one skip. All 937 frozen source inputs match after qualification.

Reference is the qualified resource-facts source `3d9b6139`, binary SHA-256
`8d3960331cce01e33fea16ffe4e08b0064aa39bba2deb3311759aa7d313d191f`.
Candidate is the owned declaration change over documentation commit `5ca64b61`, ordinary SHA-256
`4164028b113be25ab091cb2a8d225bb04a26e635100941184f5dd9196c14ae65`.
Its same-call diagnostic SHA-256 is
`b76163681bb91e17f993a40274d985f5de481847c02fd1d9199a955a0b31cb88`.
Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Machine-local `static-format-declarations-20261116-*` and
`static-declaration-pipeline-20261116-*` hold original children, receipts, build/source identity,
archive comparisons and the private diagnostic overlays. No diagnostic code remains in production.
