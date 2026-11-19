# Bind PLY vertex UV columns before decoding rows

Two PLY files have identical triangles and named scalar values. One declares
`s,t,u,v` and the other declares `u,v,s,t`. With `s,t=(0.75,0.5)` and
`u,v=(0,1)`, the old Baozi and Assimp 6.0.6 each emit UV `(0,1)` from the first
file and `(0.75,0.5)` from the second. The fixed Assimp decoder associates
recognized scalar properties with indexed destinations, overwriting the
destination ordinal when it finds another alias. Baozi made the equivalent
choice while decoding every vertex row.
[Pinned Assimp vertex decoder](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/Ply/PlyLoader.cpp#L319-L394)

Commit `9fcced85` chooses the primary pair during property binding. The
first complete spelling in `s/t`, `u/v`, `texture_u/texture_v` supplies
Texcoord 0. If no spelling is complete, the same priority selects each
available component. Extra scalar aliases go through the existing custom
writer with their original source name and type. Duplicate occurrences of
the same UV property name report `ply.invalid_schema` at the second
declaration. The ASCII and binary row paths share the bound destinations.
This removes their per-row built-in property-name dispatch. Bounds and
storage admission include the additional retained custom columns.
[PLY profile](../formats/ply.md#supported-import-profile)

The same two files read back `(0.75,0.5)` in both orders in the release
comparison worker. The before worker is `1c69fc3f`, SHA-256 `2f0af345…`.
The after worker is `9fcced85`, SHA-256
`443ecddf38daf57d2e029bdf05988082b1ff359c5cf006f7ea90d7f0fb90961e`.
The fixed Assimp worker reads the same input bytes and retains its two
original results. This comparison observes values through the public
extraction route.

The three new regressions fail on the old parser and pass on the new
parser. Together they cover ASCII and both binary byte orders, exact F64
negative-zero bits, an integer beyond exact F32 representation, incomplete
alias priority and the duplicate-name diagnostic. Conventional single-pair
UVs, partial-channel policy and Face Corner UVs pass the existing suite. All
109 PLY tests pass under Rust 1.95.0, run
`d6fb93ab-8173-4bdc-b23f-48925c581bd7`. Strict PLY Clippy and format checks
also pass. The first build of the test uses a missing helper import and
stops before execution. The corrected test uses `ResourceLimits::default()`.
[Public regression cases](../../crates/baozi-format-ply/tests/precision.rs)

Machine-local input, output and test receipts are in
`target/review/format-depth-execution/ply-uv-aliases-20261119`. The file
`ply-uv-binding-20261120-candidate-source-inputs.json` records the 607
associated runtime inputs under the same evidence root.
