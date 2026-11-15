# Locate the fixed compiler-profile effect before another source rewrite

Applying the existing fixed profile only to the Import/four-format compiler invocations
reproduces four repeated Import gains across the eight selected endpoints. Exposing only
Core or Operation produces no repeated gain/regression. Exposing only Postprocess reproduces
the large repeated-OBJ Prepare regression, with no gain beyond both IQRs twice. This narrows
the compiler treatment that can reproduce the observations; it does not partition business
cost or prove that any check is unnecessary.

Production source and ordinary release flags remain unchanged at runtime `ae3b62d`.
The [whole-program profile experiment](2026-11-15-profile-guided-counterfactual.md) and
[neutral constructor-only contrast](2026-11-15-selected-plan-inline.md) motivate this
localization. No retraining, new profile, source hint or release/CI adoption follows it.

## Reproduce the ordinary binary first

All five executables use the same 880 release inputs and the established absolute
`unique-domains-source` path, Rust 1.95.0/LLVM 22.1.2, O3/ThinLTO/CGU1/System/unwind.
Use the original eight-input/thirty-two-call profile with SHA-256
`ad6d2e0d099c79ff272b14305d63c7db8dc41f22b37257fdb224dc3c728de569`.
The original qualification corpus remains excluded from training.

A small `RUSTC_WRAPPER` appends profile-use only to explicitly selected actual compiler
invocations. It logs compiler arguments and selection, without dumping the environment.
Keep Cargo's ordinary RUSTFLAGS empty. Cargo cannot fingerprint flags appended inside the
wrapper, so touch only the owned isolated Rust inputs before each build and verify that
all twelve expected local library/consumer crates actually compile through the wrapper.
Registry/build-script invocations receive no added profile flag. The null-selection control
must match the ordinary executable before any group build: it reproduces SHA-256
`d305deab29c3732b19380c958d2aed716a4d28fc9c061aa48bac1eb501638266` exactly.

The four selected groups are `baozi_core`; `baozi_operation`; `baozi_postprocess`; and
`baozi_import` plus `baozi_format_obj`, `baozi_format_stl`, `baozi_format_ply` and
`baozi_format_gltf`. Every build has the exact intended invocation set and zero warnings.
The isolated overlay is restored to its original frozen bytes in `finally`; main source
is never restored or edited. Rust generics may be monomorphized in callers and ThinLTO
propagates consequences across crates. A crate-flag treatment is therefore not a clean
semantic-module isolation, and the effects must not be added together.

## Fixed eight-endpoint comparison

Before collection, close all three source-review agents and finish all builds. Compare
small OBJ Import/Prepare, Repeated16384 Import/Prepare, Grid128 Import, GLB32 Import,
STL1 Import and STL1024 Import, all memory. Each path/engine retains twenty fresh children
after three excluded children using the unchanged runner and analytical/precision oracles.
Round one visits control/Core/Operation/Postprocess/Import-formats; round two reverses it.
Sixty complete reports pass all oracles. The [sixty-four paired rows](2026-11-15-profile-crate-localization.csv)
retain every control/treatment median, IQR and each observation's own Assimp values.

Values below are microseconds, round one / round two. These are compiler diagnostics,
not maintained-release improvements.

| Endpoint | Ordinary control | Core only | Operation only | Postprocess only | Import/formats only |
| --- | ---: | ---: | ---: | ---: | ---: |
| OBJ1 Prepare | 40.1040 / 37.9375 | 35.5415 / 35.8540 | 38.5415 / 37.9585 | 26.9790 / 30.0620 | 39.9375 / 41.6250 |
| Repeated16384 Import | 2,412.6670 / 2,369.4375 | 2,315.8130 / 2,404.4795 | 2,314.0210 / 2,327.1460 | 2,459.0625 / 2,399.6455 | 1,947.2705 / 1,982.4795 |
| Grid128 Import | 10,420.3540 / 10,582.4790 | 10,321.2710 / 10,188.6250 | 10,336.5835 / 10,334.8750 | 10,614.5205 / 10,447.0625 | 8,327.7085 / 8,435.1460 |
| GLB32 Import | 305.6670 / 314.1460 | 310.2085 / 308.8545 | 295.1875 / 302.1875 | 315.8955 / 325.7085 | 242.4790 / 241.6040 |
| STL1 Import | 80.1045 / 83.7500 | 74.1040 / 73.4580 | 74.1250 / 79.4165 | 80.6460 / 76.8125 | 54.3335 / 56.8545 |

Import/formats has four repeated gains: small/large repeated OBJ Import, Grid Import and
GLB32 Import. Its Grid values are 1.0396 / 1.0749 times its own Assimp observations
8,010.8330 / 7,847.5835 us. STL1's nominal reductions do not exceed both IQRs in both
rounds. Core/Operation are zero/zero under that rule. Postprocess has zero repeated gains
and one repeated regression: large repeated OBJ Prepare 575.6455 / 578.1460 to
616.0835 / 608.0835 us. Its small Prepare improvement separates only the first round:
-13.1250 us versus IQRs 11.3330/8.72975, then -7.8755 us versus 8.77125/6.2815.
Do not relabel that nominal effect as a stable ordinary gain.

Together with the current warmed OBJ capture, this supports investigating format-side
compiled execution for large Import before another central-table rewrite. It does not
establish a particular removable parser predicate, generic ledger cause or complete
first-use explanation. No further compiler sweep is selected from this localization.
The maintained runtime, full110/RSS qualification and package evidence keep their own
source identities.

## Independent current-source responsibility reads

Three bounded readers examine current Prepare, STL construction and the common Import
path against Assimp 6.0.6. They find no new STL-local numerical duplication or second
full-value validation. Current Prepare still builds an extra heap table of borrowed
replacement views; this is an already known, unpriced bridge, without evidence that
it explains approximately 40 us. Geometry's final pure limit-summary recomputation and
STL's temporary owned resource-identity copy are smaller shared candidates, also unpriced.
Do not initiate those changes merely to fill an optimization backlog.

The common read identifies one complete duplicated responsibility: resource sealing
rescans IDs, endpoints and counts already established by the graph's private atomic commit
paths. Keep unresolved-request rejection, actual authority/snapshot checks, cycle/depth
protection, storage admission, pre-transfer control and final publication gates. Its
removal can be justified by that closed writer boundary; no large latency claim follows
from source reachability. The next source change is limited to this repeated pass, with
existing control/budget/resource-observation checks and an ordinary affected comparison.

Machine-local `pgo-crates-20261115/` retains build/selection receipts, all actual rustc
arguments, warnings, raw observations and reconciled pairs. The three read-only reports
remain under `.git/baozi-review/format-depth-execution/fresh-*-root-cause-20261115.md`.
All three agents are closed; no source implementation is part of this diagnostic.
