# Retain native Source dependencies and locate the remaining costs

Share actual source declarations through the existing provenance parent pool. The new model
removes repeated glTF Buffer/View closure references without inventing a processing Operation.
Two ordinary scaling rounds confirm four affected-path gains: shared256 and shared1024 import
and pipeline. Shared1024 import falls by1.18–1.31ms. This does not meet the1.2x timing objective,
and an OBJ grid extraction regression remains a separate unresolved tradeoff that the next
consumer experiment must address.

## Model and observable changes

`ProvenanceNodeAuthoring::Source` becomes a struct variant with `identity` and borrowed
`dependencies`. The leaf constructor remains the natural empty-dependency case; the new
`source_with_dependencies` constructor supplies actual declaration inputs. Keep the existing
stored Source kind, SourceIdentity/metadata domains, qualified parent pool, public Source read
variant, and direct exact-size `parents()`/owner iterators. No new graph service, closure cache,
proof, traversal API, options digest or operation is introduced.

Source dependencies must precede their child, be strictly ordered/distinct and resolve to Source
nodes. Depth is one plus the greatest actual parent depth, or one for a leaf. Existing construction
measures and writes the real edges; existing relation units check actual addresses, kinds and
depth. The snapshot already records parents/depth before its Source/Operation tag, so its two
kind tags remain unchanged. Source identities, raw locators, metadata and real operation evidence
retain their meanings. Dependent declarations consume the actual provenance depth limit.

glTF reads each selected View/Accessor declaration once before decoder teardown and records up to
three distinct declared parents inline. A View depends on its Buffer; an Accessor depends on its
declared base/sparse-index/sparse-value Views, even after full sparse replacement. An implicit-zero
Accessor is a leaf. The inline once-initialized payload keeps borrowed authoring slices stable
without widening mutable access to owned metered elements or allocating another relation vector.
Delete the recursive per-owner Accessor/View expansion. Primitive, Attribute, MorphDelta, image,
skin and clip/channel roles keep their own actual direct uses; contextual Primitive/Sampler nodes
do not aggregate sibling fields. Existing resource prefixes and real generated/default operations
remain. Producer direct-use sorting/directory still has actual consumers and is not the rejected
source-ordered count/fill algorithm.

This is an unpublished breaking contract change. Direct authoring Source matches use the struct
variant. glTF owners now attach compact direct roots; consumers collecting effective sources follow
Source parents as well as Operation parents. The documented caller-budgeted traversal and tests
do so through existing public reads. Tests retain literal old effective-source sets, rather than
keeping a second flattened production closure. Source identity and operation counts do not change
merely to encode sharing. The32-primitive geometry subset changes from832 direct references to480
plus eight shared dependency edges; that source-derived count is not a byte/time measurement.

## Qualified ordinary comparisons

Use the same absolute isolated release-build path, Rust1.95.0/O3/ThinLTO/one-codegen-unit/System/
unwind and pinned Assimp6.0.6. The builder verifies the candidate inputs and restores all1,666
isolated baseline inputs. Run all55 fixed memory endpoints and eight additional scaling endpoints
in two reversed-order comparisons, each with20 retained fresh children and three excluded warmups
per engine/path. Every original complete output/precision observation succeeds. No build, test or
sampler overlaps collection. The [126-row export](2026-11-12-native-source-dependencies-lanes.csv)
contains medians, deltas, both IQRs, ratios and repeated-gain/loss decisions.

Microseconds, import endpoint:

| Input | Before R1/R2 | After R1/R2 | Assimp R1/R2 | After/Assimp R1/R2 |
| --- | ---: | ---: | ---: | ---: |
|GLB1|297.334/278.875|322.333/299.646|143.417/130.271|2.248/2.300|
|GLB32|519.708/508.688|468.521/499.541|158.188/164.188|2.962/3.043|
|Shared256|1921.271/1917.021|1678.104/1669.188|288.709/292.104|5.812/5.714|
|Shared1024|6848.021/6983.480|5665.854/5672.938|726.792/742.667|7.796/7.639|
|Unique32|896.896/917.105|886.563/895.562|278.146/277.041|3.187/3.233|
|Unique256|4891.417/4907.542|4846.855/4846.833|1143.062/1166.479|4.240/4.155|

Shared256/1024 import and pipeline improve beyond both compared IQRs in both rounds, with no
scaling regression. GLB32's nominal import improvement is not separated twice; do not count it
as a confirmed fixed-case gain. Unique cases have no separated repeated improvement. The fixed
55 comparison finds one unrelated OBJ16384 prepare gain and one OBJ grid128 extraction loss.
Candidate paths above1.2x number35/36 in fixed memory and8/8 in scaling; the target remains open.

