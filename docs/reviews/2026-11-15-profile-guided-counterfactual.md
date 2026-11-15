# Compiler profile decisions materially affect the remaining import and preparation costs

With exactly the same production source and checks, one profile-guided executable improves ten
of twenty-four held-out paths in both rounds and regresses one. Small OBJ Prepare changes from
40.3540 / 38.5205 us to 22.6870 / 19.3330 us. Grid128 Import changes from
10.655521 / 10.508896 ms to 8.328354 / 8.354917 ms. These differences exceed both variants' IQRs
in both rounds. Compiler decisions are therefore a demonstrated contributor worth investigating
before another broad source-protocol rewrite.

This is a compiler counterfactual, not an adopted release configuration or a completed performance
goal. It does not remove semantic work, isolate code-page cost, or prove that binary size explains
elapsed time. Large repeated OBJ Prepare becomes slower. The ordinary runtime remains `ae3b62d`;
the [current complete ordinary qualification](2026-11-15-closed-appearance-values.md) is unchanged.

## One current source, one separate training set

Both executables match all 880 current production/consumer release input hashes at documentation
HEAD `60484a9`, whose runtime source is `ae3b62d`. Build at the same absolute isolated
`unique-domains-source` path, Rust 1.95.0 / LLVM 22.1.2, O3/ThinLTO/CGU1/System/unwind. The only
new compiler options are an instrumented `-Cprofile-generate=<directory>` build and a subsequent
noninstrumented `-Cprofile-use=<merged profile>` build. The maintained source, endpoints, control,
budget and ownership algorithms are not edited. Installed matching `llvm-profdata` performs the merge.

The eight training inputs are two separate generated missing-normal OBJs with seven/thirteen faces,
Assimp's OBJ spider, binary/ASCII STL spiders, its binary PLY cube, and the vendored BoxTextured
and BoxInterleaved glTF fixtures. Every primary input hash differs from every original comparison
case file. Dependent OBJ/glTF inputs use the actual file route; exact-primary binary models also
use memory. Train complete Pipeline calls, four calls per model. All thirty-two instrumented calls
match their ordinary baseline in every summary field except time. Record source/dependency hashes
and all child output. The original fourteen-case qualification corpus is never used for training.

Before any profile build, the preflight correctly rejects polygon-only box/ASCII PLY requests at
the triangle-preparation boundary and memory-only glTF requests with external dependencies.
Preserve those rejection responses, then select triangle inputs and the file route for dependencies.
No product behavior is changed to accommodate the training set.

The first profile collector incorrectly expects thirty-two total raw files and stops before merging.
Cargo's instrumented build scripts additionally produced fourteen default raw profiles. All
thirty-two explicitly named consumer profiles and matching calls had already finished. A bounded
resume merges only `case-*.profraw`; the build-script files and initial failure explanation remain
recorded. Training is not rerun. Profile merge and both builds report no warnings. Each builder
finally restores only its owned isolated overlay to the exact original hashes; main source is untouched.

Reference SHA-256 is `d305deab29c3732b19380c958d2aed716a4d28fc9c061aa48bac1eb501638266`,
5,681,632 bytes. Instrumented executable SHA-256 is
`06063b9211bb8add49dd4b8eb6b29872d6267775d077be27c29e51256e6b450a`, 9,463,440 bytes;
its timings are never compared. Profile-use executable SHA-256 is
`0efb384c726101c8b9c2c963ea994e420f91d165cf8f2f8416804e92213357a0`, 5,266,736 bytes.
The smaller file is an observation, not an executed-working-set or fault measurement.

## Held-out complete endpoints

Use the existing eight-case / twenty-four memory Import, Prepare and Pipeline controls from the
original corpus, without altering the comparator. Every path/engine retains twenty fresh children
after three excluded children. Round one runs ordinary then profile-use; round two reverses them.
All agents and Cargo are closed during collection. Full analytical and precision oracles pass.
Assimp remains pinned to 6.0.6 with the unchanged F32/F64 controls.

Values below are microseconds, round one / round two. Assimp belongs to the profile-use observation,
not a shared denominator borrowed from another round. All forty-eight pairs, including IQRs and
the ordinary variant's own Assimp values, are in the [export](2026-11-15-profile-guided-counterfactual.csv).

