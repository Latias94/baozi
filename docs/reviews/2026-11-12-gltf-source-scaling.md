# Locate shared-source and independent-declaration scaling costs

The accepted runtime `f3fb9ac` still spends substantial repeated work on both shared-source
owners and independent JSON declarations. Extend the existing input along those dimensions,
then locate current implementation costs before integrating native Source dependencies.
This record qualifies no candidate and does not replace the required fixed110-path matrix.

## Additional valid workloads

Derive four GLBs from the original GLB1 JSON and exact BIN. Shared256/1024 repeat its Primitive
references to the same four Accessors/Views. Unique32/256 instead copy four Accessors and four
Views per Primitive, while every View references the same immutable original Buffer bytes.
Keep the original triangle, position/normal/UV values and two node placements. Regenerate compact
sorted JSON, four-byte padding, chunk lengths and total length. Scale draws, placements, tuples,
area and translation totals; do not change geometry or precision tolerances. These are additional
fixtures, not replacements for the original comparison.

One ordinary reference round uses 20 retained fresh children and three excluded warmups per
engine/endpoint. All eight memory import/pipeline paths pass the original full observation and
precision checks. Rust1.95.0/O3/ThinLTO/one-codegen-unit/System/unwind and pinned Assimp6.0.6 remain
unchanged. No build/test/sampler overlaps collection. Microseconds:

| Input bytes / import | Baozi | Assimp | Baozi/Assimp |
| --- | ---: | ---: | ---: |
|Shared256 /18,244|1960.333|300.792|6.517|
|Shared1024 /70,468|6730.083|739.980|9.095|
|Unique32 /17,440|878.083|282.209|3.111|
|Unique256 /138,448|4878.125|1156.104|4.219|

These are current-source reference observations, not paired speedup evidence. A second reversed
round and contemporaneous reference/candidate observations are required for any later retention.
Input derivation hashes and all raw outputs are in
`target/review/format-depth-execution/native-source-dependencies-scaling-corpus/` and
`native-source-dependencies-scaling-reference-1/`.

## Current stage attribution

Build a diagnostic copy of the same accepted source using the existing coarse50-span overlay.
The main tree remains uninstrumented. Each fresh child executes260 complete original public
pipelines: four excluded and256 retained. Rotate the six inputs through three children per
round, twice. All9,360 pipeline observations have the same full output, scalar widths and precision
as their child's original output, and the final36 outputs pass the corpus validator. No service,
limit, cancellation or Scene work is disabled. No other collector/build/test runs concurrently.

The [600-row stage export](2026-11-12-gltf-source-scaling-stages.csv) includes all50 spans for all
six inputs in both rounds, as medians of three child averages. Nested spans are not additive;
instrumentation, code placement and warm state prevent ordinary latency or Assimp-ratio claims.
Selected diagnostic microseconds, R1/R2:

| Input | Import | JSON admission | Typed decode | Geometry normalization | Source association | Core tables | Remaining relations |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
|GLB1|58.272/60.202|12.641/13.120|7.929/8.215|1.826/1.837|4.629/4.816|7.335/7.556|1.186/1.219|
|GLB32|268.792/269.957|39.153/39.465|22.043/22.190|33.711/33.633|70.855/71.851|38.396/39.150|10.192/10.063|
|Shared1024|7165.119/7218.428|971.638/980.562|482.024/485.303|1053.728/1054.472|2276.077/2295.733|1051.843/1059.231|299.888/302.755|
|Unique256|5081.996/5127.348|1996.030/2010.956|973.416/988.205|267.066/268.281|619.036/632.348|465.848/469.983|92.373/93.342|

On Shared1024, source association remains the largest named individual phase at about2.28ms;
format geometry and Core tables each cost about1.05ms. Core's nested geometry writer is
725.200/732.261us and profile writer317.218/319.812us. Source dependency sharing must remove
repeated owner expansion and storage rather than merely replace its sorting/transport.

On Unique256, JSON admission and typed decode dominate the named phases at about2.00ms and0.98ms.
The duplicate-key active-object change already belongs to this source: its lower memory/sorting
growth does not remove structural indexing, schema lookup, decoded rows or their admissions.
The rejected guarded raw-key equality change establishes no endpoint benefit. Continue locating
actual repeated scans/representation work; none of these phase values proves an entire phase is
removable.

## Architecture decision and limits

Current provenance permits only Source leaves and Operations. A complete owner/source relation
therefore repeats View/Buffer ancestor references per owner even though source identities are
already shared. Extend the existing Source representation with real Source-only dependencies
in the same parent pool, maintaining the public Source kind and identity. Direct owner roots
become compact; callers follow existing `parents()` on Source and Operation nodes for effective
sources. Do not encode declaration dependencies as invented processing operations or keep the old
flat closure beside them. This unpublished contract change is authorized, but its isolated Core/
glTF drafts are not yet compiled, tested or measured.

Fine-grained WorkUnits admissions are a separate issue. The cumulative caller-selected allowance
bounds repeated processing that input/storage limits cannot, such as long common-prefix string
sorting. A service entry for every fixed scalar is not independently required. Any later native
grouping must retain actual attempted-only weights and explicit bounded control frontiers; it is
not part of this source-dependency candidate. Neither omitting parser work entirely nor adding
another accounting ABI explains the complete observed gap.

Diagnostic source, manifest,36 raw child records and verified summary use
`native-source-reference-stages-*`. Executable SHA-256:
`f7cd9d145a1e93ba8f80327cde18e344a7aa54c84c9241530e32275058b5e693`.
The1.2x timing objective remains open. No package, push or PR is published.
