# Keep default deformation implicit in the existing Scene owner

A globally empty deformation authoring batch no longer materializes logical-morph, primitive-
deformation or instance-deformation rows for nonempty geometry. The existing `DeformationStorage`
keeps all seventeen columns empty. There is no additional owner, discriminator, cached count,
provider interface, Scene backend or inherited validation proof.

Three concrete copied-row lookups bind the actual geometry and reject out-of-range indices. For
the all-empty value, they supply the original logical defaults; explicit storage still needs its
actual row. Semantic/public readers and cursors derive logical counts from geometry. Snapshot
traversal retains every logical row, zero range, present empty logical default-weight cursor and
absent instance override. Profile owner addresses and source attachments remain unchanged.

The representation is restricted to all five empty source collections. Any authored collection
keeps the existing checked writer and independent omission rules, including explicit empty
influences, `Some(&[])`, unused skins, explicit invalid references and sparse presence. Measurement
checks original geometry cardinalities before selecting zero physical lengths. The writer iterates
those actual lengths. Destination closure still executes in its original domain order, with the
original node/scratch checks, authored relations and cumulative limits. Actual deformation row
algorithms have no default rows to visit. Removed storage/actions change truthful byte/work values
and can change exact rejection thresholds; no synthetic charge preserves obsolete physical work.

Animation's nonfinite-sample diagnostics and final target-width resolution use the same lookups,
retaining `MorphTargetWidthZero` and original out-of-range coordinates. Selected dependency checks
also bind actual geometry. Selected and Space can share the same deformation owner across changed
geometry. Original source/account/generation checks, F32/F64 precision and allocation-bound physical
leases remain. Logical defaults are not a reason to combine independent retained owners.

## Verification

Base is `7710607`. The Rust change spans fourteen production files and ten test files. It corrects
one stale public authoring comment and updates the current architecture/read documentation.

- Core library compilation passes. The first test compile exposes the parent's new local helper
  capturing outer setup values; moving those values inside the helper fixes the fixture.
- Core/Import's first complete campaign runs 1,216 tests: 1,215 pass, one new Selected fixture fails,
  and four existing cases are skipped. The fixture expected generated Vertex normals, whereas the
  existing generator writes Corner normals. Its corrected target passes with the F64, signed-zero,
  shared-owner, after-source-drop, old-ID rejection and final-account-release assertions retained.
- Both real Import submission entries compare omitted and equivalent explicit defaults' full
  semantic snapshot digests and previews. Logical counts remain two meshes, three primitives and
  three instances, with sixteen profile owners/attachments and one actual Scene publication.
- Existing tests retain nonempty authoring, `Some(empty)`, sparse data, original typed errors and
  actual Validate cancellation. Additional semantic cases check allocation-free default reads,
  geometry bounds, missing explicit rows, cursor phase order and exhaustion. Writer/relation
  cases retain zero physical capacities and zero default actions on nonempty geometry.
- The frozen 1,101-input source passes all 2,928 workspace tests with six existing skips and all
  thirty doctests under Rust 1.95.0. Strict workspace/consumer Clippy and format, assets 142/one
  skip, Scene nine, fuzz sixteen/all binaries and ten actual archives with extracted independent-
  format execution all pass. No later source change is folded into those earlier receipts.
- The independent source-only review covers all twenty-four changed Rust inputs and finds no
  confirmed reachable correctness, source-admission, lifetime or semantic regression. It does
  not run Cargo or infer a timing result. Its receipt remains separate from parent execution.

Machine-local receipts are `implicit-deformation-focused-verification-1.json`, the second
Core/Import and corrected Selected logs, `implicit-deformation-freeze-source.json`,
`implicit-deformation-final-verification-1.json`, and
`.git/baozi-review/format-depth-execution/implicit-deformation-source-review.md`.
Initial failures remain recorded rather than overwritten.

## Ordinary performance

The same-path release/ThinLTO/codegen-one/System/unwind comparison uses the preceding STL staging
executable, SHA-256
`978b756df22459073e0e433b0a886cdc73c2ef69e72c9e152bf63fb360fe3ec0`, as reference.
Absent allocations and historical Core table spans do not establish an elapsed-time gain.
Candidate is `implicit-deformation-baozi-probe`, SHA-256
`252836a5c8c06404665795adcdfcda0287fe19d16f23241bd60bdbfad0c799fb`.
The user's 2026-11-12 refinement tightens the latency target to Baozi/Assimp at most 1.2x;
the separate existing RSS limit remains 3x. Absolute engine medians and before/after deltas
are reported rather than substituting counts for measured values.

Two affected comparisons cover all 55 existing memory paths. Every series retains twenty fresh
children after three excluded warmups; campaign order is reference/candidate, then candidate/
reference. Builds, tests and sampling do not overlap. All statuses and semantic/precision checks
pass. There are **zero repeated gains and zero repeated regressions** when both round deltas must
exceed both endpoints' IQRs. The table deletion is retained as a simpler truthful representation,
without claiming an elapsed-time gain. The [110-row affected export](2026-11-12-implicit-default-deformation-memory-lanes.csv)
contains medians, IQRs, both contemporary Assimp controls, ratios and before/after deltas.

