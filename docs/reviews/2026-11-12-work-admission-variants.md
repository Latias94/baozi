# Reject admission validation consolidation and borrowed-batch transport

Current GLB32 has 17,847 direct admissions/polls per callback; named admission leaves occupy 27–30%
of sampled hot CPU. The [call-count receipt](2026-11-12-gltf-work-admission-counts.md) and
[native attribution](2026-11-12-binary-import-cpu-attribution.md) motivate inspecting this transaction.
A bounded source read finds duplicate class lowering, root lifecycle checking and explicit ledger
header/bounds validation. That establishes removable source repetition, not its runtime cost.

Test two connected variants against accepted ASCII-block production `6ad747d`, without changing
format call sequence, batch counts, polling cadence or any budget. Both lower each class once and
retain the first local bound failure's empty-admission priority. Import retains submission refusal;
Operation owns complete state checking, including caught-unwind settlement. Before polling it
checks active header and all positions once; afterward it applies the same ordered attempted
arithmetic, preserving failing increments and typed first-cause rules. Ordinary checked work
consumers keep their checked entry. Neither variant adds a ledger, cache, proof, control switch or
new executor. The variants differ in immediate argument transport:

- `single-work-admission` carries one const-N pair array through the existing chain.
- `slice-work-admission` lends the current pair array as a native slice, reducing arity specialization.

Each source passes 732 Operation/Import nextest cases, strict all-target/all-feature package Clippy
and formatting. The existing caught-unwind test also checks that the next root admission refuses
before another poll. One initial all-target/all-feature check passes. No unrelated full workspace,
package or RSS campaign runs on these rejected variants.

The array variant increases the ten linked parser-entry bodies from 5,551 to 7,308 static instructions.
These counts cover the named charge/charge_batch/poll functions, not all linked admission code or
dynamic instructions. The slice variant reduces some entry bodies and emits shared direct-admission
callees; those callees and typed instantiations must be included when assessing its code. Neither
static source deletion nor a smaller individual function establishes endpoint speed.

For each variant independently, run two normal 55-path memory comparisons against the accepted
ASCII-block executable, with 20 fresh retained children and 3 excluded warmups per engine/path,
reversing reference/candidate order in round 2. The isolated absolute source path, Rust 1.95.0
O3/ThinLTO/one-codegen-unit/System/unwind and original output/precision checks remain fixed.
All observations pass semantic/precision checks; Cargo/tests/samplers do not overlap collection.
The [220-row export](2026-11-12-work-admission-variants-lanes.csv) includes every absolute median,
IQR, delta and Baozi/Assimp ratio. Microseconds:

| Variant / path | Before R1 / R2 | Candidate R1 / R2 | Delta R1 / R2 |
| --- | ---: | ---: | ---: |
|single-work-admission / obj-repeated-16384 import|2850.896 /2831.271|2834.896 /2788.875|-15.999 /-42.395|
|single-work-admission / obj-grid-128 import|13114.188 /12859.000|12707.646 /12653.938|-406.541 /-205.062|
|single-work-admission / gltf-shared-32 import|500.125 /551.416|518.542 /553.250|18.416 /1.834|
|slice-work-admission / obj-repeated-16384 import|2857.854 /2874.750|3030.208 /2998.250|172.353 /123.500|
|slice-work-admission / obj-grid-128 import|12929.375 /12783.833|13154.625 /13084.271|225.250 /300.438|
|slice-work-admission / gltf-shared-32 import|551.375 /542.583|515.708 /549.604|-35.666 /7.021|

The array variant establishes zero repeated gains and zero repeated losses beyond both IQRs.
The slice variant establishes zero repeated gains and one repeated OBJ16384 import regression.
Reject both. Save the first variant patch/hashes, then verify the final slice candidate's ten source/
test hashes against its build and reverse only that exact owned patch. All ten restored files match
HEAD byte for byte. The separate count reports remain; no proposed API, extra helper or experiment-
only test remains in production. Accepted runtime stays `6ad747d` and its complete qualification.

A bounded source review starts during the slice comparison and is cancelled while running once the
measured rejection makes it unnecessary. There is no completed review verdict to claim.

Continue attribution by separating control polling from numerical ledger validation/update using
one frozen accepted-source diagnostic executable. Those intentional service omissions cannot become
production code or qualified timing wins. Do not retry more equivalent arity/validation-sharing
variants without a new measured mechanism.

Rejected binary SHA-256 values:
`592e704f30427123ff08048413f993ac12f8f40b8b707f1992d48fa84592db1d` (array),
`0ca31341dc133ba544a1c84e3043aed69e573d9d467e07de86dc7f82cccec162` (slice).
Receipts use `single-work-admission-*` and `slice-work-admission-*` under the existing local
`target/review/format-depth-execution/`; the precise withdrawal receipt is in the local state root.