Grid extraction changes from854.250/844.542 to915.625/913.105us, versus candidate-matched
Assimp559.438/552.834us. An additional file/memory extract/pipeline comparison preserves all
outputs; memory changes825.709→893.792 and853.209→888.938us. The latter delta overlaps the
reference49.678us IQR. Neither this follow-up nor equal linked instruction counts proves a layout
cause or dismisses the first repeated loss. Matched extract/DrawReader/element counts are
1518/411/34 in both binaries; addresses/targets change. Keep this unresolved result visible.

The actual extraction loop still repeats general coordinate mapping, scalar-kind dispatch and
checked element reads for each selected field. Assimp reads typed arrays after binding a draw.
The next bounded consumer cut selects public DenseF32/F64 stream loops once per field, keeps
all allocation/copy/binding in the clock, and retains sparse/default sampling. It adds no Core
API or private data access and is distinct from the rejected tuple-coordinate reuse experiment.
That draft is not part of this measurement and has no performance qualification yet.

## Stage attribution

Use the same coarse50-span diagnostic overlay on reference and candidate, with all services and
limits active. Each variant executes9,360 complete warm pipelines in36 fresh children, four excluded
and256 retained pipelines per child. Every retained output/scalar observation is equal within
its child and all36 final outputs pass the original validator. These diagnostic medians of three
child averages cannot replace ordinary latency or establish additive savings. The
[600-row stage comparison](2026-11-12-native-source-dependencies-stages.csv) keeps every span.

Diagnostic microseconds, R1/R2:

| Input / phase | Before | After |
| --- | ---: | ---: |
|GLB32 source association|70.855/71.851|36.806/36.816|
|GLB32 remaining relations|10.192/10.063|7.190/7.062|
|Shared1024 source association|2276.077/2295.733|1133.841/1147.248|
|Shared1024 remaining relations|299.888/302.755|200.776/202.108|
|Shared1024 JSON admission|971.638/980.562|969.836/979.720|
|Shared1024 geometry normalization|1053.728/1054.472|1058.236/1061.101|
|Unique256 JSON admission|1996.030/2010.956|1991.651/2004.163|
|Unique256 typed decode|973.416/988.205|997.507/1007.020|

The association reduction agrees with ordinary shared-scale gains. JSON and geometry costs remain
material; no claim that source sharing solves them follows. Current SHA key ingress still processes
plain ASCII one byte at a time. A separate bounded same-SHA span draft is prepared, preserving real
cancellation/limits and exact escaped-key equality; it remains uncompiled and unmeasured here.
Do not infer a language limit or a missing asynchronous feature from these algorithm costs.

## Verification and current boundary

All12 maintained checks pass: workspace2,933 tests with six existing skips,30 doctests, strict
workspace Clippy, assets142 with one existing skip, independent-format scene consumer9, fuzz
library16 and all fuzz binaries, consumer lints, formats, and ten actual archives with offline
registry consumer build/execution including the external format. No package is published.
The first integrated run identifies one invalid new fixture and three stale direct-list/snapshot
expectations; fixes preserve full effective sources and separately assert real operation parents.
Compiler findings are two old test field accesses, a test integer width, and restricted metered
mutation of a non-Copy locator row; the inline dependency cell resolves the last without changing
Import's mutable-storage interface. A final test-output-only stale draft-status field is removed
after the full checks; no production code changes after qualification.

Core tests cover real Source-only/prior/order/depth rules, exact work/storage/reference bounds,
cancellation, DraftBuilt classification, original-source failure priority, public borrowed lifetime,
qualified addresses, snapshots and retained edit ancestry. glTF covers shared/unique inputs,
sparse declared bases, implicit zero, external buffers/images, exact extras/metadata, animation
input-only roles, defaults and teardown. A bounded independent production review finds no concrete
defect; the concurrent dependency-cell compile fix is outside its explicit receipt and was inspected
and tested by the parent. All agents are closed.

This unit is retained for its truthful shared model and four confirmed scaling gains, with the grid
extraction tradeoff recorded for immediate follow-up. No new full110/RSS claim is made here; the
last complete qualified runtime remains the [object-key-stack checkpoint](2026-11-12-object-key-stack.md).
The final current implementation still requires the full matrix/RSS gates and further work toward1.2x.
No push or PR is published.

Normal candidate SHA-256:
`9b5a8046744425edc4a45538d8b65d2a26c8fac694fa8e5f09c5d63cf87c2b3a`.
Diagnostic candidate SHA-256:
`55dc5d18a0d5ccf9c5008bf5c0ad1501407252a19b9206299dd4e1c8b8e6cbf1`.
Receipts use `native-source-dependencies-*`, `native-source-reference-stages-*` and
`native-source-candidate-stages-*` under `target/review/format-depth-execution/`.
