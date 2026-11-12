# Remove binary STL facet-color staging

Binary STL no longer reserves and writes `MeteredVec<Option<Color>>` for every facet. The
uncolored path never read those contents. Decode retains only the actual presence/fallback
booleans; the existing optional composition pass reads color words from the same framed source
records and writes the final Face color buffer. Positions and normals are decoded once.
Both color channel conventions, object tint, white fallback, transparency and material fallback
selection retain their original rules. Composition remains after decode's final poll, with its
original actual AttributeCells/WorkUnits and bounded row-completion/control boundaries.

Only `crates/baozi-format-stl/src/binary.rs` changes production behavior, based at `7cda6eb`.
The test completion hook uses the actual normal-row length instead of the removed table length.
No new tests or compatibility interface is added. Existing79 STL tests pass, including decode
and color cancellation frontiers, exact/one-short decode budget, both channel conventions,
object-only/mixed/all-colored inputs and alpha. Strict STL all-target/all-feature Clippy and
workspace formatting pass under Rust1.95.0. The prior integrated workspace/consumer/archive
qualification belongs to DenseNumeric; it is not relabeled as a full rerun of this one-file cut.

Candidate is `stl-facet-colors-baozi-probe`, SHA-256
`978b756df22459073e0e433b0a886cdc73c2ef69e72c9e152bf63fb360fe3ec0`.
Reference is DenseNumeric's final local-work version, SHA-256
`590ee618d45dd1b41ff9727ff5d1ba80d58a08675543c2017d67824ebcc04999`.
Both use the same absolute source path, release/ThinLTO/codegen-one/System/unwind settings,
root target, clocks/corpus and AssimpF32/F64 controls. Two ordinary55 comparisons use20 fresh
retained children and three excluded warmups, reversing reference/candidate campaign order
in round two. All semantic/precision checks and statuses pass. Builds/tests/sampling are serial.

There are **zero repeated gains and zero repeated regressions** when both round deltas must
exceed both endpoint IQRs. Candidate breaches are **12/55 and13/55**. STL1 import moves nominally
132.000→123.354us and129.167→124.834us, but neither establishes a qualified gain under that
criterion. The [110-row export](2026-11-12-stl-color-staging-memory-lanes.csv) preserves all results.
Keep the concrete staging deletion without claiming a measured speedup. No current full110/RSS
result is inferred; the absolute goal remains open.

Receipts are `stl-facet-colors-verification-1.json`, `stl-facet-colors-freeze-source.json`,
`stl-facet-colors-build-manifest.json`, its source-input manifest and
`stl-facet-colors-ordinary-summary.json` under the existing machine-local review root. The freeze
confirms this single production file is the only change from the preceding qualified source.
The build restores only its1666 original isolated inputs and never restores the main tree.

Next: remove the three geometry-sized default deformation backings for a globally empty authoring
batch. Preserve logical geometry-bound default reads, snapshot transcript, actual authored
relations and original physical sharing rather than introducing another owner or proof flag.