Representative medians, microseconds; each cell lists round one / round two:

| Case / stage | Reference | Candidate | Candidate's Assimp control |
| --- | ---: | ---: | ---: |
| `stl-repeated-1` / import | 121.979 / 122.292 | 119.751 / 116.062 | 16.125 / 17.666 |
| `stl-repeated-1024` / import | 183.792 / 178.583 | 184.541 / 184.708 | 42.875 / 42.188 |
| `obj-repeated-16384` / import | 3329.459 / 3345.729 | 3348.771 / 3358.812 | 2484.334 / 2521.250 |
| `obj-repeated-16384` / prepare | 1210.479 / 1203.125 | 1225.729 / 1182.271 | 490.812 / 487.166 |
| `obj-grid-128` / import | 16812.438 / 17097.812 | 16807.270 / 16898.645 | 7890.479 / 7822.958 |
| `gltf-shared-32` / import | 496.354 / 526.292 | 510.375 / 497.209 | 157.667 / 164.625 |
| `gltf-shared-32` / pipeline | 564.270 / 582.333 | 570.438 / 556.354 | 185.145 / 185.292 |
| `ply-f64-neighbors` / import | 153.062 / 152.562 | 143.917 / 153.500 | 140.730 / 138.667 |

## Complete current-source comparison

Two further ordinary rounds cover all fourteen cases and 110 existing stage/input paths, including
file and memory inputs and the separately built F64 PLY control. All statuses and semantic/precision
checks pass. The [220-row complete export](2026-11-12-implicit-default-deformation-full-lanes.csv)
contains every engine median, IQR, ratio and current 1.2x target. Seventy-two and sixty-eight paths
exceed that target, with sixty-eight repeated identities. This is an unfinished performance result.
The historical FixedEditRoles full comparison belongs to a different source; it is not relabeled
as this build or used to attribute gains to default deformation.

Complete memory-input pipeline medians, microseconds; each cell lists round one / round two:

| Case | Baozi | Assimp 6.0.6 |
| --- | ---: | ---: |
| `obj-repeated-1` | 292.041 / 301.062 | 838.854 / 870.062 |
| `obj-repeated-1024` | 593.312 / 583.833 | 986.312 / 984.084 |
| `obj-repeated-16384` | 4714.396 / 4928.708 | 3177.959 / 3359.521 |
| `obj-grid-2` | 234.625 / 245.292 | 844.395 / 840.188 |
| `obj-grid-32` | 1270.375 / 1293.292 | 1251.917 / 1255.188 |
| `obj-grid-128` | 17869.166 / 17804.500 | 8652.291 / 8637.771 |
| `gltf-shared-1` | 329.334 / 381.000 | 150.270 / 161.167 |
| `gltf-shared-8` | 418.750 / 432.291 | 159.083 / 178.562 |
| `gltf-shared-32` | 595.125 / 586.896 | 197.125 / 209.146 |
| `stl-repeated-1` | 196.145 / 183.271 | 48.958 / 46.188 |
| `stl-repeated-1024` | 257.729 / 244.583 | 95.125 / 92.938 |
| `ply-triangle-1` | 213.750 / 186.375 | 171.605 / 161.917 |
| `ply-f64-neighbors` | 211.812 / 174.958 | 157.917 / 154.105 |
| `ply-points-1024` | 248.542 / 213.167 | 281.021 / 270.833 |

Five separate Darwin whole-child peak-RSS observations retain the existing three-child median,
zero warmups, pipeline/memory endpoint and complete output. All meet the separate 3x RSS limit.
These are whole-process residency measurements, not stage-specific or heap-only storage:

| Case | Baozi bytes | Assimp bytes | Baozi / Assimp, MiB |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 17,186,816 | 26,853,376 | 16.391 / 25.609 |
| `obj-grid-128` | 29,032,448 | 38,043,648 | 27.688 / 36.281 |
| `gltf-shared-32` | 5,619,712 | 3,031,040 | 5.359 / 2.891 |
| `ply-f64-neighbors` | 4,194,304 | 4,472,832 | 4.000 / 4.266 |
| `stl-repeated-1024` | 4,456,448 | 2,818,048 | 4.250 / 2.688 |

Actual input hashes match before/after build and sampling. The builder verifies restoration of
only its 1,666 original isolated inputs and never restores the main tree. Raw evidence uses
`implicit-deformation-{build-manifest,source-inputs,ordinary-summary,final-summary}.json` and the
corresponding memory/complete/RSS report directories under the existing review artifact root.
No competing Cargo, tests, sampler or retained collector runs during either timing campaign.

Continue from actual execution costs and the user's request to use mature Assimp implementation
patterns. Its smooth-normal process reads existing vertex/index arrays and replaces the normal
array without rebuilding the mesh. Baozi's pooled geometry currently copies unchanged payloads
when adding a field. The next ownership decision must remove that coupling using the simplest
concrete representation compatible with real failure/ownership behavior; independent field
sharing is a candidate, not a performance-qualified implementation or a required framework.
The absolute latency goal remains unfinished.
