# Existing Processor Trace tool: initial host configuration gate

**Later on 2026-11-16:** the user enables Processor Trace. The
[first successful STL capture](2026-11-16-processor-trace-stl.md) completes the original model
oracle and exports the actual public Import instruction region. The prerequisite below is
resolved. Initial Assimp and OBJ launches fail before valid model output; an owned temporary
artifact control subsequently provides a successful STL instruction pair and Baozi OBJ Prepare
trace. Its fourth recorder is explicitly stopped after target output and stalled finalization.
Those results and the supported decoding-option control are recorded in that report. The
original attempts below remain historical evidence, not the current host status.

Xcode's standard Processor Trace instrument is installed on the current M4 Pro host, but an
actual recording attempt rejects the device configuration. No instruction trace, worker result
or performance observation is obtained. The concrete remaining prerequisite for this diagnostic
route is enabling Processor Trace in macOS System Settings, under Privacy & Security / Developer
Tools. The parent goal remains active and unachieved; this is not evidence that the entire
refactoring task is blocked or complete.

## Why check this tool

The [current ordinary source comparison](2026-11-16-single-core-work-ceiling.md) retains the large
tiny-model gap, after two shared ownership simplifications have neutral elapsed results. The
[last payload factoring trial](2026-11-16-payload-source-error-boundary.md) fails its linked gate.
An emitted function range is not evidence of its execution cost. Existing aggregate counters,
coarse intervals, and [first-page entries](2026-11-15-executed-page-entries.md) establish some
first-use contributions but do not supply a complete instruction/call-cost attribution.

The earlier LLDB attempt ends at `task_for_pid`; it is not retried. The private page-entry
diagnostic already exists and is not reimplemented as a new tracing framework. Instead inspect
the installed Xcode CLI and its standard templates. Apple describes Processor Trace as capturing
user-space instruction execution on supported chips without batching repeated application work;
its reconstructed calls/cycles could make a single small first call observable. Actual output
and perturbation still need verification. It is not a source of kernel instruction traces or an
assumed ordinary timing result.

Official source: [Apple WWDC25, Optimize CPU performance with Instruments](https://developer.apple.com/videos/play/wwdc2025/308/),
Processor Trace section, beginning around 14:05. It lists M4/A18-class support and the macOS
Privacy & Security / Developer Tools setting. This host reports Apple M4 Pro and macOS27.2.1.

## Executed capability check

`xcrun --find xctrace` succeeds. `xctrace list templates` includes Processor Trace, CPU Counters,
CPU Profiler and System Trace. Reading the Processor Trace recording options succeeds; the
default options include on-device decoding, fill-buffer mode and throttling.

Launch only the existing ordinary Baozi worker for original STL1 memory Import, with unchanged
Position fields, preserved normals and the billion-unit work allowance. Use the standard
Processor Trace template, a five-second recording limit, noninteractive operation, an explicit
local trace path and redirected worker stdout. Do not attach to another application or record
all processes. No agent, Cargo build, test, sampler or other collection is active.

The CLI returns exit2 after 1.319 seconds:

```text
The target device is not configured for tracing. Enable Processor Trace in System Settings to capture traces.
```

It saves a `.trace` bundle, but worker stdout has zero bytes. No original model oracle can run on
that empty output, and no recorded instructions or successful model execution are inferred from
the presence of the bundle. The recording command is terminal; inspection finds no remaining
owned worker or xctrace process. Do not relaunch repeatedly without a configuration change.

Production remains runtime `1beb6119`, ordinary SHA-256
`c09423e72110b4f477cc7aae9a0407a99768ec68c1f8794c54cb52c5deb756b0`. Documentation HEAD at the
attempt is `f7a05578`. No source, profile, dependency, model, endpoint, system setting or release
configuration is changed. Existing full timing/RSS/archive authority remains `b4f9765c`.

After the system prerequisite is resolved, first repeat one capability recording, validate the
worker through the maintained oracle, inspect the actual exported trace tables and confirm that
the desired call region is present. Only then choose a small Baozi/Assimp capture using original
endpoints and source identities. Do not prescribe unobserved export schemas or treat tracing as
a retained production optimization.

Machine-local receipts under `target/review/format-depth-execution/` use prefix
`processor-trace-feasibility-20261116-`: `receipt.json`, `record.log` and the empty `worker.json`.
The saved trace is `processor-trace-feasibility-20261116.trace` in the same directory. This gate
provides a specific tool/configuration result; it does not change the performance goal.
