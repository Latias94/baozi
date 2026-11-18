# Preserve one typed postprocess rejection cause

Every postprocess entry now returns `PostProcessRunError::Rejected` with the
requested operation, original typed cause and resource usage, or `Invocation`
with the operation and the original startup or finalization failure. The five
operation-specific failure wrappers, private edit cause and outgoing control
projection are gone. Core compile errors keep their original source chain.

Polygon rejection from either direct normal or tangent generation now carries
`UnsupportedTopology(Polygons)`. A tangent dependency failure while generating
normals identifies the requested `GenerateNormals` operation. Startup denial
carries the two attempted and completed discovery actions. The existing tests
also cover numerical locations, budget denial, late cancellation and the caller's
ability to keep using the original Scene after a failed edit.

## Verification

Rust 1.95 nextest passes 35 focused cases, 359 PostProcess cases with two existing
skips, and 2,936 workspace cases with six existing skips. All 29 workspace
doctests pass. Assets passes 145 with one existing skip, Scene passes ten,
including the independent format, and fuzz passes 16 with all binaries compiling.
Workspace and consumer formatting checks and `git diff --check` pass.
Strict all-target, all-feature workspace Clippy passes.

The offline rehearsal builds and runs twelve extracted-package configurations.
The independent format passes eight tests. Direct glTF conformance passes eight
with one existing ignore. Ten archives contain 613 Rust files and ten README
files whose member sets and bytes match the frozen source.

## Paired comparison

The reference is `3d62e3658f84b6f6a171f8be68ea3d9c8eb0ae30`. The ordinary
candidate SHA-256 is `db978d89278b5872d3f4be4caea5fb254cadeb7ee03928d543a39118089d2858`.
Both use Rust 1.95, O3, ThinLTO, one codegen unit, System and unwind. Assimp is
6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`. The 32 memory paths keep
the original corpus, policies and semantic checks. Each round records 20 fresh
children after three warmups. Round two reverses the source order.

| Endpoint | Reference R1 / R2 (µs) | Candidate R1 / R2 (µs) | Reference IQR R1 / R2 (µs) | Candidate IQR R1 / R2 (µs) |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare | 30.7085 / 28.6250 | 28.9170 / 30.0835 | 9.1460 / 10.8325 | 9.9478 / 8.3960 |
| STL1 Import | 61.7500 / 58.8125 | 65.8335 / 57.1250 | 16.2918 / 21.5728 | 20.7603 / 16.6358 |

Zero paths improve or regress by at least one microsecond beyond both IQRs in
the same direction in both rounds. The [paired rows](2026-11-18-single-postprocess-cause-paired.csv)
retain all 64 observations and their same-run Assimp values.

## Full comparison

Each of the two 14-case runs passes the original correctness checks on all 110
paths. Baozi is faster on 60 and 59 paths and within 1.2x on 69 and 67. Forty
identities exceed 1.2x in both rounds. The same three paths exceed 3x in both
rounds. Their medians and selected larger endpoints are shown here. The
[complete rows](2026-11-18-single-postprocess-cause-complete-lanes.csv) retain all
220 medians, IQRs and unrounded ratios.

| Endpoint | Baozi R1 / R2 (µs) | Assimp R1 / R2 (µs) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 26.8545 / 28.3540 | 5.2295 / 5.0205 | 5.135 / 5.648 |
| OBJ1 Prepare, memory | 29.7080 / 30.1255 | 4.9795 / 4.9785 | 5.966 / 6.051 |
| STL1 Import, memory | 59.5415 / 58.7085 | 14.8960 / 14.0205 | 3.997 / 4.187 |
| GLB32 Import, memory | 246.4795 / 263.6045 | 155.0835 / 160.7915 | 1.589 / 1.639 |
| Grid128 Pipeline, memory | 10,690.6875 / 10,613.7915 | 8,648.3125 / 8,597.1875 | 1.236 / 1.235 |
| OBJ16384 Extract, memory | 42.5630 / 41.5210 | 179.9375 / 182.7295 | 0.237 / 0.227 |
| PLY F64 neighbors Import, memory | 76.9585 / 92.6665 | 125.6670 / 129.5415 | 0.612 / 0.715 |

All five Darwin peak RSS cases satisfy 3x with the same three-child Pipeline
method. [The RSS rows](2026-11-18-single-postprocess-cause-rss.csv) give byte counts.

| Input | Baozi (MiB) | Assimp (MiB) | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.953 | 25.641 | 0.583 |
| Grid128 | 24.297 | 36.312 | 0.669 |
| GLB32 | 4.672 | 2.906 | 1.608 |
| PLY F64 neighbors | 3.578 | 4.266 | 0.839 |
| STL1024 | 3.703 | 2.688 | 1.378 |

The three small-input timing paths keep U9 open. The retained change addresses
error ownership and diagnostics. The paired timings leave its speed effect
unresolved.

Machine-local `single-postprocess-cause-20261118-*` records the raw observations,
verification, binary identities and source hashes.
