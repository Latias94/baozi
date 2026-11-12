# Count actual parser service admissions in shared GLB imports

The current accepted source is `6ad747d`; report-only HEAD at this experiment is `47494be`.
The [native CPU capture](2026-11-12-binary-import-cpu-attribution.md) puts 27–30% of GLB32 hot CPU
in direct charge/poll and service-admission leaves. Add isolated atomic aggregate counters at the
real `ParseContext::charge_batch` entry, reset on the actual glTF callback and dump after it returns.
This counts existing calls and amounts, including explicit empty polls, without skipping any real
budget/control service. It adds diagnostic overhead, so no timing value is eligible as a speedup.

Run three fresh children each for original GLB1 and GLB32 through the normal complete pipeline,
with original geometry/precision validation. All six succeed. Every arity/class/amount result is
identical across its three children; charged-element totals equal the sum of arities times call
counts. No Cargo/tests/samplers overlap. Build with the same isolated path, Rust 1.95.0 release
settings and source restoration. The first diagnostic build fails on a malformed JSON format-string
literal; fix only that isolated instrumentation, retain the failure logs, then build successfully.
The failed build launches no child and never changes the main source.

| Callback | Empty polls | One-dimension calls | Two-dimension calls | Three-dimension calls | Total calls | WorkUnits calls | WorkUnits amount |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| GLB1 |463|1656|8|3|2130|1652|6405|
| GLB32 |3477|14204|70|96|17847|14200|38338|

GLB32 is only 3,012 input bytes, with 2,880 JSON DecodeWork bytes, 937 tokens and 90 records. It admits
96 position vertices, 32 faces and 32 primitives. Its 14,200 generic WorkUnits charges dominate the
named semantic charges; 3,477 additional calls are empty polls. This is concrete call frequency,
not an argument that every WorkUnits amount is unnecessary. Many calls cover real sorting,
source mapping or checked scalar work; others need source inspection before deletion or grouping.
The [34-row export](2026-11-12-gltf-work-admission-counts.csv) retains every nonempty class's call
count and admitted amount.

The next decision must distinguish immediate budget refusal from cancellation observation.
Retain per-dimension arithmetic/limits and sticky failure. Determine which repeated state/layout/
poll work is required at every tiny scalar admission and which belongs at a bounded actual work
frontier, reusing the existing operation/control mechanism. Do not introduce another ledger, work
proof, compatibility mode or unbounded deferred budget. This count alone proves neither that
polling can be removed nor how many microseconds a replacement will save.

Local receipts: `gltf-admission-counts-*` under `target/review/format-depth-execution/`.
Diagnostic executable SHA-256:
`dbd7fe0ac9ef563530d46b0522f8fedf840cca60e86b3a59c9223f39d44f9498`.
