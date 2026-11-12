# Locate executable text-page demand in first import

The accepted implementation's small first imports demand substantially more main
executable text pages than repeated calls. Stack-page demand is smaller. A
matched diagnostic treatment establishes that distinction; it is not an adopted
warmup, ordinary speedup, per-fault price or explanation of all first-use CPU.

Use one identical diagnostic executable containing accepted uninstrumented
`b7aa582` source. An isolated public caller reads resource usage only around
`read_bytes`, retaining the report through the final counter. Snapshot/digest,
report drop and stdout remain outside. No-import calibration precedes four
separate modes: neither pretouch, read-only main executable `__TEXT` pretouch,
128KiB writable stack pretouch, or both. No mode parses an asset before its first
import. The text range comes from dyld's actual live main Mach-O image through
libc ABI types, bounds-checked load commands and readable segment permissions;
volatile accesses touch one byte per actual OS page. Stack access stays within
its initialized local array. This platform diagnostic adds no production FFI,
unsafe code, dependency, option, cache or work omission.

The actual main `__TEXT` segment is 4,046,848 bytes, with16KiB OS pages. It
contains code and read-only constants, not exclusively executed instructions.
Text pretouch itself causes199 minor faults; text plus stack causes207, all
outside the import observation. This is relocated cost and must never qualify
as a production optimization. The four modes use the same caller/binary;
round two reverses mode order. Each case/mode/round runs nine fresh children,
excludes three and retains six. Each child makes one first import, four
warmups and64 retained imports. All **288 children,19,872 imports and288 full
first/final Scene digest pairs pass**, with equal geometry and scalar precision.
Complete digests also agree across all pretouch modes for each case.

STL1 diagnostic import medians; times are microseconds:

| Pretouch | Wall R1 / R2 | User CPU R1 / R2 | System CPU R1 / R2 | Minor faults R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| Neither | 100.959 / 84.854 | 69.5 / 52.5 | 32.0 / 32.0 | 68.0 / 68.0 |
| Executable text | 61.604 / 90.729 | 58.5 / 79.5 | 3.5 / 4.0 | 5.5 / 5.0 |
| Stack | 89.771 / 72.938 | 58.5 / 45.0 | 30.5 / 28.5 | 64.0 / 64.0 |
| Text and stack | 41.854 / 49.103 | 41.5 / 49.0 | 1.0 / 1.0 | 1.0 / 1.0 |

First-import faults for the other cases show the same text sensitivity:

| Case | Neither R1 / R2 | Text R1 / R2 | Stack R1 / R2 | Both R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 | 84 / 84 | 6 / 6 | 80 / 80 | 2 / 2 |
| GLB1 | 139 / 139 | 11 / 11 | 133 / 133 | 5 / 5 |
| GLB32 | 160 / 160 | 32 / 31.5 | 154 / 154.5 | 26 / 26.5 |

All major-fault medians are zero. Repeated STL medians stay roughly11.2–12.6us
with zero minor faults. Text pretouch removes most import-interval faults and
system CPU; stack alone removes four STL faults. User CPU and wall time remain
variable, and text-only STL wall time does not decrease in both rounds. Do not
assign every wall-time difference to fault handling, describe every text page
as executed code, or claim the cold gap disappears. Both-mode STL still takes
about42–49us versus about11–12us repeated. No decimal per-fault estimate follows.

## Same-boundary Assimp control

A separate isolated C++ diagnostic wraps only the original monotonic timed
helper with `getrusage`. It links the exact existing unmodified Assimp6.0.6
static library; release source and official comparison binary remain unchanged.
The original import/pipeline bodies, IO, scene retention, preparation, extraction
and output/precision checks remain. In particular Native/Importer construction
stays outside import and inside pipeline. Two rounds of23 fresh children,
excluding three and retaining20, pass all **368 original semantic/precision
checks** across four cases and both endpoints.

Assimp diagnostic medians; times are microseconds:

