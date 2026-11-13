# Locate first-use cost in small changed-Scene preparation

Current OBJ1 preparation has a large first-use component even when every subsequent
call creates a new importer, request, Scene, operation and report. In one identical
diagnostic binary, first preparation takes 29.417/29.0415 us and subsequent complete
preparation takes 3.375/3.375 us. Both rounds' twenty retained children have a larger
first time than their own subsequent-call median. This separates a first-use residual
from persistent per-operation construction; it does not identify every cold instruction.

The qualified ordinary OBJ1 memory preparation remains 44.0205/48.375 us against
Assimp 4.792/4.917 us in the
[current full comparison](2026-11-14-scene-preserve-summary.md). A different diagnostic
caller and linked layout do not replace those values. There is no source treatment,
ordinary improvement or new cross-engine warm comparison in this report.

## Same complete caller, new objects on every call

A standalone Rust 1.95 O3/ThinLTO/one-codegen-unit/System/unwind driver calls the
maintained `comparison::measure_file` with Prepare, memory IO, each original case's
fields/normal policy and the existing billion-unit comparison allowance. The library
and consumer source remain uninstrumented. Each call reloads primary bytes, constructs
the importer and request, imports a new Scene, executes the original preparation
clock, observes it and drops the Scene/report/owners. It returns only the consumer's
ordinary summary; no Scene or prepared buffer is reused between calls.

Each fresh child performs one first call, four excluded calls, 128 retained calls,
and a final call. Every returned summary field other than `stage_ns` must equal its
first summary, including native width, field/normal policy, import work and complete
aggregate observation. The first and last summary of every child additionally pass
the existing `run_asset_profile.validate_observation` analytic and precision checks.
The public consumer does not expose a complete Scene digest here; summary equality
is not relabeled as a bitwise Scene-snapshot assertion.

Four original cases run in two reversed-order rounds, with three excluded and twenty
retained fresh children per case/round: 184 children, 24,656 complete calls, 368
analytic validations. Only the twenty child medians, not the 128 correlated calls
inside each child, determine subsequent-call summary statistics. All children and
checks pass. No build, test, sampler or other collector overlaps capture.

## Diagnostic microseconds

The [eight-row export](2026-11-14-small-preparation-first-use.csv) retains medians
and IQRs. OBJ cases request missing normals and change the Scene; GLB1/STL1 use
their original preserve policy and finish unchanged.

| Original case | First R1/R2 | Subsequent child medians R1/R2 | Last R1/R2 |
| --- | ---: | ---: | ---: |
| OBJ1 | 29.4170/29.0415 | 3.3750/3.3750 | 3.3955/3.3545 |
| OBJ1024 | 92.6665/86.3955 | 55.1045/55.93725 | 53.9375/55.9580 |
| GLB1 unchanged | 1.1250/0.8330 | 0/0 | 0/0 |
| STL1 unchanged | 0.8125/0.7920 | 0/0 | 0.0410/0.0205 |

Zero medians on the very short unchanged path are timer quantization, not a claim
that control or the operation costs zero. Observed nonzero steps are about 41 ns;
this diagnostic cannot price those paths below that granularity. Original ordinary
unchanged preparation values remain in their original receipts.

OBJ1 first-call IQRs are 17.188/6.0515 us, versus 0.077875/0.041 us for subsequent
child medians. OBJ1024 retains substantial payload-dependent cost after first use.
Its first time is not interchangeable with OBJ1's fixed residual, nor can independent
stage medians be subtracted to assign that residual to a particular owner.

## Consequence for the next implementation decision

Repeated complete creation preserves the same actual work and ownership duties,
yet small changed preparation falls to about 3.4 us after first use. Persistent
accounting and table construction therefore do not explain the entire ordinary
small-task gap by themselves. The result warrants locating first-use startup,
selected-edit construction and finalization before another ownership deletion.
It supplies no evidence for another scalar determinant change: the
[earlier two-span study](2026-11-13-generated-normal-stage-costs.md) already located
OBJ1 generation and final-field retention at only about 11% and 5% of its separate
instrumented preparation.

Repetition warms executable/data pages, allocator state, branch predictors and caches
together. This experiment does not isolate them. The earlier executable-page
intervention concerns import and does not prove the same causal fraction for this
preparation entry. No product prewarming, clock movement, cached Scene or warmed
qualification endpoint follows. The sixteen repeated ordinary timing breaches remain.

Diagnostic source is `7036eea`; its 610 runtime/consumer inputs match the accepted
`4e7fa3c` source before and after building and collecting. All selected dependency
name/version/source/checksum identities match the maintained assets lock. The initial
receipt assertion incorrectly required the unselected optional `allocation-counter`
lock entry too; compilation had succeeded and no child had run. Compiler-artifact
features confirm allocation metrics are disabled. The corrected identity check
requires this one optional absence and exact identity for every selected dependency,
without changing the source, lock or executable.

Binary SHA-256 is
`64235f7d451f1f0e0ca7410d3262abdc69293eea930a31a157ded1cff88cc9bb`.
`target/review/format-depth-execution/current-small-preparation-*` retains the driver
hashes, actual compiler-artifact build, initial receipt correction, commands, all raw
summaries, per-child records and statistics. The driver source remains machine-local
under `.git/baozi-review/format-depth-execution/current-small-preparation/`.
