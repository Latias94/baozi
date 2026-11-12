# Independently replaceable geometry fields

Base is `856eecc`. The user asks to use mature Assimp implementation patterns and explicitly
permits replacing necessary coupling. Assimp 6.0.6's `GenVertexNormalsProcess.cpp:104,123,226`
reads existing vertex/face arrays and replaces its independent Normal array. `mesh.h` gives
Position, Normal, Color/UV channels and Faces separate storage. Its `BaseProcess.cpp:80` exception
path destroys the partially processed Scene. Baozi adopts the field replacement boundary and
keeps its current original-Scene-on-error behavior.

The former geometry root's F32/F64/U32/I32 pools coupled unrelated field lifetimes and required
Selected to relocate unchanged values. The new geometry root has only five compact directory
buffers. Each attribute directly retains one complete native payload; sparse selectors, values
and defaults stay together. Each present primitive topology retains its actual index/polygon
streams and qualified Vertex domain together. An absent topology has no child, while an explicit
empty stream remains present. No child owns an old geometry root, another attribute or a generation-
local profile ordinal.

Fresh import, Selected and Space use this single representation. Selected shares unchanged
complete fields and topology from its exact bound source. Vertex fields survive topology
projection unchanged; projected Corner/Face fields, generated Normal/Tangent and remapped
indices acquire actual new storage. Space shares unaffected fields and builds converted/permuted
fields, with actual per-field source/result correspondence. Readers resolve current children
once to their original contiguous typed slices. There is no alternate backend, ancestor chain,
scalar provider, owner registry or transferred validation proof.

The existing prepared retained factory admits directory capacities before child preparation.
Every child uses the original execution/account and its existing physical lease. Parent totals
exclude separately charged child storage. Actual source/operation binding, projection checks,
finite writes, sparse/presence diagnostics, profile closure, final control, generation and root
swap retain their boundaries. Replacing a Normal can release that field after its final actual
user drops, without releasing or copying surviving Position/UV/index storage. More child headers,
backing allocations and share actions are real costs and require measurement.

The truthful preparation action contract advances to `typed-scene-preparation-actions/v16`.
Removed preserved-payload copies no longer consume work; new directory/field writes and existing
share actions do. The current catalog revision remains two. Maintained consumers, fuzz and docs
use the new action name without a numeric compatibility conversion.

## Verification boundary

The final integrated source passes the maintained verification gates and is measured below.

- The first Core library check exposes a nonexistent output `run_bounded` call and access to a
  moved non-Copy primitive. The parent uses the existing bounded Copy-action interface and
  captures topology before moving the row. The second all-feature library check passes.
- Formatting first exposes the parent's import placed before a test module's inner doc comment;
  moving that import fixes the fixture syntax. All-target Core compilation then identifies
  three remaining old geometry-builder fixture calls and an unconstrained test-only error type.
  They now use actual retained construction and explicit fixture error types. Formatting and
  the second all-target/all-feature Core check pass.
- The first full workspace run reaches a stale denial assertion that treated an additional
  allowance as the operation's total ceiling. Its expected attempted/limit values now include
  the two actual entry actions; the focused denial test passes without a production change.
- The second full run executes all 2,932 tests: 2,912 pass, twenty fail and six are skipped.
  Space fixtures omitted the existing exact-source execution binding, so genuine sharing returns
  `InvalidSourceSlot`. The fixtures now use the same source-bound execution as production.
  Selected and fresh geometry work assertions are being checked against actual internal retained
  owner/share roles; semantic writer work and total operation consumption are distinct counts.
  Each new owner and shared storage handle consumes the fixture's two actual sharing roles;
  neither backing allocation count nor resize contributes another work action. These exact
  assertions preserve the prior semantic-work limits and do not hide internal consumption.
  All thirty-four focused tests pass, followed by all 2,932 workspace tests (six skipped).
  The red receipts remain recorded. Documentation, lint and independent consumer checks then pass
  serially: 30 doctests, strict workspace and consumer lint, assets 142/1 skipped, scene 9, fuzz
  library 16, all fuzz binaries, formatting and the offline package rehearsal.
- Two independent bounded source reviews find no confirmed production correctness defect across
  ownership/Selected/fresh construction and Space/semantic reading. They record their own source
  hashes and make no executed-test or timing claim. Parent fixture fixes remain separate receipts.

Old test-only Normal/Tangent/Triangulation plans, copied mapping algorithms and nine-capacity
materialization adapters are deleted. Their twenty-three tests become nineteen direct behavior
tests: five obsolete adapter/mapping/control-loop cases are removed and one real rejection case
is split into two. Precision, sparse defaults/presence, generated-value rejection, declaration
text, projection, multi-primitive order and source-first-drop assertions use the actual selection
writer. Real Selected cancellation tests replace simulated adapter loops. Five additional
adapter-only preassertions in actual profile tests are removed; their literal published profile,
provenance, metadata, output and lifetime assertions remain, and projected corner count is
asserted on the actual result. Other fixture migration retains all eighty-five original tests,
with three renamed for field semantics.

