# Bind concrete Position triplets before independent normal generation

Status: implementation and full integrated qualification complete.
This change removes
real dispatch from the numeric loop, but its two ordinary rounds establish zero
repeated qualified timing gains. The reference is
`897d5524490d18a469fe94b8d3475148794a2e33`, the accepted profile-order cut.

## Representation fixed at the responsible boundary

The [previous binding](2026-11-13-borrowed-attribute-views.md) already borrows the
payload and logical count once. It retains a general `AttributeData` value inside
`BoundPositions`, so production `read()` still dispatches layout, source width and
three-lane eligibility and reconstructs scalar tuple ranges on every position.
Attribute-domain selection is already outside this loop.

For nonindexed dense-F32 input, select a borrowed `&[[f32; 3]]` view before
calling the existing generic normal kernel. Reuse the existing slice
`PositionSource` implementation in production. Binding checks only the constant
metadata needed to form the triplet view and agree with the existing logical
count; it scans and copies no values and allocates no storage.

The source still comes from the same immutable, qualified Scene payload.
Reads keep safe row access and exact F32-to-F64 widening. Source width remains
F32 even when replacing an authored F64 Normal and publishing F64 output.
The existing public precision test now also exercises that nonindexed case.
Indexed, sparse and F64 sources keep their real existing readers. They are
actual consumers, not compatibility paths.

The same kernel retains vertex bounds, identity canonicalization, determinants,
degeneracy behavior, rounded-output qualification, both output widths and original
control prefixes. Normal workspace allocation and final publication are unchanged.
There is no new public API, owner, cache, numerical policy, format branch or proof
mechanism. The existing preparation action contract remainsv26.

## Actual linked path

The ordinary reference executable is
`940e25bfcd462f4095d2a77ea153fdaa9b05aaeffb100fbfa94bf3a566a56d0e`.
Its general reader still has payload/lane/overflow/tuple branches. The candidate,
`1e2d52e5e384d8c9224c8857741c305d973218380b9bdde1978803c9573d6ecc`,
has a concrete eligible loop with direct12-byte-stride F32 loads and exact
scalar/vector widenings. Those row loads contain no `AttributeData` or lane
dispatch and make no call to `BoundPositions::read`.

The same loop retains three logical vertex checks, safe row checks, the identity
compare/swap network and three calls to the existing determinant. Generic-reader
calls remain in the separate actual fallback. This establishes the intended
responsibility cut, not elapsed-time savings.

The enclosing input function grows14416→18100bytes; the complete ordinary binary
grows6137680→6138208bytes, a528-byte increase. Both facts matter: this is not a
code-shrink claim. Read-only `nm` and address-bounded `llvm-objdump` receipts and
the before/after assembly are retained under
`dense-normal-triplets-linked-comparison.json` and
`dense-normal-triplets-static-gate.json`.

## Ordinary first price and independent controls

Both treatments use the unchanged ordinary public caller and clocks,
Rust1.95/O3/ThinLTO/one-codegen-unit/System/unwind and Assimp6.0.6 controls.
Every lane has20 retained fresh children after three excluded warmups. Two rounds
reverse treatment order. All analytic and precision checks pass; no Cargo,
sampler or other collector overlaps these observations.

| Supplemental lane | Reference us, R1/R2 | Candidate us, R1/R2 | Candidate's Assimp us, R1/R2 |
| --- | ---: | ---: | ---: |
| Nonindexed GLB32 Prepare | 42.1250 / 40.8330 | 44.2500 / 39.2295 | 7.3960 / 7.0205 |
| Nonindexed GLB1024 Prepare | 95.4170 / 98.9375 | 81.0420 / 77.2290 | 40.6875 / 40.5005 |
| Nonindexed GLB1024 Pipeline | 436.1040 / 410.4585 | 391.8125 / 410.2710 | 225.9790 / 217.2285 |

GLB1024 Prepare is nominally15.065/21.942% lower. Round one's14.375us difference
is below the candidate14.926us IQR; its reference IQR is12.21925us.
Round two's21.7085us difference exceeds both13.23/12.6565us IQRs.
Under the maintained two-round separation rule this is zero repeated gains,
not a qualified speedup. There is no repeated regression on the four primary
lanes. These original observations are retained without a retry until green.

