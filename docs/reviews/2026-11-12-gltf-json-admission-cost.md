# Split current glTF JSON admission costs

The accepted `6ad747d` source receives three more coarse clocks inside the existing JSON admission:
scanner, duplicate-key validation, and source-map sorting. All real services remain active. Reuse
the prior warm method: 18 fresh children across two rounds/three cases/three child averages, 260
complete pipelines each (four excluded/256 retained), 4,680 successful original pipelines. All
per-child complete observations, scalar widths and output sizes match, and the original validator
checks every child's final result against the fixed corpus. No Cargo/tests/samplers overlap.
These are warm attribution values and do not replace fresh-child timing qualification.

The [18-row export](2026-11-12-gltf-json-admission-spans.csv) retains both rounds and unaffected
STL control. Microseconds:

| Case | Scanner R1/R2 | Duplicate keys R1/R2 | Source-map sort R1/R2 |
| --- | ---: | ---: | ---: |
|GLB1|10.563/10.729|5.720/5.743|0.647/0.661|
|GLB32|32.036/32.464|30.598/27.908|3.067/3.113|

The duplicate-key phase sorts every document key by object identity, decoded digest and raw
position before searching equal candidates. Keys in separate objects can never be duplicates.
The actual parser already has nested object frames, so it can validate the current object's active
key suffix on close, then truncate it while preserving parent keys. This changes global KlogK
work and document-wide scratch into per-object sorting with peak-active scratch. Retain decoded
scalar equality after digest partitioning; escaped keys remain equivalent and exact later-key raw
ranges remain diagnostic evidence. Per-object early rejection changes local malformed-input
failure ordering; real budget/cancellation/first trusted terminal rules still apply.

A normal candidate must include the actual fallible sort, scratch growth and new close-boundary
checks. Test nested objects with equal keys in different scopes, duplicate keys around nested
values, escaped Unicode equivalence, cancellation and actual live-byte limits. Do not substitute
an unchecked quadratic scan or remove collision equality to manufacture speed. Source association
is a separate larger target currently under bounded source study.

Diagnostic executable SHA-256:
`09fe3632103a850b7955b37b0dc61c1408e9e479c09cb90e2cfc021218e66159`.
Local receipts use `gltf-json-stages-*` under `target/review/format-depth-execution/`.
