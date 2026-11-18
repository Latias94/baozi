# Retain edit correspondence for topology changes

The asset pipeline reads disposition, resource usage and reconstruction count,
then extracts fields from the final Scene. The previous geometry report owned
a row for every selected primitive. Core now counts actual field effects
during replacement planning and admits detached buffers for topology changes.
Callers can resolve a surviving input primitive in the accepted Scene and read
its actual fields. The report retains Corner and Face correspondence for
applications that own data outside the Scene.

Assimp 6.0.6 returns the edited Scene from `ApplyPostProcessing`. Baozi uses the
same final-Scene read pattern and carries scalar effects and the actual topology
relation. Core still completes budget, control and generation admission before
committing the edit. The report's checked primitive lookup resolves the same
logical mesh and local primitive and validates both generations. Caller-owned
history can use the original selection and fields read from both generations.

## Ownership and behavior

The checked selection plan counts actual Normal and Tangent writes,
replacements and Tangent removals. Replacements count as writes. It sizes
the remap buffers from actual lowering requests and removes the separate
aggregate sizing pass and per-target offset mirror. Each lowered primitive
uses its checked source bounds and ranges in the completed Corner and Face
buffers. The buffer writer admits and reconciles actual capacities and
preserves partial-copy cancellation. Field-only completion moves the inline
effects through the same transaction and skips detached storage admission.

`GeometryPreparationReport::field_effects()` and `selected_target_count()`
replace the per-target field history. `remaps()` lends the lowering views in
canonical order. `resolve_primitive()` resolves changed, unchanged and
unselected surviving primitives in the accepted generation. Each generated
attribute ID comes from its final field. The same effects representation serves
preparation, triangulation, normal generation and tangent generation.

The final tests exercise a field-only edit at zero evidence capacity, a
topology edit at its exact capacity and an original typed Ledger rejection
one byte below. Additional cases check the cancelled copy prefix, detached
Corner and Face data, later and foreign generations, and Tangent-only writes.
The façade, Scene and Assets consumers and fuzz lifecycle now exercise the
new readers. An intermediate compile error identified an old cancellation
assertion on report length. The succeeding run identified a field-only fixture
that required the deleted allocation. The final fixture uses a real quad
remap and verifies the original Scene and typed completed usage on failure.

Workspace nextest passes 2,938 tests and reports six existing skips. Assets
passes 145 with one existing skip. Scene passes ten, including the independent
format. Fuzz passes sixteen library tests and all binaries compile. Workspace
and independent formatting checks pass.

All 29 workspace doctests and strict all-target, all-feature Clippy pass.
The offline registry rehearsal runs twelve feature configurations,
eight independent-format tests and eight direct glTF tests with one existing
ignore. Ten archives match all 616 Rust members and ten README files byte
for byte.

## Ordinary paired comparison

The reference is `f08eeecadc014f3b631d6cbfb67199ced6b58d90`. The ordinary
candidate SHA-256 is `0c7530f6ddbe18921afb2b353cfa3be31bd45ac5513a033fc5ba85a216264a39`.
Both use Rust 1.95, O3, ThinLTO, one codegen unit, System and unwind. The matched
32 memory paths retain the original semantic checks and comparison endpoints.
Twenty measured children follow three warmups for each path and engine.
The second round reverses the source order.

| Endpoint | Reference R1 / R2 (µs) | Candidate R1 / R2 (µs) | Reference IQR R1 / R2 (µs) | Candidate IQR R1 / R2 (µs) |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare | 32.4370 / 31.5000 | 26.3750 / 29.2500 | 5.6045 / 10.7603 | 10.3330 / 9.5935 |
| OBJ16384 Prepare | 573.6040 / 578.9995 | 571.6250 / 566.6250 | 12.2080 / 28.2073 | 17.2400 / 26.4683 |

The repeated-change gate requires a delta of at least one microsecond that
exceeds both IQRs in both rounds. It finds zero repeated gains and zero
repeated regressions. The [paired rows](2026-11-18-topology-only-edit-evidence-paired.csv)
record the complete values. The ownership improvement eliminates mandatory
field-history storage and fixes what survives in the public report.

## Full absolute comparison

The two 14-case runs pass the original correctness checks on all 110 paths.
Baozi is faster on 59 and 57 paths, and within 1.2x on 66 and 69.
Forty-one paths exceed 1.2x in both rounds. The same three paths exceed 3x
in both rounds. The [full rows](2026-11-18-topology-only-edit-evidence-complete-lanes.csv)
record each median and IQR.

| Endpoint | Baozi R1 / R2 (µs) | Assimp R1 / R2 (µs) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 28.7705 / 27.4585 | 5.1665 / 4.7710 | 5.569 / 5.755 |
| OBJ1 Prepare, memory | 29.8125 / 28.3540 | 5.4165 / 4.7290 | 5.504 / 5.996 |
| STL1 Import, memory | 73.3750 / 57.6250 | 15.1245 / 14.9165 | 4.851 / 3.863 |
| GLB32 Import, memory | 260.6045 / 267.0000 | 146.9795 / 159.1455 | 1.773 / 1.678 |
| Grid128 Pipeline, memory | 10,552.4585 / 10,503.9375 | 8,617.1875 / 8,478.0835 | 1.225 / 1.239 |
| OBJ16384 Extract, memory | 42.2500 / 41.9585 | 173.7290 / 178.0830 | 0.243 / 0.236 |
| PLY F64 neighbors Import, memory | 96.5835 / 85.6875 | 132.5005 / 125.7085 | 0.729 / 0.682 |

All five whole-child Darwin RSS cases pass 3x with the same three-child
Pipeline method. The [RSS rows](2026-11-18-topology-only-edit-evidence-rss.csv)
give actual byte counts.

| Input | Baozi (MiB) | Assimp (MiB) | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.906 | 25.641 | 0.581 |
| Grid128 | 24.250 | 36.297 | 0.668 |
| GLB32 | 4.609 | 2.922 | 1.578 |
| PLY F64 neighbors | 3.531 | 4.266 | 0.828 |
| STL1024 | 3.656 | 2.688 | 1.360 |

The three small-input timing paths remain open under the parent plan.