| Case / endpoint | Wall R1 / R2 | User CPU R1 / R2 | System CPU R1 / R2 | Minor faults R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 import | 12.521 / 11.938 | 11.0 / 10.5 | 3.0 / 2.0 | 4 / 4 |
| STL1 pipeline | 33.916 / 34.895 | 20.0 / 21.5 | 14.0 / 14.0 | 28 / 28 |
| GLB1 import | 123.792 / 111.604 | 90.0 / 81.0 | 33.5 / 32.0 | 35 / 35 |
| GLB32 import | 134.938 / 139.604 | 100.0 / 102.5 | 35.5 / 37.0 | 42 / 42 |
| GLB32 pipeline | 154.958 / 160.500 | 111.5 / 114.0 | 44.5 / 46.0 | 65 / 65 |
| OBJ1 import | 787.021 / 751.854 | 285.5 / 283.0 | 499.5 / 466.0 | 1036 / 1036 |
| OBJ1 pipeline | 818.521 / 834.750 | 297.0 / 306.0 | 521.0 / 518.0 | 1060 / 1060 |

This reinforces format-specific cost rather than a language ranking. Assimp's
STL path incurs little timed fault activity; its one-face OBJ path incurs far
more. Cross-caller diagnostics are not a newly qualified Baozi/Assimp ratio.
The official ordinary reports remain the source of those ratios. Assimp's
constructor creates reusable workers/property state; Baozi already freezes
registrations/options/account factory in its plan. Source inspection establishes
no new cheap registration job to remove. Moving fresh per-import accounting or
output work before the clock would change import/pipeline duty rather than fix it.

The [896 pretouch rows](2026-11-13-import-text-pages.csv) and
[112 Assimp counter rows](2026-11-13-assimp-import-counters.csv) preserve every
method, absolute value, IQR and sample count. Artifacts under
`target/review/format-depth-execution/import-prefault-*` and
`assimp-import-rusage/` retain caller sources, build/library identities and raw
observations. Diagnostic binary SHAs are
`6307a57654d070c9ba73765eee6b427ed9cd0da27f3629475e3d8eb67ccb277b`
and `1edf31ee00f5e2f40afe49aee7552e3078f30791ea97dff40f23a1fef5b7f133`.
No new production candidate, complete110/RSS qualification or1.2-times completion
is claimed. Next locate actual first-touch functions and remaining user work
before another structural edit; the three small construction cuts stay rejected.

## Coarse first-touch locations

A subsequent isolated build adds minor-fault deltas to the existing twenty
whole-phase boundaries. Two rounds of the original four cases/23freshchildren,
excluding three and retaining20, pass all184 original output/precision checks.
Each successful child records every boundary exactly once; immediate-child fault
residuals are nonnegative. Diagnostic-only libc FFI is scoped to the isolated
marker module; main's unsafe prohibition and dependencies remain unchanged.
Syscalls and marker state can affect first-use behavior, so do not use these
span timings as ordinary latency or add independent medians as saved time.

STL1 minor-fault medians match between rounds:

| Actual boundary | Minor faults R1 / R2 |
| --- | ---: |
| Bootstrap | 3 / 3 |
| Entry | 4 / 4 |
| Primary binding/hash | 9 / 9 |
| Detection/selection | 9 / 9 |
| Parser including submission | 42 / 42 |
| Parser outside submission | 12 / 12 |
| Table construction | 26 / 26 |
| Node compile / spatial / node retain | 4+5+2 / 4+5+2 |
| Appearance / geometry / deformation | 3+2+4 / 3+2+4 |
| Animation / profile | 1+5 / 1+5 |
| Remaining relations / finish / terminal / report | 0+0+0+0 / 0+0+0+0 |

GLB32 has129parser faults,31table faults and96/97parser-outside-submission
faults. First-use demand is distributed; the remaining central/terminal path
is not its leading location. The [200 domain rows](2026-11-13-import-domain-faults.csv)
and `small-domain-faults-*` artifacts retain absolute counts, IQRs and exact
source/build identity. Binary SHA-256 is
`be7d238c47d28446679e36c74a17336ef1078ade0b0cc610fcfef20a6fc0f45a`.
No new ordinary performance qualification is claimed. The next independent
bounded candidates target the measured large-OBJ line scan and payload-independent
factory code duplication; neither changes the official clock or skips work.
