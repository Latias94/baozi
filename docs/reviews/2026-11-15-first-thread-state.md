# First-use state mostly follows the process in this thread contrast

A fresh worker does not restore the large first-call cost after the process has completed
one equivalent operation. Small OBJ Prepare changes from about 40 us / 25 minor faults on
an unprimed worker to about 6 us / zero minor faults on a new worker in a primed process.
STL1 Import changes from about 100 us / 53 faults to about 20 us / five faults. Both rounds
separate these wall differences beyond both IQRs. This shifts the next diagnosis toward
process-wide first-use state; the inspected large stack frames do not by themselves explain
the major first-call difference.

This is one diagnostic context intervention, not adopted prewarming, a product thread pool
or an ordinary performance improvement. Code-page residency, process allocator state,
cache and prediction remain unseparated. Fresh-thread stack history and default stack sizes
also differ. The maintained runtime is unchanged at `d7f2322`; its [qualified complete
comparison](2026-11-15-resource-writer-closure.md) still has four repeated small timing breaches.

## Same executable and original clocks

Reuse the existing endpoint-resource reader around the original complete memory Import/Prepare
clocks. Thread creation/join, the explicit primer and usage calibration stay outside those
clocks. Every call creates a new actual import, Scene and operation; Prepare follows its own
complete import. Retain the same three original cases, fields, normal policies and first/last
analytical/precision validator. Within each engine all modes use one executable and the same
noninlined complete caller:

- `main`: thirty-eight complete new calls on main, with no earlier model call.
- `worker`: thirty-eight complete new calls on one newly created worker, with no earlier model call.
- `primed-worker`: one equivalent complete call on main, then thirty-eight complete new calls
  on one new worker. The explicit primer must match the measured calls in every non-time field.

Each series/round excludes three fresh children and retains twenty. Two rounds reverse case
and mode order, and engine order alternates. Each child records its first call, four excluded
calls, thirty-two retained subsequent calls and one final checked call. Subsequent statistics
first take a median within each child. All **828 children, 31,740 complete calls including
276 explicit primers, and 1,932 first/last/primer analytical checks pass**. No Cargo, agents,
samplers or other collectors overlap. Preserve all raw outputs and CPU/fault/switch counters.

The usage interval encloses the original clock interval and includes the usage-reader overhead;
CPU counters have microsecond resolution. No overhead subtraction or ordinary timing substitution
is performed. Only one model call runs at a time; process-level usage is not a CPU partition
between independent workers.

## Current-source builds

All 880 maintained release inputs remain byte-equal to the qualified current source. Only the
owned isolated consumer copy receives the existing endpoint-reader overlay; restore that copy
exactly to its frozen original inputs afterward. Rust 1.95.0/LLVM22.1.2 uses ordinary
O3/ThinLTO/CGU1/System/unwind. The C++ caller links the unchanged Assimp 6.0.6 F32 static library
with SHA-256 `44ff73f87bc68864057d50401693b4de02c3aff860ef0a5c5d606fa2325fa485`.
Both builds have no warnings. No production dependency, source API or release flag changes.

The historical private lock includes removed scopeguard and initially fails the external-entry
gate before any overlay/build. Derive the new private lock from current Assets entries instead.
An initial locked invocation then requests normalization of the new local workspace and exits
before compilation. Preserve that refusal, normalize the private lock with offline Cargo metadata,
and verify all external entries remain a subset of current Assets before the locked build.
No registry version is updated and no observations precede successful qualification.

Diagnostic executable hashes are Baozi
`5a23da55825debdf8b0e12f7298ef5e5464ab6cdafad3a17f0cf9971844b7b7f`
and Assimp `9240b561d0bfc71bfe31d7f4d7adec5351cb5ee84932a327b1daba0c8f95d2f3`.
Actual queried stack sizes are main 8,372,224 B in both engines, Rust worker 2,109,440 B,
and native worker 536,576 B. This contrast does not compare equal default thread implementations
or justify an inter-engine threaded performance claim.

## First complete call results

Values are microseconds or fault counts, round one / round two. All wall IQRs and all first,
subsequent and last counters are in the [864-row export](2026-11-15-first-thread-state.csv).

