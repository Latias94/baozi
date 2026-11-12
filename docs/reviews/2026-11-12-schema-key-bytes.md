# Reject guarded raw schema-key comparison

Comparing ordinary unescaped schema keys as UTF-8 bytes does not establish a repeated public
endpoint improvement. The candidate passes 558 glTF nextest cases, strict all-target/all-feature
package Clippy and workspace fmt. Two reversed-order ordinary55 rounds produce zero repeated
gains and zero repeated regressions beyond both compared IQRs. Restore the two exact owned
implementation/test paths after checking their frozen hashes; accepted runtime remains `f3fb9ac`.

The candidate first performs the existing WorkUnits admission, then compares raw key content
only when its length is at most the expected string's byte length and it contains no backslash.
Longer or escaped keys retain the original scalar decoder. Admission and Unicode semantics do
not change. Unconditional raw equality is invalid: JSON `"na\u006de"` decodes to `name`, so it
must not match an expected literal `na\u006de`. The new test covers that distinction, ASCII
escapes, UTF-8, BMP escapes, surrogate pairs, short escapes and unequal lengths. A test-local
type alias fixes the initial strict-Clippy type-complexity finding; no lint allowance is added.

Use the same absolute isolated release-build path, Rust1.95.0/O3/ThinLTO/one-codegen-unit/System/
unwind, original output/precision checks, 20 retained fresh children and three excluded warmups
per engine/path. All observations succeed; builds/tests/sampling do not overlap collection.
The [110-row paired export](2026-11-12-schema-key-bytes-lanes.csv) preserves every endpoint's
medians, deltas, IQRs and ratio. Microseconds:

| Input / import | Reference R1/R2 | Candidate R1/R2 | Delta R1/R2 | Candidate Assimp R1/R2 | Ratio R1/R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
|GLB1|268.459/272.333|270.000/311.750|+1.542/+39.417|131.500/129.063|2.053/2.415|
|GLB8|342.000/364.125|378.396/336.229|+36.395/−27.896|144.792/140.229|2.613/2.398|
|GLB32|539.062/527.479|548.083/547.125|+9.021/+19.646|165.728/162.417|3.307/3.369|

These values do not establish a gain or an IQR-separated repeated loss. Candidate paths above
1.2x number36/35; this candidate does not meet the timing objective. No new complete110 or RSS
claim is made for a withdrawn implementation. The two-file source change and its added test
are archived rather than retained as product code.

Continue the structural provenance cut: the current Source node can only be a leaf, so the
producer repeats View/Buffer references per owner. A truthful Source with Source-only declaration
dependencies can use the existing stored parent pool, direct readers and metadata identity,
without manufacturing an Operation or adding a traversal framework. Its implementation and
performance are still unqualified. Keep cumulative processing allowance for repeated work such
as long-prefix sorting; scalar-by-scalar service admission has no independent product requirement.

Receipts and complete rejected patch use `schema-key-bytes-*` under
`target/review/format-depth-execution/`. Candidate SHA-256:
`c9e267a7ae47b566c68aa9442fb8aefcc72c05ec551b81cf7f08d60cc8902af7`.