The consistent direction, borderline first round, separated second round and
verified representation cut justify pricing the independent shapes before a
retention decision. Eight original indexed/unchanged OBJ/STL/GLB paths and four
many-small-mesh paths also complete two reversed rounds. They establish zero
repeated gains and zero repeated regressions. The original fourteen-case corpus
and timing gates do not change.

Keep the concrete binding as a bounded representation improvement, with its
extra code and zero qualified timing-win count disclosed. This follows the
user's architecture objective; it does not relax the measurement rule or count
the earlier profile-sort win twice. The
[eight primary rows](2026-11-14-dense-normal-triplets-nonindexed.csv),
[sixteen original control rows](2026-11-14-dense-normal-triplets-controls.csv) and
[eight many-mesh rows](2026-11-14-dense-normal-triplets-meshes.csv) preserve all
medians, IQRs and contemporaneous controls.

## Full qualification

All350 Postprocess all-feature tests pass with two existing skips in
run `5861cf99-c848-4c57-98c4-2c5a9ec2ea5b`. Strict affected all-target/all-feature
Clippy and formatting pass. The ordinary build and comparisons verify all611
runtime/consumer input hashes before and after use.

The final serial runner exits0. The all-feature workspace passes2902 tests with
six existing skips, run `e55eb932-d4e0-45dc-8c52-7b3bb44faf65`.
Assets145/one skip, independent Scene9 and fuzz-library16 pass. Strict workspace
and assets all-target/all-feature lint,29 doctests, all fuzz bins, and
root/assets/Scene/fuzz formatting pass. Strict Rust1.100 workspace-library
lint also passes; the ordinary timing baseline remains1.95.

All twelve offline package feature consumers execute successfully, along with
eight independent-format and eight glTF cases with one existing skip. Ten actual
archives match446 Rust source members. Final integrated verification records948
frozen source/manifest/script inputs, all unchanged after the run.

Both complete original fourteen-case/110-path rounds pass all maintained analytic
and precision checks. The [220-row export](2026-11-14-dense-normal-triplets-complete.csv)
retains every current median and IQR. These checkpoint prices do not replace the
separate source-treatment comparisons above:

| Original memory lane | Baozi us, R1/R2 | Assimp us, R1/R2 |
| --- | ---: | ---: |
| OBJ16384 Import | 2488.5420 / 2506.2710 | 2406.8335 / 2409.3125 |
| OBJ16384 Prepare | 576.9580 / 573.7500 | 517.8960 / 526.2295 |
| OBJ16384 Pipeline | 3224.7290 / 3208.9370 | 3354.0835 / 3270.0835 |
| OBJ1 Prepare | 41.2705 / 41.5835 | 4.6245 / 4.8540 |
| OBJ1 Extract | 2.6670 / 2.7085 | 0.6875 / 0.7500 |
| STL1 Import | 72.9375 / 79.8540 | 15.5000 / 13.9790 |
| GLB32 Import | 287.6670 / 321.9375 | 145.4375 / 136.5000 |
| GLB32 Pipeline | 370.5210 / 415.4580 | 165.8125 / 189.1250 |

Both rounds retain exactly the same16 historical paths above3x. The counts above
1.2x are42/44, with40 repeated identities. Different absolute checkpoint prices or
threshold counts do not establish a new source-treatment gain. The parent goal
remains active.

All five same-method Darwin whole-child RSS cases finish. Values are MiB,
using1MiB=1048576bytes. They are process observations, not ledger peaks:

| Case | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.421875 | 25.609375 | 0.6022 |
| Grid128 | 24.109375 | 36.281250 | 0.6645 |
| GLB32 | 5.093750 | 2.890625 | 1.7622 |
| F64 PLY neighbors | 3.890625 | 4.250000 | 0.9154 |
| STL1024 | 3.984375 | 2.687500 | 1.4826 |

Machine-local `dense-normal-triplets-final-{receipt,verification}.json`,
`dense-normal-triplets-final-archive-source-verification.json`,
`dense-normal-triplets-complete-summary.json` and
`dense-normal-triplets-final-rss-summary.json` retain the commands and exact
source/result association. No later determinant or ownership experiment is
included in this qualified implementation.
