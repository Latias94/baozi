# Reject the two-term determinant guard and retain its numerical contract test

Status: experiment complete, production treatment removed. The accepted runtime
remains `75eab099579dd73c5eca4e9cc3e3364c6e06a540`, ordinary executable
`1e2d52e5e384d8c9224c8857741c305d973218380b9bdde1978803c9573d6ecc`.
The only retained Rust change is an independent numerical regression test.

## One proposed responsibility cut

The F32-source determinant forms six exact F64 products. The current implementation
already returns their ordered sum when all six are zero; otherwise it grows the
existing Two-Sum expansion. A bounded mathematical audit proves that, under the
existing finite, exact-F32-widening and rounding contract, the same ordered sum is
bit-equivalent when at most two original products are nonzero.

The proof handles the actual final scalar fold, including signed zero,
ties-to-even, exact cancellation, exponent separation and inserted zeros. It does
not assume that any arbitrary expansion estimate is correctly rounded. The
three-or-more-nonzero case keeps the entire original algorithm.

The sole treatment replaces the all-zero predicate with a third-nonzero search.
Product expressions, order, fallback, reads, widths, control, work contract,
owners, finite/degeneracy checks and publication stay. For a face whose three
components each have six nonzero products, the source guard comparisons increase
from3 to9 per face, plus search control. That is source work, not a measured
instruction/time count.

## Independent witnesses and a representative fallback

Before changing the production predicate, add one numerical test and run it on
the original algorithm. Literal midpoint results select the correct even F64
endpoint; all six vertex permutations also cover zero placement and signs.
F32 maximum/minimum-subnormal products cover exponent separation, while exact
opposites cover cancellation. All512 signed-zero assignments to nine coordinates
are checked in the three component planes.

That test passes on the original implementation in run
`e5c1e233-b03f-4576-8ce2-ec6e9b3f6212`. It also passes with the treatment as part
of all351 Postprocess tests, two existing skips, run
`a26e4046-1cf4-454b-8a46-2856c61c25bb`. Strict affected all-target/all-feature
Clippy and formatting pass. The first formatting-check failure is preserved;
rustfmt's layout-only repair precedes the successful six-step retry.

The fallback corpus uses nonindexed repeated triangles at
`(1,2,3),(2,3,3),(1,3,4)`. Every coordinate and all six products in every component
are nonzero. The independent edge cross is `(1,-1,1)`, area is `sqrt(3)/2` per
face, and the unit direction is analytic. Both engines pass four Prepare/Pipeline
smoke paths before treatment. This is a supplemental corpus; the original
fourteen inputs do not change.

## Ordinary matched prices

Both treatments use the ordinary public caller and unchanged clocks,
Rust1.95/O3/ThinLTO/one-codegen-unit/System/unwind and Assimp6.0.6 controls.
Each path retains20 fresh children after three excluded warmups; two rounds
reverse reference/candidate order. No other build, test or sampler overlaps.
Every maintained analytic and precision check passes.

| Supplemental lane | Reference us, R1/R2 | Candidate us, R1/R2 | Candidate's Assimp us, R1/R2 |
| --- | ---: | ---: | ---: |
| Zero-heavy GLB32 Prepare | 37.3545 / 37.7500 | 34.5005 / 33.2290 | 6.0005 / 5.7915 |
| Zero-heavy GLB1024 Prepare | 80.1870 / 82.3750 | 72.8535 / 77.2295 | 39.3540 / 41.0210 |
| Zero-heavy GLB1024 Pipeline | 395.3125 / 391.0415 | 374.9790 / 393.6250 | 219.5210 / 224.7710 |
| Oblique GLB1024 Prepare | 92.7710 / 101.2080 | 96.1460 / 96.2920 | 43.1875 / 41.2915 |
| Oblique GLB1024 Pipeline | 414.3750 / 416.1245 | 424.9585 / 441.0830 | 222.1460 / 233.6250 |

The intended1024-face preparation differences are7.3335/5.1455us, below the
respective maximum IQRs13.072/14.27075us. Neither the four zero-heavy lanes nor
the four all-six-nonzero fallback lanes have a repeated qualified gain or
regression. Correctness and a nominal selected-case reduction do not satisfy the
declared retention condition.

The [eight hit rows](2026-11-14-two-term-determinant-hit.csv) and
[eight fallback rows](2026-11-14-two-term-determinant-fallback.csv) retain every
median, IQR and control. Candidate executable SHA-256 is
`adf380c2ce32309cf6d1190197c41fcb9ace668f09be8a1a1a4d2dd4aa06aa08`.

## Decision and cleanup

Remove only the owned production predicate change. Verify all611 accepted
runtime/consumer hashes and the entire kernel against HEAD after restoration.
Keep the independently useful bit-contract regression, already passed on the
original algorithm. Formatting and diff checks pass on this final state.
No broader timing, RSS or package campaign runs on the rejected algorithm.
The prior full accepted-runtime qualification retains its actual source identity.

Do not widen this shortcut, substitute Assimp's weaker edge arithmetic, or repeat
the same cases until they pass. This experiment supplies no stable speedup and
does not explain the sixteen remaining original timing failures. Its lesson is
to test a mathematics-specific hit population and genuine fallback separately,
and distinguish equivalence from a useful implementation change.

Machine-local `two-term-determinant-decision.json`, original and retry verification
receipts, both ordinary summaries, the source patch/build manifest and
`.git/baozi-review/format-depth-execution/two-term-determinant-audit.md` retain the
original evidence. The parent goal remains active.
