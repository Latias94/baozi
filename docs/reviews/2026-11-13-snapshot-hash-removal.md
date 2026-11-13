# Remove mandatory raw snapshot fingerprints

Keep the no-hash implementation that preserves useful logical source paths. The first Grid128 import price improves **11863.979 / 11836.271 → 11250.938 / 11327.146 μs**, a saving of **613.042 / 509.125 μs**. Both differences exceed both IQRs. Same-run Assimp is7746.626/7693.854us, yielding1.4524/1.4722 ratios. The1.2 target remains open.

The broader fixed55 memory comparison has three repeated gains and zero repeated regressions; dependency8 and permuted8 have one gain each, zero regressions, and object3 has neither. [All150 paired rows](2026-11-13-snapshot-hash-removal-lanes.csv) retain exact values. The fixed55 observations are:

| Input / stage | Reference μs R1 / R2 | Candidate μs R1 / R2 | Difference μs | Assimp μs | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: |
| obj-grid-128 / import | 11879.062 / 11866.375 | 11104.792 / 11036.500 | -774.270 / -829.875 | 7516.542 / 7620.146 | 1.4774 / 1.4483 |
| obj-grid-128 / pipeline | 12032.958 / 12134.166 | 11347.521 / 11350.084 | -685.437 / -784.083 | 8503.354 / 8574.729 | 1.3345 / 1.3237 |
| stl-repeated-1024 / import | 158.230 / 158.667 | 128.979 / 126.604 | -29.250 / -32.062 | 37.771 / 39.230 | 3.4148 / 3.2273 |

The STL1024 second-round difference clears its largest IQR by only0.103us. It meets the declared criterion but is weakly separated; do not generalize it into a small-STL fix. Large OBJ import has only nominal improvement in this corrected paired55 collection and is not a repeated gain. Candidate pipeline gains on Unique256 and reversed Unique256 remain observations of the linked whole importer; raw hashing is not claimed to account for each whole difference.

Each ordinary lane has20 retained fresh children after three excluded warmups; round two reverses variants. Rust1.95/O3/ThinLTO/one codegen unit/System/unwind, public stage clocks, absolute isolated source path, semantic geometry and scalar-precision checks remain fixed. The candidate contains all79 frozen accepted99442ee glTF Rust files, verified against their manifest. The unfinished single-traversal reader is excluded, so this is a one-change comparison. Build, tests and collection are serial.

## Actual responsibility removed

The [located complete primary hash](2026-11-13-primary-hash-span.md) costs640/638us on Grid128,48/48us on Unique256 and below1us on STL1. It is a real scan, not duplicate SHA. A bounded consumer audit finds no independent production requirement for mandatory raw fingerprints. Digest-backed report fields and fallback labels do not authenticate input: authorization uses actual authority/target, reuse checks the immutable snapshot owner and exact slice, and stability comes from resolver evidence. Existing node length, identity, cache binding and final control checks remain.

Delete `SnapshotDigest`, the mandatory observation digest/accessor, shared snapshot digest cache, chunked raw hash module, submit digest threading and hash-derived fallback. Remove the importer SHA dependency edge from all seven applicable lockfiles. Core optional explicitly declared source digests and canonical Scene hashing remain independent; actual fixed SHA fixtures keep those tests meaningful. No optional hash subsystem, substitute fingerprint or fake digest is introduced.

Suitable automatic resource labels retain their actual logical path and `CallerLabel` opacity, including MTL paths queried by real provenance consumers. Invalid/colliding/reserved labels receive `session/resource/<dense ordinal>` and `Generated` opacity. Reserve that prefix for generated labels to prevent collisions without another registry. Same cached snapshots reuse local resource IDs; exact authority-qualified acquisitions remain distinct in reports. Automatic completion supplies aligned real bytes. Explicit producer-owned resource tables supply aligned snapshots for their resource images; completion no longer guesses primary bytes from equal labels. API removal and this explicit-snapshot requirement are intentional pre-release changes.

## Verification and corrected scope

All465 importer tests pass after the corrected source-path behavior; a separately added reserved-prefix collision test passes, covering466 tests in total. All376 OBJ/PLY/STL tests pass. The535 glTF tests are covered by534 passes in the full run plus one corrected single-fault UTF-8 fixture targeted pass; that run also includes the separate streamed reader, so it is integration evidence rather than a no-hash-only parser qualification. Strict combined importer/glTF all-target/all-feature Clippy, importer doctests and formatting pass.

Initial generated-only labels lost useful MTL source paths. Three real OBJ source tests exposed that loss, and an exact canonical-string budget test also reflected the new shorter label. Preserve useful paths and rerun the full importer and three-format suites; all now pass. The generated-only binary6f30c7 and its earlier paired measurements are retained locally as superseded, not counted as current gains. Its bounded review found one true cancellation-coverage omission in a mixed hash test: restore new-dependency cancellation at every actual completion poll, including the last, checking no node/relation/cache binding publishes, bytes remain unchanged and physical state returns to baseline. That regression passes. The original review receipt and its closure addenda remain intact; later path-preservation is explicitly documented as a subsequent change.

The old compulsory digest assertions in five format test files are removed or changed to actual lengths/identities, preserving real source, image, acquisition and URI checks. No source-only count or hash test is used as the sole justification for product behavior. Wider consumer/archive and complete110/RSS qualification follows the combined reader integration; it is not claimed for this isolated commit.

Base is documentation commit`04f2844e82e06bd567e226158a64fc067f17b378`, accepted runtime`99442ee541df5208d7ee434ed65edcd4022552a6`. Ordinary reference SHA-256 is`a7d9900237adaa19cb48b63971fd14f703bf23532c5712f0581fb24695269356`; corrected candidate is`9afdae1c4e28e5ab13e75d3613bf391cffd363594e9d49a2666b43d73b5510b8`. Assimp6.0.6 remains`a79ff6bbce54d3e01186a918dc6374ed55317426`. Local`snapshot-hash-path-labels-*` holds current freezes/builds/pairs;`snapshot-hash-generated-labels-*` and the earlier rejection/correction receipts preserve history. An initial builder mistake excluding a Cargo.toml is fixed before any binary is produced, with isolated originals restored and verified.

Continue the separate streamed typed-declaration replacement. Its first price is positive but its broader qualification remains pending. The latest historical full110/RSS run remains99442ee until the final combined source is qualified. No completed1.2 goal is claimed.

The later combined [streamed-declaration qualification](2026-11-13-streamed-gltf-declarations.md)
completes both full110 rounds and five RSS cases. A subsequent workspace run during progress
cleanup exposes one remaining facade assertion in `unique_vertex_growth_contract`: its lower
WorkUnits bound still explicitly includes one unit per input byte for the deleted raw hash.
Remove that term and its stale comment. Preserve all exact geometry, actual PrimaryBytes,
vertex/face/topology counters, the three real dense-normalizer walks and the affine fourfold
work-growth bound. Complete workspace run `7cbb6be7` passes this test at all three sizes; its
other three failures concern independent unobserved-progress fixtures. No fictional hash work
or production accounting change is introduced by this test correction.
