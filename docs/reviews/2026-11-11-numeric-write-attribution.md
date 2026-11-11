# Locate current floating payload writes

KTD52 prices the current floating attribute projection/write envelopes, not a
payload-copy-only rewrite. The grid128 envelope takes about 1.848 ms and STL1024
28.521 us; tiny STL takes only 0.167 us and GLB32 2.938 us. Required projection,
finite/capacity qualification, control and storage writes are included. A bounded
construction-action grouping can be investigated separately; these measurements
do not justify replacing the complete authoring Interface or predict its savings.
Accepted runtime remains `ec1ab0e`; U9 remains open.

## Corrected locating boundary

One isolated Core builder file adds a timer around each actual floating attribute
payload and around the complete `GeometryStoragePlan::build`. The outer payload
includes its projected-source tuple loop, required finite checks, existing
construction control/accounting and final writes. There is no timer per tuple
or scalar in the accepted diagnostic version. Counts record actual destination
floating scalars and initialized bytes, excluding integer indices, row tables,
capacity slack, shared headers and other domains.

The first diagnostic placed its child inside `append_finite`. That helper is
entered per projected source tuple, yielding 196,609 clocks for grid128.
Although all 92 children passed semantics, its grid time is unsuitable for
attribution and is explicitly marked ineligible. All original records remain
under `numeric-write-attribution-*`; neither its 3.768 ms inner time nor its
8.297 ms build time is used as an original-loop price.

The corrected V2 uses one child per outer floating attribute: 3 for grid128,
96 for GLB32 and 2 for each STL. Each case runs three discarded fresh warmups
and 20 retained fresh memory imports; all 92 V2 children pass the maintained
semantic, precision and source checks. Only diagnostic clocks/thread-local
state are primed. Real imports, observed Scene values and ownership cleanup
remain active. No Cargo, test, profiler or other timing runs concurrently.

Values below are median microseconds, with IQR in parentheses. The residual is
calculated within each child before aggregation; independently aggregated
medians need not add exactly.

| Case | Complete geometry build | Floating payload children | Build residual | Scalars / bytes |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 1.667 (0.479) | 0.167 (0.083) | 1.459 (0.468) | 12 / 48 |
| STL1024 | 30.042 (0.729) | 28.521 (0.605) | 1.521 (0.219) | 12,288 / 49,152 |
| grid128 | 2,203.063 (25.740) | 1,848.189 (25.448) | 354.293 (6.228) | 541,443 / 2,165,772 |
| GLB32 | 9.042 (0.885) | 2.938 (0.312) | 6.210 (0.646) | 768 / 3,072 |

The clock-floor median is below useful resolution, not proof of zero marker
cost. In particular GLB32 has 96 marker pairs, so its short total carries more
relative instrumentation uncertainty. The markers alter linked layout and
control flow. All values are diagnostic-only, not ordinary endpoint wins.

## Consequence and cleanup

The larger scalar loops provide a bounded opportunity to reduce per-scalar
construction overhead while retaining actual value qualification and source
projection. The entire envelope is an upper bound; its required arithmetic,
reads and stores cannot be claimed as removable work. Existing semantic byte,
element and physical-capacity limits remain separate from the granularity of
construction actions. Any changed action schedule needs truthful work accounting,
shared bounded cancellation and the existing failure/ownership behavior, then
ordinary affected comparisons.

The tiny/GLB values cannot explain their much larger remaining import gaps. The
same observations do not pay for an alternative final-table authoring lifecycle:
interleaved STL, unknown ASCII sizes, glTF ordering, growth and actual physical
owner binding would still require replacement work. No second backend or
buffer-adoption framework is introduced by this attribution.

V2 worker SHA-256 is
`ec3e51f46487b6036a64938bb4f41dd3e0b965a7bc86958409c1bb55762cfedd`.
It builds from the same absolute isolated source directory with Rust 1.95,
O3, ThinLTO, one codegen unit, System and unwind behavior. Exact delta, build
manifest, raw children, summary and cleanup use
`target/review/format-depth-execution/numeric-write-attribution-v2-*`.
The V1 limitation and overall decision are retained alongside them. The single
owned file is restored and all 1,666 accepted input hashes match. Main runtime
is untouched; no package/RSS or complete-matrix acceptance follows this capture.
