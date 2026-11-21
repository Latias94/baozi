# Bind OBJ materials at first geometry use and retain edit facts once

## OBJ owns material identity where it writes geometry

`73db1eeb` assigns the local material ID on the first point, line or face that uses the active `usemtl` spelling. Consecutive geometry under the directive reuses that ID. The parsed material-name table contains the names that will actually receive output rows. The builder reads those names in ID order. This removes the pass over every geometry record, the second name-to-ID array and the duplicate material field on each built segment. The original Grid128 case has 32,768 faces and no material use, so the material build visits zero rows. [OBJ profile](../formats/obj.md#import-behavior)

The declaration still undergoes text and string-length checks. All explicit `mtllib` requests keep their original order before material construction, including libraries declared after the geometry. A used undefined name still produces one placeholder and one diagnostic. An empty directive clears the binding. The regression covers bare and commented empty directives, one real material row and restored binding to the same ID. Mixed point, line and face use and interleaved reuse preserve recorded IDs. The forward and trailing name tests exercise 64, 128, 256 and 512 materials. Two unused same-width tails on the old implementation consumed 62,167 and 61,719 attempted work units with 64 materials. The updated test accepts the same attempted work for early, late and entirely new unused names, and verifies the actual output material and position rows. Tight work budgets measure the new sequence of actual work.

Assimp 6.0.6 gives each face the active material while parsing and appends it to the active mesh. Its declaration handling chooses a default or named material earlier. Baozi keeps first actual use ordering and resolves MTL data after parsing, which allows a later library declaration to satisfy an earlier use. [Pinned Assimp face writer and material handling](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/Obj/ObjFileParser.cpp#L665-L735)

## Common edits reuse actual statistics and generations

`5c88f305` carries the primitive-table counts determined during selected field and topology mapping through installation. A coordinate conversion keeps the original counts because it changes values and index order without changing cardinality or topology kinds. The old field-change recount is removed from single, sparse and batch paths. The report derives its output generation from the input operation on unchanged success or from the committed effects on changed success. The original rollback, generated field qualification and control polls continue to own their observed duties. [Edit contract](../adr/0032-postprocess-remap-and-derived-data-contract.md#one-consuming-direct-edit)

The read-only source review confirms that original small Preserve preparations enter no edit transaction, allocate no vectors and visit zero primitive rows. The three source-level control checks cover initial admission, entry to final delivery and return from final delivery. A unit test exercises each real cancellation point. A changed OBJ1 preparation additionally qualifies and installs an owned Normal field and commits its generation. The earlier native captures locate its additional work outside normal arithmetic, while the STL1 recording and same-binary intervention establish a first-use executable-page contribution. [Small endpoint attribution](2026-11-21-small-endpoint-follow-up.md) · [First-use intervention](2026-11-15-ordinary-first-use-cost.md#first-access-to-the-actual-image-pages)

## Independent area control

`6b05fa34` computes each comparison cross component with a compensated difference of products. For the published F64 PLY control, the two original workers report area 0 at the first corner order and 0.5 at the other two. The expected determinant is `B² − (B − 1)(B + 1) = 1`. Both current workers return 0.5 for each cyclic start at Import, Prepare, Extract and Pipeline, a total of 24 observations. This runs after the endpoint clocks. The Assimp source is the same pinned 6.0.6 commit. The native comparison wrappers were rebuilt with the corrected observer in a Git-verified detached reference checkout. [Observation contract](../testing/assimp-comparison.md#observation-and-semantic-evidence)

## Paired runtime evidence

The builds for `6b05fa34`, `5c88f305` and `73db1eeb` use one isolated absolute source directory with Rust 1.95.0, O3, ThinLTO, one codegen unit, System and unwind. Both Asset observers and the Assimp 6.0.6 wrappers use the same corrected area formula. The build manifests bind each executable to its 606 source inputs. Only the shared edit production paths differ in the first pair. Only four OBJ production files differ in the second. Each round retains 20 fresh children per engine after three excluded warmups, and reverses the order of the two Baozi builds in round two. A repeated change exceeds both Baozi IQRs and at least 1 µs, or 150 ns for Extract, in both rounds. [Paired medians and IQRs](2026-11-21-obj-material-first-use-paired.csv)

| Matched memory path | Baozi before, R1 / R2 | Baozi after, R1 / R2 | Assimp with the after build, R1 / R2 |
| --- | ---: | ---: | ---: |
| Shared edit changes · OBJ1 Prepare, µs | 26.250 / 26.542 | 23.792 / 24.167 | 5.375 / 4.792 |
| OBJ material binding · OBJ16384 Pipeline, ms | 2.910 / 2.929 | 2.807 / 2.768 | 3.370 / 3.384 |
| OBJ material binding · Grid128 Import, ms | 9.899 / 10.029 | 9.817 / 9.921 | 7.752 / 7.769 |
| OBJ material binding · Grid128 Extract, µs | 92.833 / 91.917 | 238.792 / 233.730 | 530.479 / 530.625 |

None of the 36 shared-edit paths clears the repeated change threshold. The 20 OBJ paths contain one repeated improvement and one repeated regression. Grid128 Import and Pipeline changes stay within dispersion. Each paired model, output and precision check passes. In the full Assets workflow, Grid128 import ledger peak decreases from 19,400,766 to 19,138,622 B with the same work count, mesh bounds and 16,641 output vertices. Whole-process RSS is reported independently below.

### Grid128 writes into newly mapped output pages

Both original memory Extract workers produce 98,304 tuples, 6,291,592 logical bytes and 6,291,680 B of capacity. The two Extract functions occupy 7,024 B each at the same linked offset. The source diff is confined to OBJ import. The Processor Trace virtual-memory exports show **217 Zero Fill records in the new Extract call stack** across 3,555,328 B, involving the field-copy stores and one system allocator segment operation. The old capture has zero VM records tagged with that stack. The traces verify both executable UUIDs, worker success and output semantics. Unstacked VM records are excluded. The reference instruction-interval export timed out, so the attribution uses the completed VM exports. Their recorded service durations belong to the instrumented calls.

An isolated trial releases the parsed position, color, vertex-reference and primitive buffers after segment construction. It reduces Grid128 memory Extract from 242.563 / 243.834 to 191.250 / 189.771 µs in that trial's reversed pair. The actual whole-import ledger peaks stay at 19,138,622 B for Grid128 and 7,800,943 B for OBJ16384. Grid128 Pipeline slows from 9.866 / 10.040 to 10.455 / 10.485 ms, with a repeated Import regression as well. The production source retains `73db1eeb`. Allocation lifetimes can move costs between stages. The two observed captures establish the extra page materialization on this host. They leave the reason for the allocator's different page reuse and the exact share of the ordinary timing gap unresolved. [Earlier same-code allocator identity control](2026-11-16-allocator-code-identity.md)

### Current small-file traces

Four Processor Trace captures use the final `73db1eeb` and pinned F32 Assimp executables with the original memory requests. The worker results pass model and precision checks. The qualified function intervals contain zero trace gaps.

| Qualified interval | Baozi instructions | Assimp instructions | Baozi / Assimp main code pages with cache-hit events |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare function | 18,735 | 7,794 | 17 / 2 |
| OBJ1 normal generator subtree | 3,460 | 4,343 | — |
| STL1 Baozi import session and Assimp import wrapper | 57,142 | 85,356 | 34 / 3 |

Within Baozi's OBJ1 Prepare function, the Core edit materialization subtree retires 4,739 instructions. Its field-retention writer accounts for 2,949 of those. Assimp's generator writes the mesh's final normal field in its own interval. The STL counts use the captured function boundaries. Baozi's caller also performs storage-policy setup before the session within the Import clock. These counts and fault locations establish where the profiled calls execute. Ordinary medians measure the endpoints separately. The raw captures and UUID-qualified summaries use the `obj-materials-small-endpoints-20261121` prefix.

## Complete current timing and memory

`73db1eeb` uses ordinary Baozi worker SHA-256 `6ae670fb0e6d201e3ebd7334dfce22aca0ebaa96ea297ada00938a8e5f93b492`. Both rounds pass all original model and precision checks across 14 cases and 110 paths. Each has **69 paths within 1.2×**, with **four and two above 3×**. Only OBJ1 Prepare in file and memory mode exceeds 3× twice. [All 220 medians and IQRs](2026-11-21-obj-material-first-use-complete.csv)

| Path | Baozi µs, R1 / R2 | Assimp µs, R1 / R2 | Baozi / Assimp, R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 23.2495 / 23.1665 | 5.1660 / 5.0625 | 4.500 / 4.576 |
| OBJ1 Prepare, memory | 23.9170 / 21.5830 | 5.0205 / 4.6870 | 4.764 / 4.605 |
| STL1 Import, memory | 52.7920 / 49.6460 | 15.0415 / 16.6670 | 3.510 / 2.979 |
| STL1 Prepare, file | 0.9795 / 1.0000 | 0.2920 / 0.3750 | 3.354 / 2.667 |
| OBJ1 Pipeline, memory | 154.9585 / 150.4165 | 766.6670 / 770.0210 | 0.202 / 0.195 |
| OBJ Grid128 Import, memory | 9,885.1245 / 9,859.4370 | 7,656.7500 / 7,754.3960 | 1.291 / 1.271 |
| OBJ Grid128 Pipeline, memory | 10,194.5005 / 10,165.7715 | 8,525.3540 / 8,604.8545 | 1.196 / 1.181 |
| OBJ Grid128 Extract, memory | 235.2920 / 243.0415 | 523.2285 / 538.4375 | 0.450 / 0.451 |
| GLB32 Import, memory | 224.6250 / 254.8125 | 133.9790 / 159.3750 | 1.677 / 1.599 |
| OBJ16384 Extract, memory | 41.1250 / 41.7500 | 171.6460 / 177.4165 | 0.240 / 0.235 |

The five memory Pipeline RSS comparisons use three fresh children per engine with Darwin `/usr/bin/time -l`.

| Case | Baozi median (IQR), B | Assimp median (IQR), B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 12,484,608 (0) | 26,886,144 (8,192) | 0.464 |
| obj-grid-128 | 29,114,368 (8,192) | 38,109,184 (1,015,808) | 0.764 |
| gltf-shared-32 | 4,718,592 (0) | 3,014,656 (8,192) | 1.565 |
| ply-f64-neighbors | 3,719,168 (0) | 4,489,216 (0) | 0.828 |
| stl-repeated-1024 | 3,751,936 (8,192) | 2,834,432 (8,192) | 1.324 |

## Verification

Core and Postprocess pass 1,162 tests with six skips, including unchanged control, changed edit, sparse selection, bulk lowering and space conversion. OBJ passes 214 tests, including the exact budget, mixed geometry, late MTL and independent texture source controls. On the final source, Assets passes 16 comparison and selected OBJ tests, including every Grid128 tuple after the native Scene is destroyed. Eight facade geometry tests pass, covering convex rotation and smoothing. Both targeted placement tests pass. Strict affected Clippy and workspace formatting pass. Assets strict Clippy passed for the observer change. The pinned Assimp CTest variants pass ten and seven cases including analytic area. The earlier full workspace and consumer qualification is associated with its original source snapshot. [Earlier qualification](2026-11-21-smoothing-and-geometry-qualification.md)

All ten actual archives match 619 Rust files and ten READMEs byte for byte, with twelve successful offline configuration builds and runs. The independent format and direct glTF each pass eight archive tests, with the one export-only glTF skip. Source, raw timing, RSS and archives are under `target/review/format-depth-execution/obj-materials-qualification-20261121-*`. The VM evidence uses `obj-material-grid-extract-20261121-*` and the retired trial uses `obj-retire-parsed-scratch-20261121-*`.

U9 remains open on the original per-path timing criterion.
