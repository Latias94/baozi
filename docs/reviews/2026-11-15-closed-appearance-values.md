# Validate closed appearance values at their construction boundary

Fresh and Space appearance writers no longer reconstruct already valid material and texture
leaves to validate them again. This is a shared Core responsibility cleanup, with **no measured
performance gain**. The separate ordinary action-policy experiment was retired completely;
its restricted interface and new completion primitive are absent from this source.

## Actual deletion

Material-factor leaves, AlphaCutoff, TextureTransform, TextureStrength, TextureChannelSwizzle
and TextureSourceKey own private raw fields. Checked constructors or valid constants/defaults
establish their local invariants; composition, copying and immutable getters cannot invalidate
them. Source keys own their validated bytes. Space constructs changed thickness and displacement
strength through their checked constructors; it copies the other leaves.

Remove the five private revalidation methods, their fresh/Space writer calls, the extra lexical
scan of an already closed source key, and three corruption-only test hooks. A FiniteSigned role
requires no additional finiteness predicate on TextureStrength. Keep actual role-specific ranges,
channel-width/color/blend rules, material group selection, destination references, borrowed
name/media checks, capacity/work admission and control. There is no new certificate, unchecked
constructor, format exception or alternate path.

Two old tests depended entirely on forging invalid private fields and are deleted. Public
constructor rejection and exact-field errors remain; invalid transform-scale coverage now uses
the public constructor. Signed zero, subnormal/HDR values, authored presence, retained bits and
zero-allocation assertions remain. The mixed numeric test now measures actual construction rather
than rebuilding the same values. Removing an unreachable forged-value fixture does not remove a
public input rejection obligation.

The STL source review found the redundant material checks. Existing release disassembly confirms
two direct MaterialFactors::validate calls, including the fresh writer. This demonstrates
executable redundancy, not its dynamic elapsed share. The same private-value boundary applies to
the related texture leaves. An independent bounded review finds zero substantive defects and
no production route around those constructors. It checks Space overflow and mutable-copy/key
counterexamples as well as the preserved public tests.

## Matched two-path result

The four observations below are memory Import medians in microseconds. Each variant/path retains
twenty fresh children after three excluded children; round two reverses variant order. Both
analytical and precision oracles pass. Full IQRs and the independently observed Assimp values are
in the [four-row paired export](2026-11-15-closed-appearance-values-paired.csv).

| Endpoint / round | Before | After | Before IQR | After IQR |
| --- | ---: | ---: | ---: | ---: |
| STL1 / 1 | 98.6250 | 88.7705 | 25.80175 | 28.14575 |
| STL1 / 2 | 85.5000 | 89.5420 | 25.69800 | 23.45850 |
| STL1024 / 1 | 115.4795 | 124.1665 | 21.46875 | 28.40600 |
| STL1024 / 2 | 106.2290 | 109.1460 | 33.33300 | 30.40675 |

There are zero repeated gains and zero repeated regressions beyond both variants' IQRs. Retain
the net deletion for the existing type boundary and simpler ownership of validation; do not call
it a fix for the small-model gap. It adds no new host precondition, unlike the retired action
completion treatment.

Both binaries use the same absolute isolated source path, Rust 1.95.0, O3/ThinLTO/CGU1/System/
unwind. Reference SHA-256 is
`69f8a528920c60a7987d7c93495259fc736ef602f7de43a9c2aa0c644ff84244`, 5,698,480 bytes;
candidate is `d305deab29c3732b19380c958d2aed716a4d28fc9c061aa48bac1eb501638266`,
5,681,632 bytes. Exactly six Core Rust inputs differ from the frozen current baseline.

## Current complete values against Assimp 6.0.6

Two new complete rounds cover all original fourteen cases and 110 paths. All outputs and
precision checks pass. Times are microseconds, round one / round two; these current absolute
observations do not estimate the leaf deletion's treatment effect.

| Memory endpoint | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| Grid128 Import | 9,862.0625 / 11,650.1250 | 7,356.5210 / 9,090.1665 | 1.3406 / 1.2816 |
| Grid128 Pipeline | 9,951.8330 / 10,591.1665 | 8,247.0000 / 8,720.1040 | 1.2067 / 1.2146 |
| Repeated16384 Import | 2,606.1670 / 2,591.4375 | 2,586.0415 / 2,606.4370 | 1.0078 / 0.9942 |
| Repeated16384 Prepare | 536.5000 / 544.5830 | 505.8960 / 511.2085 | 1.0605 / 1.0653 |
| OBJ1 Prepare | 39.6040 / 40.1670 | 4.9375 / 5.1875 | 8.0211 / 7.7430 |
| STL1 Import | 96.5210 / 94.7710 | 18.2495 / 17.8130 | 5.2890 / 5.3203 |
| STL1 Pipeline | 143.0625 / 136.0835 | 43.2915 / 39.5420 | 3.3046 / 3.4415 |

The [220-row complete export](2026-11-15-closed-appearance-values-lanes.csv) includes file/memory
paths and IQRs. Thirty-seven / thirty-nine paths exceed 1.2x. Four paths exceed 3x in both rounds:
OBJ1 Prepare file/memory, STL1 Import memory and STL1 Pipeline memory. The parent goal remains
unfinished. Do not interpret counts changing from an earlier unmatched campaign as a speedup.

Same-method whole-child Darwin RSS medians, three fresh children per engine/case, remain:

| Pipeline memory case | Baozi bytes | Assimp bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| Repeated16384 | 15,958,016 | 26,869,760 | 0.5939 |
| Grid128 | 25,673,728 | 38,060,032 | 0.6746 |
| GLB32 | 5,062,656 | 3,031,040 | 1.6703 |
| PLY F64 neighbors | 3,948,544 | 4,472,832 | 0.8828 |
| STL1024 | 4,063,232 | 2,818,048 | 1.4419 |

All agents are closed before collection. Builds, tests, ordinary timing and RSS are serial.
Assimp remains pinned to 6.0.6 / `a79ff6bbce54d3e01186a918dc6374ed55317426`, with the existing
F32 and precision-controlled F64 executables and unchanged corpus/oracles.

## Qualification and remaining cause question

Current source passes 85 Appearance/Space tests, workspace 2,878/six skips, 29 doctests, Assets
145/one skip, Scene nine including the independent format, fuzz-library sixteen, strict workspace
all-target/all-feature Clippy and formatting. No public value constructor, error vocabulary,
work-action contract or format interface changes. The two removed tests exercised only private
corruption. There is no new archive or package-consumer campaign; the latest archive qualification
is still the separately identified sole-invocation source.

Local `sealed-material-values-20261115-*` receipts retain frozen inputs, builds, both comparisons,
RSS and qualification. Source reviews and the bounded constructor-ingress review are under
`.git/baozi-review/format-depth-execution/`. The builder restores only its owned isolated overlay;
it never restores main-tree files.

The demonstrated format-local OBJ normalization repair remains separate from this shared deletion.
The latest full numbers still show near parity for large repeated OBJ and a large fixed small-case
difference. Previous first/subsequent measurements locate first-use contribution and persistent
work, but do not price a removable common cause. The next cost attribution should use current
source; the older OBJ CPU capture predates the actual Corner-source repair and cannot be used as
a current per-function cost distribution.
