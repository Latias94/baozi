# Locate the STL Pipeline cost within each complete call

The [resource-facts comparison](2026-11-16-edit-resource-facts.md) does not establish a latency
gain. Two bounded source reviews also find no new proved deletion on STL1 Import or small OBJ
Prepare. Before choosing another implementation, this observation separates setup, the actual
nested Import, preparation, extraction and cleanup **within one complete Pipeline call**.
It preserves the duties and native-object lifetimes of the original endpoint.

The result narrows the next search. On STL1, Baozi spends substantially more observed time in
setup and Import. Its cleanup interval is similar to Assimp's, and Prepare is submicrosecond.
No component interval identifies a removable duty or a counterfactual saving. In particular,
the previous deletion of an unused Postprocess snapshot cannot explain this request: it
preserves authored normals and returns through the lean unchanged path.

## Method and qualifications

Start from committed `3d9b6139`, with the ordinary caller and pinned Assimp 6.0.6. Copy the source
into one private diagnostic checkout; modify only the Assets comparison caller and the native
probe caller/header. Library implementation, options, topology, sources, work limits, output
validation, allocator and compiler profiles are unchanged. The main checkout remains clean.
Both native programs reuse the same complete preload, setup, import, extraction and destruction
order as their ordinary caller. There is no product prewarming or retained invocation reuse.

The Rust caller reuses its existing Import, Prepare, Extract and outer Pipeline clocks, retaining
the Import-start timestamp to observe setup. Add one cleanup-entry clock. The final stop still
follows destruction of Scene, evidence, plan, importer and IO. Record the remaining same-call
gaps separately; this includes report splitting and the original import-work observation.
The C++ caller adds four internal boundary clocks around the same Native setup/import/prepare/
extract/destruction sequence. Explicit Scene release, Native destruction and local file-input
destruction still precede the outer stop. Emit all diagnostic fields only after the outer stop.

Neither binary is timing-eligible for the ordinary goal. Clock/storage overhead and compilation
or layout effects remain in the observations. The additional clocks are not symmetric in count;
their cost is not subtracted. These are locating measurements in their own context, not a
replacement for the original ordinary results or a complete exclusive function profile.

Use STL1 and STL1024, Position only, authored normals preserved, memory input and the original
analytical/precision validator. For each case/engine/round exclude three fresh children, then
retain twenty. Reverse case order in round 2 and alternate engine order within each child pair.
No agent, build, test or other sampler overlaps collection. Four plain-binary calls establish
the maintained non-time outputs before collection.

All **184 complete diagnostic children plus four plain calls pass**. After removing the two
time fields, every diagnostic JSON output equals its corresponding original engine/case output.
For every diagnostic child, the six nonnegative disjoint intervals sum exactly to its original
outer duration. All 1,018 copied source inputs match the original checkout afterward, and the
three private caller overlays remain frozen. The observation does not alter a library protocol.

## Same-call observations

Values are medians in microseconds, with R1/R2 separate. Each row summarizes the same set of
complete children for that engine and round. Component medians do not necessarily sum to the
outer median, even though the intervals sum exactly within every individual child.

| STL1 interval | Baozi R1/R2, us | Assimp R1/R2, us |
| --- | ---: | ---: |
| Complete Pipeline | 142.5835 / 124.8335 | 41.0835 / 39.6665 |
| Setup | 37.1665 / 33.7920 | 14.5210 / 13.4580 |
| Import | 95.3330 / 81.5840 | 17.3540 / 17.2710 |
| Prepare | 0.5835 / 0.4170 | 0.2500 / 0.3335 |
| Extract | 1.6255 / 1.4790 | 0.6250 / 0.5410 |
| Cleanup | 7.5835 / 6.6250 | 7.8955 / 7.3120 |
| Other gaps | 0.1675 / 0.1670 | 0 / 0 |

Baozi's setup IQR is 6.6980/6.2395 us versus Assimp 3.73925/3.7810. Import IQR is
30.72925/30.0205 versus 3.9270/4.3235; cleanup IQR is 1.66675/1.32225 versus 2.08325/1.2600.
Retain that dispersion when interpreting the medians. No difference between separately timed
Import and Pipeline medians is presented as setup or destruction cost.

| STL1024 interval | Baozi R1/R2, us | Assimp R1/R2, us |
| --- | ---: | ---: |
| Complete Pipeline | 153.8125 / 154.8955 | 84.9170 / 87.5625 |
| Setup | 35.1455 / 36.6250 | 14.1875 / 13.7915 |
| Import | 105.7295 / 104.6875 | 36.8960 / 40.5000 |
| Prepare | 0.5415 / 0.5415 | 1.1670 / 1.2705 |
| Extract | 6.1255 / 6.1875 | 15.7085 / 15.6040 |
| Cleanup | 7.1670 / 7.7080 | 17.4165 / 17.6460 |
| Other gaps | 0.1465 / 0.1675 | 0 / 0 |

The [56-row export](2026-11-16-pipeline-call-boundaries.csv) retains median and IQR for every
case, engine, round and interval. It does not compare an individual first call with a later
reused invocation; every measured child performs the same full fresh Pipeline request.

## Consequences for the next investigation

The small Pipeline gap is not evidence for another cleanup or Postprocess rewrite. Actual
STL1 cleanup is comparable in these programs; for STL1024, Baozi's extraction and cleanup are
already faster. The main observed difference remains in Import, with another fixed difference
in setup. The setup boundary includes `Importer::new()` and compilation of the common limits
overlay through `Importer::plan()`; no serialized format override is submitted. It does not
mean the registry is rebuilt inside the nested Import clock.

The next bounded source read examines whether registry registration/freeze/plan owns unnecessary
intermediate representations or repeated facts. Public reusable-snapshot semantics, real default
codec callbacks and poisoning must be distinguished from immutable descriptor validation before
selecting a coherent simplification. No global builtin cache, alternate validation mode or
source treatment is selected by this interval observation alone. The Import residual, small
changed OBJ Prepare and the current GLB32 extraction regression remain unresolved.

This is diagnostic evidence over already qualified production source. It needs no new workspace
test, package campaign or full ordinary timing round. The ordinary authority remains the
resource-facts report and its 110-path/RSS qualification; the original goal stays active.

Diagnostic SHA-256 values are Baozi
`7b8c93305b948ec9cec5cfac7fcb3dad12a6d1bad081bad0ed836aa9c9502f3e` and Assimp
`36d50473c323df85f9b7db9b0ebc1033f5925c690b3c9c5520f988cbef29281d`.
The native caller links the unchanged original F32 Assimp static library and SDK dependency,
with their hashes recorded. Machine-local `pipeline-call-boundaries-20261116-*` contains the
source overlays, build commands/library identities, all children, checked sums and final receipt.
