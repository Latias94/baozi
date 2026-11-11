# Reject the current OBJ segment range candidate

KTD42 reduces actual OBJ import and pipeline work, but is rejected because repeated
OBJ16,384 extraction regresses in both ordinary rounds. A bounded diagnostic locates
that difference in actual tuple copying, without establishing a concrete cause or
repair. Its one owned isolated source file is restored, and all 1,666 accepted input
hashes match. Main runtime remains `ec1ab0e`; U9 and the goal remain incomplete.

## Actual duplicated storage

Successful parser records partition `ParsedObj::vertex_references` in statement order.
Segment construction consumes adjacent records, flushing on object, primitive kind,
material or channel-layout changes. The baseline nevertheless copies every segment's
references into a second metered vector before geometry materialization.

The single-file candidate stores a source range for Points, Triangles and Polygons,
borrowing the original immutable parsed pool during materialization. Line retains its
real per-statement edge expansion. It adds no cache, directory, unsafe conversion,
dependency or alternative final Scene owner. The parser pool outlives every slice;
final canonical tables continue to own their output.

Logical TopologyCells admission, first-occurrence vertex numbering, Corner attributes,
Face smoothing, object/material/group identity and required color-presence scans stay.
Only the redundant buffer's reservation, copying and copy-only polling disappear.
Remaining record, color, expansion and materialization work retains bounded polling.
For the colorless grid128/repeated16384 shapes, this removes 98,304/49,152 reference
copies and 32,768/16,384 per-record segment reserve calls. These are source-derived
work counts, not a measured allocation or RSS result.

## Behavior and ordinary comparison

All 195 OBJ all-feature nextest tests pass. Strict all-target/all-feature Clippy passes
after preserving the existing inline Line owner with a scoped large-variant reason and
expressing two newly visible slice loops as iterators. Independent correctness review
finds no defects, residual risks or testing gaps. Existing mixed geometry, identity,
colors, negative indices, source-order projection and control/limit cases are reused.

Both workers are built from the same absolute source path with Rust 1.95, opt-level 3,
ThinLTO, one codegen unit, System and unwind behavior. Only `mesh_builder.rs` differs;
all input hashes match before and after building. Two complete 55-memory-lane A/B
rounds use three discarded warmups and 20 alternating Baozi/Assimp pairs per lane,
reversing campaign order in round two. Every retained child passes the maintained
semantic, precision and copied-output checks. No Cargo, tests or profiler runs during
measurement.

Five lanes improve beyond both endpoint IQRs in both rounds. One extraction lane
regresses by the same criterion. Values are median microseconds, with IQR:

| Case and stage | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| repeated OBJ16,384 import | 4,553.188 (163.406) | 4,068.479 (124.198) | 4,618.771 (206.406) | 4,043.875 (196.385) |
| repeated OBJ16,384 pipeline | 6,518.167 (199.344) | 6,022.458 (161.489) | 6,498.771 (135.490) | 6,053.646 (117.509) |
| grid128 import | 20,934.083 (530.530) | 19,957.062 (506.844) | 21,034.959 (331.677) | 20,018.188 (365.719) |
| grid128 pipeline | 22,082.584 (237.323) | 21,176.917 (391.458) | 22,200.791 (430.146) | 21,083.209 (319.479) |
| grid128 prepare | 3.500 (0.302) | 2.958 (0.281) | 3.521 (0.198) | 2.917 (0.208) |
| repeated OBJ16,384 extract | 330.459 (15.750) | 363.062 (13.729) | 331.666 (8.260) | 366.104 (11.302) |

The [complete affected export](2026-11-11-obj-segment-range-lanes.csv) preserves every
lane. Candidate ratios exceed 3x in 24/25 memory lanes. Large OBJ already passes the
absolute target, so its improvement does not close the remaining tiny/glTF failures.
The unchanged preparation improvement is observed but not attributed to less parser
work; it cannot be used to explain extraction's regression.

## Bounded extraction attribution

The actual linked `comparison::extract` starts at the same address in both ordinary
workers and has 6,188 bytes / 1,547 instructions in each. Mnemonics, registers and
immediate values match after removing addresses, encodings and relocation identities.
Its callees move. This does not establish that relocation causes the timing difference,
nor exclude differences in retained data placement after import/preparation.

A separate same-path build pair adds spans only around actual extraction binding and
output allocation, tuple copying, and the remaining transforms/placements. The normal
worker still performs its original import, real preparation, copied output and analytic
observation. Three existing cases use three discarded and 20 retained fresh children per
variant, alternating variants per repetition. All 138 children pass semantics; no build
or profiler runs concurrently. These instrumented observations are not timing eligible.

For repeated OBJ16,384, diagnostic binding/allocation is 1.042 / 1.021 us and remaining
work 1.500 / 1.438 us. Actual tuple copying is 335.500 us (IQR 22.532) for reference and
359.792 us (21.135) for candidate. Its total extraction spans are 338.667 / 363.812 us.
The difference therefore survives instrumentation principally in copying. Grid128 and
GLB32 remain controls; their copy differences do not exceed both IQRs. These spans
locate work but do not identify a removable new algorithm or a specific layout cause.

The diagnostic overlay is removed and all candidate hashes verified before the ordinary
candidate is itself withdrawn. No further reader, inline, alignment or allocator variant
is inferred from this result.

## Source receipts and cleanup

Reference SHA-256 is
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`;
ordinary candidate is
`4258f055a3c8ec93b29d94eb06758a1df227c4d1c3b34213f35b2af43cbb32d9`.
Exact source/patch/build/test/review and ordinary evidence use
`target/review/format-depth-execution/obj-segment-range-*`; diagnostic builds and
observations use `obj-range-extract-attribution-*`. The isolated worker's report
retains the parser-pool partition and lifetime reasoning.

After checking every candidate hash, restore its single owned source from the verified
baseline and verify all 1,666 accepted inputs. Main is never modified. Do not run final
workspace/archive/RSS qualification for this rejected implementation. Accepted source
still has 41/41 complete timing breaches, all 41 repeated, and five passing selected
same-method RSS cases. A structural deletion with targeted gains does not override the
unexplained affected regression.
