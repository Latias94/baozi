# Shared geometry cost attribution

KTD24 does not advance to shared canonical geometry storage. GLB32 really decodes the same
three attribute streams and index stream for each primitive, but its repeated retained writes
are small. The measured decoder work does not establish a sufficient ordinary endpoint gain
for a separate format cache either. Production remains `189b988`; this pass changes no runtime
source, work accounting, validation or publication behavior.

## Actual work and measurements

The isolated diagnostic is built from `6c03efa` with Rust 1.95, ThinLTO and one codegen unit.
Twelve diagnostic overlays add inclusive spans to the real glTF collectors, geometry preflight,
retention, builder, payload writes and central geometry validator. All 1,662 archived source
inputs are hashed before and verified after building. The original checkout stays untouched.
Only the marker clock and thread-local counters are prewarmed.

Six lanes rotate through three discarded warmups and 20 retained fresh children each. All 138
children pass the existing analytic observation, scalar-width and copied-output checks. No build,
test or profiler runs concurrently. These observations locate work; they are ineligible for
ordinary timing qualification. Values below are inclusive medians (IQR), in microseconds.

| Actual boundary | GLB1 memory import | GLB8 memory import | GLB32 memory import |
| --- | ---: | ---: | ---: |
| Complete geometry normalization | 15.833 (2.583) | 26.458 (3.573) | 72.980 (7.406) |
| Attribute collectors | 4.918 (0.585) | 9.562 (1.460) | 28.688 (3.188) |
| Index binding and collection | 0.438 (0.093) | 2.000 (0.177) | 7.269 (0.585) |
| Core geometry preflight | 5.812 (1.291) | 8.188 (1.042) | 16.375 (2.407) |
| Core retained factory | 1.895 (0.510) | 4.271 (0.760) | 10.375 (0.896) |
| Attribute payload writes | 0.250 (0.094) | 0.897 (0.146) | 2.793 (0.166) |
| Primitive index writes | 0.084 (0.052) | 0.271 (0.043) | 0.875 (0.177) |
| Central geometry validation | 0.583 (0.177) | 1.062 (0.177) | 2.542 (0.344) |

Attribute and index counts are respectively 3/1, 24/8 and 96/32 in every retained child.
The corresponding GLB32 memory/file pipelines put attribute collection at 29.084/29.206 µs,
index binding and collection at 7.380/7.312 µs, and the whole retained factory at
10.167/10.042 µs. This agrees across import and complete consumer endpoints. The index collector
alone is a child of index binding and must not be added to it. Payload writes are children of
the retained factory, which in turn is inside retention. Preflight and central validation are
separate stages.

On GLB32 memory import, per-child subtraction places attribute collection after the first
primitive at 24.730 µs and later index binding/collection at 6.853 µs. This is observed work in
the current implementation, not a cache speedup: a cache would still perform lookup, logical
admission, owner construction and cancellation checks. Retained writes after the first
primitive take 2.521 µs for attributes and 0.730 µs for indices. Together with the remaining
geometry work, these costs cannot explain the whole import gap. The instrumented endpoint
median is 753.021 µs with IQR 130.781 µs; it is not an ordinary reference result.

STL1 memory import is the index-only control. Its geometry preflight, retained factory and
central geometry validation take 4.875, 1.520 and 0.479 µs. Its attribute/index writes take
0.167/0.041 µs. The 128 empty clock spans total about 1.8–1.9 µs per child. No clock overhead
is subtracted, and actual nested marker overhead remains part of parent times.

## Design boundary

`build_primitive_authoring` collects Position, Normal, UV and indices independently for every
selected primitive. GLB32 has only four source accessors and a 102-byte BIN payload. A
format-local immutable value pool could remove repeated decoding and temporary vectors while
keeping each primitive and attribute descriptor. Its key must include accessor identity and
the decoded use: RGB color pads alpha, normal/tangent impose direction checks, and custom
integer values retain their integer width. Index validity also depends on the receiving
primitive's vertex count. Sparse replacement, stored-domain quantized bounds, error order and
per-owner logical limits remain necessary. An accessor-only cache cannot replace those facts.

Core already performs finite-value checks at final scalar writes. Ordinary dense floating
payloads do not receive another full finite-value preflight; source-indexed F32 projection has
its separate complete-source contract. Core's four scalar pools are already flat owners, so
sharing repeated ranges would reduce values rather than remove one allocation per attribute.

Current central validation proves that owner payload ranges partition each pool completely and
in order. Sharing requires a replacement proof: unique typed payloads partition the pool, each
owner references a valid payload, and every owner separately satisfies its schema and domain.
It would also split physical scalar counts from logical referenced cells, replace the current
U32 validation-work equation, and update space conversion's capacity and correspondence rules.
Primitive index proofs must still bind to each target vertex count. Reader slices and semantic
snapshots can stay stable, but that does not make the storage change local.

The measured repeated retained writes do not justify those changes for the current comparison.
The decoder-only opportunity is also smaller than the endpoint dispersion, before charging the
replacement lookup and required owner admission. Do not introduce a payload directory, general
sharing framework or speculative cache as a response to this observation. Revisit only with a
supported workload that establishes substantial repeated payload time or memory pressure.
The final 3x acceptance and its 41 repeated timing breaches remain open.

## Raw evidence

The diagnostic executable SHA-256 is
`1cfccc12b03b476468334e97f5eab247ee9f3498d6845ca6c09d49b92de2b668`.
The unchanged corpus manifest SHA-256 is
`db52cc017949e3345a07ca51411a1ab42e47b05ee2c79aef63964e0796e73f49`.
The isolated source, input hashes, Cargo records, executable, every child response and aggregate
observations are under `target/review/format-depth-execution/geometry-reuse-attribution*`.
The adjacent `collect_geometry_reuse.py` uses the existing comparison validator.
The aggregate records `timing_eligible: false` and `semantic_successes: 138`.
