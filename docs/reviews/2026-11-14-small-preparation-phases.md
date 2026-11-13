# Locate the remaining small-scene preparation work

The first changed preparation spends most of its measured time in input preparation
and Core construction. Operation startup and completion are smaller intervals. This
narrows the next responsibility question to generation and destination construction;
it does not establish that all construction time is dispensable administration.

The accepted runtime remains `4e7fa3cb29efc88621e9a2787e8d57e7fcba0481`.
The [ordinary comparison](2026-11-14-scene-preserve-summary.md) is unchanged:
OBJ1 memory preparation is 44.0205/48.375 us, versus Assimp 4.792/4.917 us.
The [same-binary repeated-call diagnostic](2026-11-14-small-preparation-first-use.md)
already separates a substantial first-use contribution from recurring work. This
measurement locates intervals within an actual first changed preparation.

## Method and limits

A private source overlay adds nine coarse, disjoint intervals to the existing
Postprocess preparation body. Fixed thread-local arrays hold durations and counts;
one stderr record is written after the operation returns. There are no per-element
clocks, omitted services, reused Scenes, skipped generation, alternative allocators,
or main-tree source changes. Both original OBJ fixtures retain the maintained
position/normal policy, memory input and billion-unit work allowance.

Two rounds reverse case order. Each case has 23 fresh children per round: three
excluded and twenty retained. All 92 original analytic/precision checks pass. Each
interval executes exactly once; every observed interval sum is no greater than its
enclosing run, which is no greater than the instrumented public preparation clock.
The unexplained run residual is recorded separately. Independent interval medians
are not additive.

The public clock includes diagnostic stderr overhead and changed code layout. These
durations locate work; they are neither ordinary latency nor removable-time prices,
and must not be divided by the ordinary Assimp times to create a new ratio.

## Observed medians

All values are microseconds, round 1 / round 2. The
[48-row CSV](2026-11-14-small-preparation-phases.csv) also retains each interval's IQR
in nanoseconds.

| Actual interval | OBJ1 | OBJ1024 |
| --- | ---: | ---: |
| Inspect requested changes | 0.4375 / 0.291 | 0.3335 / 0.292 |
| Runtime limit planning | 0.9375 / 0.792 | 0.8125 / 0.792 |
| Operation startup | 2.021 / 1.625 | 1.667 / 1.667 |
| Prepare inputs, including normal generation | 10.1875 / 8.6875 | 55.563 / 56.5625 |
| Stage replacements and mappings | 0.9165 / 0.750 | 0.7295 / 0.708 |
| Core construction, including actual edit evidence | 16.729 / 12.646 | 19.2495 / 19.562 |
| Drop prepared scratch | 0.250 / 0.2295 | 0.292 / 0.333 |
| Direct finish | 1.6455 / 1.2915 | 1.354 / 1.354 |
| Final report and root swap | 0.875 / 0.667 | 0.7295 / 0.750 |
| Enclosing diagnostic run | 35.6665 / 27.792 | 81.333 / 82.5205 |
| Uncovered run residual | 1.001 / 0.836 | 0.8745 / 0.9155 |
| Instrumented public preparation | 52.9375 / 44.5835 | 98.708 / 100.417 |

The Core interval includes real geometry replacement, physical sharing, profile
address remapping, destination relation checks and evidence. It is not a pure writer
or accounting measurement. Current source inspection identifies one concrete
redundancy worth examining: profile origins and metadata descriptors are always
allocated, copied and sorted, even when the actual edit leaves every record and
payload address unchanged. Source and metadata payload owners are already shared.
An unchanged state can potentially use the same existing physical-sharing mechanism;
changed attribute addresses and removed origins still require a real rewrite. No
speedup or validation exemption follows from this observation alone.

Local artifacts under `target/review/format-depth-execution/` are
`small-preparation-phases-{build-manifest,source-inputs,receipt,summary}.json`,
the summary CSV and 92 raw stdout/stderr pairs. Diagnostic binary SHA-256:
`c2ecacca744c9d38908ddc340562e5302fb2ac2743842205b417a072a421ada7`.
The builder verifies the overlay inputs and restores all 1,666 historical isolated
source inputs after building. This report changes no product code, ordinary timing,
RSS result or support claim.
