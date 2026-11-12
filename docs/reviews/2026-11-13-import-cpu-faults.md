# Locate first-import CPU and page-fault cost inside the public call

Accepted `b7aa582` has substantial first-use cost in both user and system CPU.
A public-call resource-usage diagnostic isolates that contribution from snapshots,
report destruction and output. It does not identify each fault as code, stack or
heap, qualify ordinary latency, or establish an adoptable warmup strategy.

Use the accepted uninstrumented source at the established absolute isolated path.
All compiled inputs match the accepted line-window build; the only full-manifest
difference is ADR0035, finalized after that binary was built. Rust 1.95.0, O3,
ThinLTO, one codegen unit, System allocation and unwind remain unchanged. The
isolated caller adds libc0.2.186, already cached, without a production dependency.
It reads actual platform `getrusage(RUSAGE_SELF)` through libc's ABI and checks
return status before reading the output structure.

Input/Importer/plan/path/control setup and fixed sample-array initialization precede
observations. Each interval reads resource usage, starts the monotonic clock,
calls public `read_bytes`, stops the clock, then reads usage while the returned
report stays alive. Snapshot traversal/digest, report drop and stdout follow
outside that interval. One no-import calibration runs explicitly before the first
import; it is reported separately and not subtracted. These boundary syscalls and
the changed caller make the run diagnostic only.

Two rounds use four cases and nine fresh children per case, excluding three and
retaining six. Each child performs one first import, four excluded warmups and
64 retained imports. All **72 children, 4,968 imports and 72 complete first/final
Scene digest pairs pass**, with matching geometry and scalar-precision totals.
There are no source clocks, per-item counters, service omissions or import warmup
before the first call. Repeated rows summarize child medians before summarizing
across retained children.

Diagnostic first-call values; times are microseconds and faults are counts:

| Case | Round | Wall | User CPU | System CPU | Minor faults | Major faults |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| STL1 | 1 | 115.729 | 79.0 | 37.0 | 67.0 | 0 |
| STL1 | 2 | 106.479 | 72.0 | 34.5 | 67.0 | 0 |
| OBJ1 | 1 | 141.896 | 103.0 | 39.0 | 82.0 | 0 |
| OBJ1 | 2 | 170.000 | 126.5 | 42.0 | 82.0 | 0 |
| GLB1 | 1 | 254.271 | 188.0 | 65.5 | 134.0 | 0 |
| GLB1 | 2 | 249.917 | 184.5 | 66.5 | 134.5 | 0 |
| GLB32 | 1 | 359.271 | 281.0 | 77.5 | 156.0 | 0 |
| GLB32 | 2 | 346.250 | 269.5 | 76.0 | 158.0 | 0 |

Within the same children, retained repeated calls have:

| Case | Wall R1 / R2 | User CPU R1 / R2 | System CPU R1 / R2 | Minor faults R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 11.760 / 12.386 | 12.0 / 12.5 | 0 / 0 | 0 / 0 |
| OBJ1 | 14.792 / 14.646 | 15.0 / 15.0 | 0 / 0 | 0 / 0 |
| GLB1 | 44.657 / 46.209 | 44.5 / 45.5 | 0 / 0 | 0 / 0 |
| GLB32 | 203.948 / 203.021 | 204.0 / 203.0 | 0 / 0 | 0 / 0 |

Calibration medians show zero minor/major faults, zero context switches, around
0–1us system CPU and a 0–42ns clock pair. First/repeated median voluntary and
involuntary context-switch counts are zero in every case. CPU counters have
microsecond resolution and a slightly wider interval than wall time; independently
summarized medians need not sum exactly to the wall median. No CPU or calibration
subtraction is presented as exact causal time.

This strengthens the previous whole-process observation: substantial page-fault
and kernel work happens inside import itself. It also rules out treating the
entire cold gap as that system time: STL1 still consumes72–79us of first-call
user CPU versus12–12.5us repeated. The elapsed difference cannot be assigned solely
to mutex contention or missing parallelism from these data. Faults can involve
code, stack, data or allocator pages; their count does not establish a per-fault
price or identify which representation to change.

The next bounded contrast will use one identical diagnostic binary and no-import
pretouch modes: read-only main executable text pages, stack pages, both or neither.
It will retain the actual import and full digest checks. Such pretouch is an
attribution treatment only, outside any production latency claim; it is not a
proposed hidden warmup, changed official clock or adopted optimization.

The [168 counter summary rows](2026-11-13-import-cpu-faults.csv) retain each method
and IQR. `target/review/format-depth-execution/import-rusage-*` preserves the
isolated caller, exact inputs/builds, raw per-child records and checked summary.
Diagnostic executable SHA-256 is
`88904426e8c5c39f9dd7058167022b6be401be5734ffcc68b4fb922642cd60d8`.
Source is restored only inside the isolated build copy; accepted main is unchanged.
All three preceding construction candidates were rejected separately. No new
full110/RSS qualification or1.2-times completion is claimed.
