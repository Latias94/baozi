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

This capture cannot assign the difference to target allocation, public inspection, final
control, report creation/destruction or exact code-page placement. The earlier caller substage
values came from another runtime/executable and cannot fill that gap.

## KTD32: actual caller children

The next isolated capture adds target collection, the actual public API and combined
report/target destruction spans inside the same consumer. It again runs 184 semantic pipelines
with the same three discarded and 20 retained fresh children per case/profile, rotating order,
and no concurrent work. All pass. Only the clock is primed. Every number remains ineligible
for timing qualification, and these values belong to this separate diagnostic executable pair.

Medians are microseconds (IQR). The original call-level profile difference survives after
the added timers; the public API contains most of it.

| Case | Thin targets | Full targets | Thin public API | Full public API | Thin drop | Full drop |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| STL1 | 0.167 (0.042) | 0.208 (0.052) | 2.291 (0.426) | 0.958 (0.260) | 0.042 (0.000) | 0.042 (0.041) |
| GLB1 | 0.166 (0.083) | 0.208 (0.053) | 2.229 (0.323) | 0.709 (0.344) | 0.042 (0.001) | 0.042 (0.001) |
| grid2 | 0.166 (0.083) | 0.230 (0.042) | 2.021 (0.625) | 0.833 (0.344) | 0.042 (0.001) | 0.042 (0.001) |

Sub-tick zero IQR cells do not mean free destruction. Target collection is slightly slower
under full LTO here, and neither it nor destruction accounts for the 1.188–1.520 µs public
API gap. Actual source lookup/inspection, read-only control completion and report construction
remain inside that public call. A temporary fixed-size internal snapshot can distinguish
those existing stages without adding a production abstraction or moving clock boundaries.
Any candidate still requires a separate ordinary same-source comparison.

The changed OBJ1 diagnostic has public-call medians 147.521/125.792 µs and destruction
2.958/0.875 µs. The ordinary build pair does not establish a changed-preparation gain, so
these instrumented values are not transferred into that claim or used to widen the next
no-effect investigation. Raw outputs, exact overlays, binary/input manifests and cleanup
use `full-lto-prepare-caller-attribution-*`; its successful summary is
`full-lto-prepare-caller-attribution-observations/summary.json`. One consumer and three
profile overlays are restored, the exact new driver removed, and all 1,666 baseline hashes
verified. Main runtime/profile remains unchanged.

## KTD33: existing read-only API stages

A third isolated capture adds a fixed four-value snapshot for actual effect inspection,
host-prefix projection, read-only control completion and report construction. Its thread-local
snapshot and clocks are primed, while library operations are not. It validates another 184
fresh complete pipelines with the same order, warmup and retained protocol. All pass. Three
source overlays and three profile overlays are restored, both exact new diagnostic files are
removed, and all 1,666 baseline hashes match. No diagnostic framework enters production.

This deeper instrumentation **changes the distribution of the profile gap**. In particular,
full-LTO inspection becomes slower, and the outer call difference shrinks to 0.542–0.895 µs.
The children cannot be used to apportion the entire original ordinary gain.

| No-effect case | Thin inspect | Full inspect | Thin control finish | Full control finish |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 1.270 (0.240) | 1.979 (0.302) | 0.916 (0.146) | 0.312 (0.125) |
| GLB1 | 1.271 (0.229) | 1.770 (0.437) | 0.875 (0.093) | 0.292 (0.052) |
| grid2 | 1.292 (0.177) | 2.104 (0.344) | 0.875 (0.177) | 0.250 (0.083) |

Values are median microseconds (IQR). Prefix projection and report creation resolve at about
zero to one 42 ns tick, so they are not priced removable stages. Changed OBJ takes the canonical
path and records no read-only snapshot; its zero cells mean not captured, not free execution.
Raw inputs, binaries, manifests, observations and cleanup use `readonly-api-attribution-*`.

The control-completion difference is smaller than the original gain but survives across all
three no-effect cases beyond both IQRs in this capture. Bounded inspection of the original
ordinary executables confirms a real unconditional `OperationControl` drop-glue call on that
route. Thin/full bodies span 596/532 bytes and retain default-success loads/branches through
cleanup. These sizes and the instrumented difference are a premise to test code availability,
not evidence that all disposal work can be removed.

The next bounded experiment can expose the **unchanged existing Drop body** to the caller with
one inline attribute, requiring the actual default no-effect route to eliminate its cleanup
call before behavioral/performance qualification. This differs from the old `empty-control`
candidate, which added runtime absence branches and changed outcome projection. It adds no
new absence policy, bypass or helper. If the static default-path premise fails, stop without
ordinary timing. Arbitrary controls still execute exactly the existing disposal and panic
containment; the original read-only failure and cancellation contracts remain required.

## KTD34: unchanged Drop visibility is a static no-op

The isolated ThinLTO build adds only `#[inline(always)]` to the existing generic
`OperationControl::drop`. The default-success call remains at `0x10001faf4`; the caller
still spans 20,484 bytes. More conclusively, the entire resulting ordinary executable is
byte-identical to the accepted reference: SHA-256
`b5c358b19aea1163bc46493ad78617e098620e2dc2329924ff6b4e86f3920e3d`.
The required static premise therefore fails. No tests or runtime measurement are run for
this variant. Its single owned isolated file is restored and all 1,666 reference hashes
verified; main remains unchanged. Exact patch, source/build hashes, address-bounded caller
assembly and decision use `visible-control-drop-*`.

This closes the annotation-only attempt. The linked default cleanup remains real, but
neither its body size nor the previous instrumented stage gap justifies another attribute
variant. Any further investigation must account for ownership and actual disposal rather
than promising a win from source visibility.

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