| Memory endpoint | Ordinary | Profile-use | Assimp with profile-use | Profile-use / Assimp |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare | 40.3540 / 38.5205 | 22.6870 / 19.3330 | 5.5210 / 5.2080 | 4.1092 / 3.7122 |
| Repeated16384 Import | 2,588.3125 / 2,515.0620 | 1,942.6255 / 1,932.5620 | 2,551.1250 / 2,496.4795 | 0.7615 / 0.7741 |
| Repeated16384 Prepare | 580.8125 / 583.6245 | 633.4375 / 612.6045 | 547.5000 / 543.2500 | 1.1570 / 1.1277 |
| Grid128 Import | 10,655.5210 / 10,508.8960 | 8,328.3540 / 8,354.9165 | 7,942.7085 / 7,851.3955 | 1.0486 / 1.0641 |
| GLB32 Import | 320.8125 / 303.4790 | 202.0000 / 212.6465 | 143.9580 / 144.8745 | 1.4032 / 1.4678 |
| STL1 Import | 85.3955 / 81.0625 | 55.3755 / 59.2080 | 15.3955 / 15.5000 | 3.5969 / 3.8199 |

OBJ1 Prepare deltas are -17.6670 / -19.1875 us, beyond ordinary IQRs 10.6875 / 9.96825 and
profile-use IQRs 5.07225 / 7.2400. Grid Import deltas are -2,327.1670 / -2,153.9795 us, beyond
ordinary IQRs 254.8120 / 355.33325 and profile-use IQRs 327.82325 / 379.7700.

The repeated regression is Repeated16384 Prepare: +52.6250 / +28.9800 us, beyond ordinary
IQRs 15.47925 / 26.4370 and profile-use IQRs 20.76075 / 27.16575. Do not tune the training profile
after seeing that held-out result. STL1's nominal reductions do not exceed both IQRs twice,
so they are not one of the ten stable gains. Even the profiled small endpoints remain well
above Assimp; no 110-path or RSS qualification is performed for this diagnostic.

## What linked inspection can and cannot establish

Matched Import function symbols have different generated bodies. In this artifact pair, OBJ
Parse's next-symbol span grows from 18,200 to 52,916 bytes; TextInputLines::next grows from
1,452 to 9,940 bytes. Charge remains near 2 KiB. Bounded disassembly shows additional inlined
service/error-handling code in the larger bodies, rather than a general disappearance of
checks. These static spans include compiler organization and alignment; they are not dynamic
instruction counts or hot-page sizes. More inline code can coexist with faster execution and
a smaller total file. A generic instruction-footprint explanation is therefore insufficient.

A separate bounded review completes three Selected/Core function families with zero ordinary
source candidates. The standalone GeometrySelectionPlan constructor is inlined into transaction
materialization; its planning responsibilities remain. Writer's existing-attribute branch becomes
entry fallthrough, while actual output capacities and mapping cursor checks remain. Its attribute
body grows from 9,160 to 16,260 bytes. Writer's main loop changes bounds-check arrangement rather
than simply deleting checks. These differences do not isolate the small Prepare gain or large
Prepare regression. Neither broad `inline(always)` annotations nor another erased control backend
is selected from them.

Import's matched Parse body loses five direct resolver call sites and eight float-parser call
sites through inlining. This prompts a separately scoped ordinary-source test of OBJ's private
literal-length helpers: their local comparison also calls the general session terminal preflight
for each already admitted numeric component. The candidate keeps the public service and actual
admission boundaries unchanged. It is not an explanation for the separately timed OBJ Prepare gain.

That two-file source candidate is implemented and retired after its own ordinary comparison.
All 197 OBJ tests and strict all-target/all-feature Clippy pass; the existing length-limit test
is temporarily expanded to real 128/129-byte numeric and 386/387-byte reference boundaries,
including both exact-limit successful imports. Two reversed rounds over the six original OBJ
memory Import/Pipeline paths find zero repeated gains and zero repeated regressions. In
microseconds, Repeated16384 Import is 2,585.8750 -> 2,381.4375 and
2,596.9170 -> 2,398.8545; the second reduction is below the baseline IQR of 207.42725 us.
Grid Import is 10,625.3745 -> 10,464.1665 and 10,402.7085 -> 10,281.0625, below both IQRs.
The [twelve-row ordinary export](2026-11-15-obj-literal-boundary-paired.csv) retains every value.
After verifying the frozen candidate hashes, save the source patch and reverse only its two
owned diffs; both paths match HEAD byte-for-byte. The temporary test expansion is removed with
the candidate, and no local terminal-policy exception remains. This negative result prevents
attributing the compiler-profile gain to that particular source-level explanation.

Machine-local `pgo-locality-20261115-*` artifacts retain profile training, source hashes,
compiler commands, both binaries, raw held-out observations, reconciled pairs and bounded
Import disassembly. The profile experiment ends after this one training/build and two rounds.
Production source, release flags and ordinary qualification remain unchanged. Its concrete
contribution is a new causal counterfactual that changes where the next source investigation
should look; it is not a substitute for making the library's ordinary path simpler and faster.
