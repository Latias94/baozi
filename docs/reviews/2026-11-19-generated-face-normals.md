# Store independently generated normals once per output face

The independent emitter already computes one qualified normal per output
triangle. It previously copied that result into three Corner rows, initialized
those extra rows and qualified them again during final field retention. The
Scene already supports Face attributes and application tuple expansion. Use
that actual domain for the generated result.

The existing projected-input `needs_grouping` decision remains authoritative:
Flat and independent Smooth (nonindexed input or one indexed triangle) retain
F Face rows. General shared Smooth retains its actual direct Vertex or grouped
Corner output. No new eligibility pass, format rule, welding, normal algorithm,
public mode, compatibility route or representation cache is introduced.

The four production changes are the independent kernel's output shape and
destination, adapter allocation/domain, generated tangent indexing and Core's
generated Face cardinality. The original Vec and reservation still move directly
into final storage through the preceding
[ownership implementation](2026-11-19-generated-field-ownership.md). Generated
Face values use output triangle indices; authored Face values use their original
source-face relation when lowering. Source descriptors, surviving field mappings,
metadata and topology evidence keep their existing owners.

## Assimp reference and retained behavior

Pinned Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426` computes a
face result, distributes it into vertex storage and can split reused vertices in
`GenFaceNormalsProcess.cpp`. Baozi's actual Face domain can preserve that result
without duplicating values in canonical storage. Application tuple packing still
expands the normal at each corner and preserves source-vertex identity and seams.
This is a model difference, not an Assimp timing result.

F32 exact-source products, complete logical F64 scale including unused and sparse
positions, output precision, unit/sign constraints and the original source error
coordinates remain. Independent Smooth's error still reports its original
vertex/group/first corner; a Face destination index does not replace provenance.
General shared Smooth retains compensated accumulation and its original ordering.
Initial/final control, actual budget admission, first trusted failure and unchanged
input Scene on rejection remain. No source is fabricated for generated fields.

An independent face stores one output instead of three. Literal bounded control
costs follow those actual stores; initialization/orientation and retained
qualification follow F rows. The 66-face adapter case changes from eleven actions
to six without compatibility charges. The potential logical Normal payload changes
36F to 12F bytes for F32 and 72F to 24F for F64. These are static representation
facts, not measured total peaks, RSS or elapsed benefits.

## Executed checks and current limits

Core's three focused cases pass, including two source polygons lowering to four
triangles with generated normals `[Z,Z,Y,Y]` while authored Face colors follow
their original two-row projection. Wrong source-polygon cardinality is rejected.
The initial new fixture read an existing secondary color from primary storage;
only the test was corrected, and its original failure remains recorded.

The first all-feature Core/Postprocess/STL suite runs all 1,200 tests: 1,199 pass,
one fails, with six existing skips. The failure is an old selection-adoption
denial assertion still deriving capacity for three normals. It now derives the
one-Face-row capacity and keeps exact dimension/value/limit, input Scene and
cleanup checks. Compilation also exposes three unreachable wildcard branches
after all real domains are covered; those branches are deleted.

That run passes the actual combined/later-tangent four-output-face regression,
F32/F64 precision, metadata, space reflection, cancellation and ownership cases.
After the exact-capacity test fix and wildcard cleanup, the complete workspace
passes all 2,972 tests with six existing skips across 168 binaries, run
`f1c31235-2c6a-4efb-a51f-dd133d156f98`. All thirty documentation tests and
strict workspace all-target/all-feature Clippy with `-D warnings` pass.
Assets passes 146 tests/one existing skip and strict all-target/all-feature
Clippy. Scene passes ten, fuzz passes sixteen library tests and all binary
checks; independent Assets/Scene/fuzz formatting passes. All checks use the
same 1,071-input freeze.
The ordinary release binary is built with 603 frozen inputs, SHA-256
`adbf5d44da89d4bd79bef1f97f56e927565ca07cf97eda58974e02c494ec73f4`;
the builder restores only its isolated source after building.
All source workers are closed; only main runs the serial root toolchain.

## Actual public-workflow storage

Use the preceding ownership study's same two fixed 16,384-triangle inputs,
public Assets CLI, Flat normal intent and source-space assumptions. Each version
has three fresh successful children per model. Model observations agree and
each version's counters are identical across its three children. This metric
is the maximum of the complete workflow's independent postprocess-operation
peaks, including later space conversion; it is not process RSS or an isolated
preparation peak. All agents, builds, tests and other collectors end first.

| Input | Owned Corner reference bytes | Face bytes | Reduction | Work actions before / after |
| --- | ---: | ---: | ---: | ---: |
| F32 OBJ | 1,049,248 | 459,512 | 589,736 (56.206%) | 205,129 / 101,580 |
| F64 PLY | 2,097,855 | 656,151 | 1,441,704 (68.723%) | 205,711 / 102,182 |

The reference already adopts one generated allocation; these are incremental
representation results, not a second claim for removing duplicate backing.
Actual capacities, fixed overhead and which operation supplies the maximum
mean the total peak reductions need not equal the logical payload's two-thirds.

Keep the earlier study's original fixed preparation bounds unchanged. At
851,968 bytes, both F32 versions succeed. At 1,441,792 bytes, the owned-Corner
F64 reference rejects and the Face candidate succeeds with the same returned
model. The earlier separate 2 MiB exploratory bound is unnecessary here and
is not substituted for this fixed-budget result. Later space conversion keeps
its existing independent limits.

## Matched time and workload scope

Two reversed original32-memory comparisons pass every original model/precision
oracle, with twenty retained fresh children after three excluded children per
engine/path. They establish **zero stable gains and zero stable regressions**:
no same-direction change exceeds both endpoint IQRs in both rounds. The
[64-row export](2026-11-19-generated-face-normals-paired.csv) keeps absolute
medians, IQRs and same-round Assimp controls. Most large workloads in that subset
retain authored normals or use shared Smooth; they do not establish elapsed cost
for the large independent Flat emitter. No small-call repair follows.

After that result, declare a separate matched measurement of the same two large
Flat models used for storage. Use the existing public CLI's `postprocess_micros`
clock without changing code or subtracting time: normal preparation and later
space conversion are inside; Import and application packing are outside.
Resolution is integer microseconds. Each binary/model/round uses twenty retained
fresh children after three excluded children; reverse binary order in round two.
All 184 complete children pass the same previously established output-model
observations. Builds, tests, agents and other collectors have ended.

Microsecond medians (IQR), round one / round two:

| Flat input | Owned Corner reference | Face candidate | Reduction |
| --- | ---: | ---: | ---: |
| F32 OBJ, 16,384 faces | 2,344.5 (59.25) / 2,384.0 (96.75) | 1,362.0 (50.50) / 1,399.5 (54.75) | 41.907% / 41.296% |
| F64 PLY, 16,384 faces | 3,228.5 (250.25) / 3,272.0 (63.75) | 2,126.0 (47.25) / 2,196.5 (78.75) | 34.149% / 32.870% |

Both workload gains exceed both endpoint IQRs in both rounds. The
[four paired rows](2026-11-19-generated-face-normals-flat-workflow.csv) preserve
absolute values and decisions. This is a separately declared Baozi-version
comparison over a public complete postprocess workflow. It is not an Assimp
result, original110 replacement, pure kernel time, whole Pipeline time or RSS.

Retain the complete representation cut: actual data and work reduction, measured
Flat workflow gains, passing behavior/consumers and no repeated original32
regression. Those gains do not repair the original small-call failures.

## Complete current-source qualification

Ten actual offline archives match 615 Rust members and ten READMEs byte-for-byte.
All twelve feature configurations, independent-format eight and direct glTF
eight/one existing ignore pass. The 1,071 qualification and 603 ordinary source
inputs stay unchanged through all qualification and collection. No format breadth,
dependency, compatibility version, push or PR is added.

Both original fourteen-case/110-path rounds pass every model and precision
oracle. Baozi is faster on 63/59 paths and within 1.2x on 72/66. There are 38/44
paths above 1.2x, 38 repeating; 11/10 exceed 3x, eight repeating. The
[220-row complete export](2026-11-19-generated-face-normals-complete-lanes.csv)
preserves every median and IQR. Threshold crossings between separate complete
campaigns are not a paired treatment result; the actual paired old/new screen
above remains neutral.

Current memory endpoints, microseconds, round one / round two:

| Endpoint | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ1 Prepare | 26.0420 / 27.7915 | 4.3330 / 4.8545 |
| STL1 Import | 56.4580 / 77.5005 | 14.9165 / 17.8120 |
| GLB32 Import | 232.2505 / 261.7915 | 142.4585 / 156.5210 |
| Grid128 Pipeline | 10,491.2920 / 10,433.1880 | 8,464.3755 / 8,492.9790 |
| OBJ16384 Extract | 43.1250 / 44.2920 | 176.0630 / 174.6460 |

The eight repeated above-3x paths remain explicit: OBJ1 Prepare file/memory,
GLB1 Extract file, STL1 Import memory, STL1 Extract memory, PLY1 Extract
file/memory and F64 PLY Extract file. Other per-round failures remain in the
complete export. The principal small-call gap is unresolved.

All five same-method Darwin whole-child Pipeline RSS median ratios pass 3x.
These three-fresh-child observations are separate from operation storage and
the large Flat timing task. The [exact-byte export](2026-11-19-generated-face-normals-rss.csv)
keeps their original units:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,613,952 | 26,869,760 | 0.581 |
| Grid128 | 25,460,736 | 38,092,800 | 0.668 |
| GLB32 | 4,898,816 | 3,047,424 | 1.608 |
| F64 PLY | 3,768,320 | 4,472,832 | 0.842 |
| STL1024 | 3,899,392 | 2,818,048 | 1.384 |

This qualifies the complete Face-normal representation and real consumers.
The parent goal remains active with its original timing failures and 1.2x
aspiration. Machine-local `generated-face-normal-20261119-*` retains every
initial failure, source freeze, binary, child, package and summary. The user's
independent review draft remains unread, unchanged and unstaged.
