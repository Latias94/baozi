# Locate the full-LTO preparation difference

KTD31 locates most of the observed unchanged-preparation difference inside the consumer's
`prepare_scene` call, rather than its preliminary topology gate. It does not identify an
instruction-level cause or qualify a new production optimization. Full LTO remains rejected
because of the [ordinary extraction/pipeline regressions](2026-11-11-full-lto-experiment.md).

## Bounded linked-code review

An independent read-only review verifies the original Thin/full executable hashes and inspects
only the actual caller plus primitive lookup/read neighbors. ThinLTO checks generation/mesh
bounds in its caller at `0x10001d110..0x10001d134`, then calls
`LogicalMeshRef::primitive` at `0x10001d148`. That callee repeats generation/owner comparisons.
Full LTO calls `ValidatedScene::primitive` at `0x100027fec`, placing those checks inside its
callee and removing the redundant inner comparisons. One lookup call survives in both.

The Thin/full preparation caller spans 20,484/19,676 bytes; this includes changed and cold
branches, not a removable no-op budget. `PrimitiveRef::read` remains 384 bytes in both with
equivalent successful operations and a retained `tables` call. Default-success control drop
remains at `0x10001faf4` / `0x10002a328`. Both callers still use five 4 KiB stack-probe
iterations despite a 432-byte frame reduction. None of these observations prices the ordinary
gain or reopens the prior reader/default-control/layout experiments.

The review therefore does not justify a runtime candidate. It identifies one missing boundary:
the measured endpoint contains both the topology gate and the preparation call. Its complete
machine-local report is `.git/baozi-review/format-depth-execution/full-lto-readonly-followup.md`.

## Caller boundary diagnostic

A separate isolated consumer adds two elapsed spans around those actual boundaries. No product
algorithm, field, normal policy, error path, limit or output lifetime changes. Only the clock is
primed; imports and preparation remain cold. Thin/full use the same absolute source path,
Rust 1.95, opt-level 3, one codegen unit, System and unwind behavior.

Four existing cases rotate through three discarded and 20 retained fresh children per
profile, alternating profile order: 184 complete pipelines. Every child passes the maintained
semantic, precision and copied-output validator. No Cargo, tests, profiler or second measurement
runs concurrently. The summary is explicitly `timing_eligible: false`; added timers and the
diagnostic driver change linked layout.

Medians are microseconds, with IQR in parentheses. The call includes real target collection,
public preparation, report destruction and target release. It follows the topology gate and
must not be interpreted as the complete original endpoint.

| Case / normal policy | Thin gate | Full gate | Thin call | Full call |
| --- | ---: | ---: | ---: | ---: |
| STL1 / preserve | 1.188 (0.157) | 1.000 (0.230) | 2.292 (0.364) | 1.083 (0.302) |
| GLB1 / preserve | 1.167 (0.176) | 0.916 (0.188) | 2.500 (0.281) | 1.020 (0.355) |
| grid2 / preserve | 1.229 (0.218) | 1.042 (0.271) | 2.271 (0.416) | 1.020 (0.313) |
| OBJ1 / missing | 1.292 (0.260) | 1.021 (0.271) | 148.001 (3.052) | 127.645 (5.250) |

The three unchanged calls retain a 1.209–1.480 µs difference exceeding both IQRs, whereas
their gate differences are only 0.188–0.251 µs and mostly inside dispersion. This supports
examining the work inside the preparation call rather than optimizing the gate from its
roughly one-microsecond absolute cost. The changed OBJ diagnostic also differs substantially,
but ordinary A/B does not establish a repeatable gain there. Do not transfer that diagnostic
delta into production qualification or infer the same first-touch mechanism for changed work.

This capture stops at that localization. It cannot assign the difference to target allocation,
public inspection, final control, report creation/destruction or exact code-page placement.
The earlier caller substage values came from another runtime/executable and cannot fill that
gap. The next cheapest diagnostic can split target collection, the public call and destruction
at this current consumer boundary. Any resulting cause or implementation still needs ordinary
source-matched qualification; it must preserve the fixed endpoint workload.

## Evidence and cleanup

The first setup guard miscounted the number of diagnostic references and failed before source
mutation. After that correction, the initial driver omitted the existing `position` field mode;
its first STL child failed before import. That source, binaries, build records and failed child
remain separate. The corrected driver accepts the exact field profile in each manifest.

The successful Thin/full binary SHA-256 values are recorded in the machine-local
`full-lto-prepare-attribution-{thin,full}-build-manifest.json`; each binds its actual Cargo
artifact, all 1,666 existing source hashes and the new driver hash. Exact source overlays,
builds and the successful 184-child summary are under
`target/review/format-depth-execution/full-lto-prepare-attribution-*`, with observations in
`full-lto-prepare-attribution-observations-2/`.

The one consumer overlay and three isolated profiles are restored to verified originals,
the exact owned diagnostic driver is removed, and all 1,666 frozen hashes match again.
Main production/profile source was never modified. The accepted runtime stays `ae389ea`;
U9 retains 43/41 full-matrix timing breaches, 41 repeated, with the selected RSS gate passing.