| Endpoint / engine | Main wall | Unprimed worker wall | Primed-process worker wall | Worker faults | Primed-process worker faults |
| --- | ---: | ---: | ---: | ---: | ---: |
| OBJ1 Prepare, baozi | 39.1040 / 39.3955 | 39.9380 / 39.8130 | 6.0420 / 5.6880 | 25.0000 / 25.0000 | 0.0000 / 0.0000 |
| OBJ1 Prepare, assimp | 4.3125 / 4.9375 | 4.8130 / 4.9170 | 1.0620 / 0.9580 | 1.0000 / 1.0000 | 0.0000 / 0.0000 |
| OBJ1024 Prepare, baozi | 69.0210 / 70.0420 | 70.6250 / 70.4165 | 37.2710 / 36.4790 | 25.0000 / 25.0000 | 0.0000 / 0.0000 |
| OBJ1024 Prepare, assimp | 41.9585 / 42.2915 | 44.0830 / 42.1250 | 28.7085 / 27.8745 | 12.0000 / 12.0000 | 1.0000 / 1.0000 |
| STL1 Import, baozi | 100.4165 / 100.9165 | 100.4375 / 101.1665 | 21.3955 / 19.9170 | 53.0000 / 53.0000 | 5.0000 / 5.0000 |
| STL1 Import, assimp | 16.5835 / 17.8960 | 17.6250 / 17.5415 | 11.8955 / 11.7915 | 4.0000 / 4.0000 | 5.0000 / 5.0000 |

OBJ1 Baozi worker wall is 39.9380/39.8130 us with IQRs 4.7600/2.4895; primed-process worker
is 6.0420/5.6880 us with IQRs 1.68725/1.3545. System CPU changes 14/13 to 0.5/0 us and
minor faults 25/25 to 0/0. Merely moving the first call to a worker does not improve it:
main is 39.1040/39.3955 us with the same 25/25 faults.

STL1 Baozi worker wall is 100.4375/101.1665 us with IQRs 9.8230/7.9165; primed-process
worker is 21.3955/19.9170 us with IQRs 10.4580/2.16675. System CPU changes 28/28 to
3/3 us, with 53/53 to 5/5 faults. The primed worker still has a real residual; it is
not equivalent to a subsequent call on its own warmed stack/allocator state.

Subsequent complete calls retain zero median faults. OBJ1 Baozi is approximately 2.34–2.45 us
across all modes versus Assimp approximately 0.50–0.52 us. STL1 is approximately 7.61–7.78 us
versus 3.72–3.82 us. The persistent actual-work difference remains. OBJ1024 similarly retains
approximately 32.75–33.39 us versus 25.05–25.14 us. Different warmed calls cannot replace the
ordinary fresh-process gate or price a removed source responsibility.

## What the stack-entry review adds

A bounded reader verifies twenty actual entries in the current ordinary executables, excluding
one subsequently identified ASCII-only sibling rather than expanding the budget. The
changed-Prepare execution frame is 20,384 B including saved registers, with five unconditional
entry probe stores. The Import session frame is 36,432 B with nine stores. Seven selected
Assimp entries have smaller frames without the same 4 KiB stepping sequence. This host's
VM page size is 16 KiB; store counts are not newly touched-page or minor-fault counts.

Prepare already follows a complete import, whose stack history matters. A new worker also
has thread-startup and its own import history. The dynamic observation therefore does not
prove that no stack contribution exists. It does reject promoting those two frame sizes alone
into the major explanation or reopening the previously neutral Scene/owner/error-layout cuts.
The detailed address/edge inventory remains in the bounded machine-local report.

## Decision

The observed large component follows process reuse while the measured worker is new. Give
process-wide first-use behavior priority over another stack-size or per-thread initialization
rewrite. The measurement still cannot separate shared code/library mappings from allocator
pages, cache and prediction. A new distinction between those categories is needed before
selecting an implementation. No further stack-size variant, page trap, source hint sweep,
thread pool, hidden priming or changed ordinary endpoint follows from this result.

Machine-local `first-thread-use-20261115-*` artifacts retain exact driver/source hashes,
preflight corrections, builds, raw child/primer results, reconciled CPU/fault observations and
source restoration. The bounded prologue report is
`.git/baozi-review/format-depth-execution/current-first-thread-stack-read.md`.
