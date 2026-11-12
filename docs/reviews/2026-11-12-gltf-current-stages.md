# Locate shared GLB's native format stages after service attribution

Freeze accepted source `6ad747d`. Add 18 coarse glTF boundaries to the existing 32 stage clocks,
with all production services active. Use the original complete endpoint repeated 260 times per
child: four excluded, 256 retained. Every observation, scalar width and output size must equal its
child's initial result; the original validator compares the final result with the fixed corpus.
Two rounds use three child averages each for GLB1, GLB32 and STL1 control: 18 children, 4,680
successful full pipelines. No Cargo/tests/samplers overlap. This is warm locating evidence, not a
qualified fresh-child release comparison or Baozi/Assimp ratio.

The first diagnostic build fails because serde does not serialize the enlarged 50-element array;
pass a borrowed slice at that diagnostic output boundary, retain the failure log, and rebuild.
No child ran on the failed build. The isolated source is restored after each build.

The [300-row export](2026-11-12-gltf-current-stage-spans.csv) contains all 50 spans, including the
unaffected STL control. Intervals can nest: normalization includes its eight child stages, and the
full callback includes construction. Do not add inclusive intervals as disjoint total cost.
Medians of three warmed child averages, microseconds:

| GLB32 stage | Round 1 | Round 2 |
| --- | ---: | ---: |
|gltf_admission|65.130|62.758|
|gltf_decode|21.710|21.992|
|gltf_graph_and_appearance_preflight|4.046|4.079|
|gltf_source_preflight|1.661|1.643|
|gltf_name_texture_view_preflight|1.220|1.230|
|gltf_geometry_contracts|4.498|4.512|
|gltf_morph_skin_preflight|0.630|0.644|
|gltf_source_scope|5.938|6.077|
|gltf_load_buffers_sparse|0.195|0.205|
|gltf_normalize|109.400|111.167|
|gltf_external_images|0.027|0.026|
|gltf_appearance|0.580|0.614|
|gltf_geometry|32.701|33.598|
|gltf_morph|0.769|0.857|
|gltf_nodes_cameras|0.858|0.915|
|gltf_animation_skin_deformation|0.477|0.500|
|gltf_source_profile_build|1.903|1.969|
|gltf_source_associate|71.378|71.979|
|import_tables|38.558|38.904|
|import_relations|10.106|10.132|

Whole import is 292.616/294.339 us in this diagnostic. Source association 71.378/71.979 us and JSON
admission 65.130/62.758 us are larger individual format blocks than typed decoding 21.710/21.992 us
or geometry normalization 32.701/33.598 us. Actual tables and remaining relations stay visible;
none of those intervals is a removable budget. The prior service partition is a different
instrumented executable and cannot be subtracted from these phase medians.

The next source read targets how owner provenance is constructed for 32 primitives sharing the
same accessors: repeated closure expansion, identity search, sort/dedup and final directory passes.
Preserve real source identities, exact ranges, semantic links, extras and public owner coverage.
An algorithmic data representation can replace redundant staging without inheriting proofs or
reopening rejected source-owner work-batching. Any actual candidate needs the normal paired
release comparison. The JSON admission path remains a separate priced follow-up.

Diagnostic SHA-256:
`e82359df03582024783745fcdbaee6a3a317a2475b2d6ac5ebf0a900c65e2c3d`.
Local receipts use `gltf-current-stages-*` under `target/review/format-depth-execution/`.