Local receipts use `field-owned-geometry-*` under `target/review/format-depth-execution/`.
Source review reports are `field-owned-geometry-{ownership,space}-review.md` under the existing
machine-local execution state directory. Initial failures are retained.

## Performance

Reference is the committed implicit-default-deformation executable, SHA-256
`252836a5c8c06404665795adcdfcda0287fe19d16f23241bd60bdbfad0c799fb`. The field-owned candidate
is `field-owned-geometry-baozi-probe`, SHA-256
`4c863bce08e7a01c759cf618cd84b6121faebe8c73ad590577c1f808ada297de`. Both use the same release,
ThinLTO, one codegen unit, System allocator, unwind mode, corpus, clocks and twenty fresh-child
observations per ordinary lane. The two affected 55-lane rounds have 35/55 and 37/55 paths above
1.2x, 13/55 and 14/55 above 3x, no repeated statistically separated gain and no repeated
statistically separated regression. The affected result therefore does not qualify a speedup.
The [affected A/B export](2026-11-12-field-owned-geometry-memory-lanes.csv) contains all 110
round/lane rows, original medians, IQRs and per-pair differences.

The complete 110-lane result is 71/110 above 1.2x in both rounds, with 70 repeated breaches; the
older complete source was 72/110 and 68/110. Above 3x, the candidate is 21/110 and 23/110 versus
21/110 and 21/110 for that older source. The candidate improves some large OBJ medians but does
not change the overall latency objective. Representative memory-stage medians are below, in
microseconds; each pair is Baozi / Assimp for rounds one and two.

| Case and stage | Round 1 Baozi / Assimp | Round 2 Baozi / Assimp | Baozi Δ from field-free source, R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ 16,384 import | 3409.938 / 2542.625 | 3414.500 / 2532.688 | +84.8 / +91.4 |
| OBJ 16,384 prepare | 1114.583 / 511.812 | 1163.729 / 516.812 | -43.5 / -30.8 |
| OBJ 16,384 pipeline | 4702.042 / 3186.000 | 4695.708 / 3214.541 | -12.4 / -233.0 |
| OBJ grid 128 import | 16335.875 / 7368.917 | 16360.999 / 7624.249 | -546.3 / -473.7 |
| OBJ grid 128 pipeline | 17284.479 / 8394.312 | 17277.958 / 8385.354 | -584.7 / -526.5 |
| GLB shared 32 import | 516.770 / 153.292 | 498.604 / 149.438 | -10.5 / -33.3 |
| GLB shared 32 pipeline | 619.959 / 197.188 | 568.229 / 182.750 | +24.8 / -18.7 |
| STL one facet import | 121.166 / 16.521 | 103.979 / 16.709 | -13.1 / -40.1 |
| PLY F64 neighbors pipeline | 171.562 / 150.625 | 185.063 / 150.521 | -40.3 / +10.1 |

The displayed deltas compare the two complete campaigns and do not establish causal gains;
the matched affected A/B campaign above is the change-isolation evidence.
The 220-row export contains all 110 lanes from each complete round:
[field-owned-geometry-final-lanes.csv](2026-11-12-field-owned-geometry-final-lanes.csv);
machine-local summaries are `field-owned-geometry-final-summary.json` and the two ordinary reports.
The five separate Darwin whole-child RSS medians are: OBJ 16,384 16,777,216 / 26,853,376 bytes
(0.625x), OBJ grid 128 28,655,616 / 38,043,648 (0.753x), GLB shared 32 5,570,560 / 3,047,424
(1.828x), PLY F64 4,128,768 / 4,440,064 (0.930x), and STL 1,024 4,374,528 / 2,818,048
(1.552x), Baozi / Assimp. The separate 3x memory criterion passes.

These measurements compare execution paths, rather than language limits. The local Assimp path
is synchronous and sequential for these cases; missing threads or async do not explain its lead.
Baozi's remaining cost is work on the same CPU path: source decoding and extraction, typed table writes,
central relation checks, retained owner admission and final public extraction allocations.
Independent field ownership removes whole-geometry relocation, but it adds real field headers,
physical leases and sharing actions; it cannot remove parser or public-reader work. Tiny lanes are
dominated by fixed session and owner costs, while large OBJ/GLB lanes are dominated by actual
format and table work. Async scheduling would add overhead to these single-file latency lanes;
independent files can already run in separate sessions for throughput.

Retained physical accounting remains necessary: it enforces configured capacity, actual backing
reconciliation, last-owner release, cancellation cleanup and immutable result lifetime. The
removed schema, replay proof, fallback publication and copied geometry products were protocol
costs and have already been deleted. The next optimization should target a measured writer
boundary, such as bounded finite-value validation/copy and the public extraction contract, while
keeping typed source errors and cancellation. A second accounting backend or a general async or
thread pool is not justified by these numbers.
