# Copy typed dense streams through the existing public consumer boundary

Selecting typed DenseF32/F64 loops once per field removes the large grid extraction cost.
Two paired55-path rounds confirm eight improvements and no repeated regressions. Grid128
extract falls from901.626/904.792 to93.542/93.188us, versus Assimp541.084/525.125us.
This also eliminates the extraction tradeoff recorded for native Source dependencies.
The complete current110-path runs still have60 paths above1.2x in each round; import and
changed preparation require further work.

Only the maintained asset consumer's extraction implementation and its tests change. Core
already exposes exact typed `AttributeData` slices and public primitive indices; no new API,
private storage access, generic framework or benchmark mode is needed. `DrawReader` binds
requested fields and checks ambiguity/missing-field policy inside the timed endpoint. Dense
F32 widens exactly; dense F64 copies its bits. Vertex streams gather through authored indices
or visit implicit ordinals, Corner streams copy their native order, and Face streams repeat
per TriangleList/Points occurrence. Sparse/default streams retain existing public sampling.
Separate field passes replace the per-tuple generic callback copy; observation callbacks stay
on their existing general path. No copying, binding, allocation or transform work moves outside
the timer. Applications still own their detached arrays and precision choices.

Existing and focused tests compare complete detached tuples and placements after Scene teardown,
including grid2 and all98,304 grid128 tuples, repeated/unreferenced vertices, Corner seams,
Face fields, Points, F64 neighbors/subnormals/negative zero and mixed/default-only sparse fields.
Empty draws still check field policy but defer numeric width errors; unselected fields remain
unread, and wrong selected width plus callback early-stop behavior remain. The new empty fixture
initially lists equal-semantic domains in the wrong order; fixing that fixture preserves the real
central `AttributeOrder` rejection. All144 asset-consumer tests pass with one existing skip,
strict all-target/all-feature consumer Clippy and format checks. Library source is unchanged
from the [fully validated Source commit](2026-11-12-native-source-dependencies.md).

## Paired ordinary result

Reference is native Source binary `9b5a804...`; build candidate at the identical absolute isolated
path with all current consumer/library inputs, Rust1.95.0/O3/ThinLTO/one-codegen-unit/System/unwind.
Verify candidate inputs and restore all1,666 isolated baseline inputs. Two reversed-order rounds
run20 retained fresh children and three excluded warmups per engine/path. Every original complete
geometry/precision observation passes, without concurrent build/test/sampling. The
[110-row paired export](2026-11-12-native-dense-extraction-lanes.csv) preserves all medians, IQRs,
deltas and ratios. Selected microseconds:

| Input / endpoint | Before R1/R2 | After R1/R2 | Reduction R1/R2 |
| --- | ---: | ---: | ---: |
|OBJ1024 /extract|23.416/23.021|5.479/5.167|17.937/17.854|
|OBJ16384 /extract|318.437/314.771|36.958/37.250|281.479/277.521|
|grid32 /extract|55.875/54.897|9.417/9.417|46.458/45.480|
|grid128 /extract|901.626/904.792|93.542/93.188|808.084/811.605|
|grid128 /pipeline|13978.854/13824.063|12996.209/13058.584|982.645/765.479|
|STL1024 /extract|16.521/16.625|8.021/8.437|8.501/8.188|

OBJ16384 pipeline and PLY1024 points extraction are the other two repeated gains. Zero path
regresses beyond both compared Baozi IQRs twice. Source-derived operation counts alone did not
retain this candidate: normal endpoint results do. Linked inspection also verifies the mechanism.
The three-lane dense F32 indexed loop directly loads indices/scalars, executes `fcvt/fcvtl`, and
stores F64 tuples; the F64 loop directly loads/stores typed tuples. Neither loop calls generic
ListVertices/AttributeRef element sampling. Corner conversion includes native vector instructions.
Generic sampling calls remain in the actual sparse/unsupported fallback branches, as required.

## Complete current qualification

Two new14-case/110-path rounds pass all original complete output/precision observations. The
[220-row full export](2026-11-12-native-dense-extraction-full-lanes.csv) includes file and memory
endpoints.60 paths exceed1.2x in each round,58 repeated;21/20 exceed3x. Counts from older
campaigns are not paired regression evidence. Selected current memory microseconds:

| Input / endpoint | Baozi R1/R2 | Assimp R1/R2 | Ratio R1/R2 |
| --- | ---: | ---: | ---: |
|grid128 /extract|91.167/88.562|544.605/532.521|0.167/0.166|
|grid128 /pipeline|12907.334/12950.271|8279.938/8416.750|1.559/1.539|
|grid128 /import|12872.771/12966.542|7560.417/7509.270|1.703/1.727|
|GLB32 /import|482.042/490.896|156.312/153.854|3.084/3.191|
|STL1 /import|125.062/112.291|18.313/15.854|6.829/7.083|
|OBJ1 /prepare|62.562/59.792|5.417/5.521|11.550/10.830|

Five separate same-method Darwin whole-child RSS cases use three observations per engine:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
|OBJ16384|16351232|26853376|0.609|
|grid128|25395200|38060032|0.667|
|GLB32|5668864|3047424|1.860|
|PLY F64 neighbors|4177920|4456448|0.938|
|STL1024|4472832|2818048|1.587|

All five pass their independent3x RSS criterion. This does not satisfy the1.2x timing goal.
The extraction improvement is an application-side use of existing public typed slices; it must
not be presented as faster parsing, Source construction or changed geometry preparation.
The remaining current measurements point to parser representation/JSON work and small-scene
construction. Next qualify the isolated same-SHA bounded ASCII-input change independently;
continue attribution if it produces weak gains. No package, push or PR is published.

Receipts, source freeze, raw outputs and linked loop observations use `native-dense-extraction-*`
under `target/review/format-depth-execution/`. Candidate SHA-256:
`0df479ee13cb776b8ff2e7098d00fd0867cfaf1138fd14cc276481a1f0eff9c1`.
