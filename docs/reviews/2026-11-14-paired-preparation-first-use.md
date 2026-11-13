# Separate first use from persistent preparation in both libraries

Both libraries retain a substantial difference on changed OBJ preparation after
process warming. Baozi's small OBJ child medians are 3.208/3.208 us, against
Assimp's 0.458/0.458 us. OBJ1024 is 55.78125/56.5105 versus 25.29175/25.208 us.
First use contributes additional time in both callers; executable residency alone
cannot explain the persistent difference.

This corrects a possible inference from the
[earlier Baozi-only repeated-call measurement](2026-11-14-small-preparation-first-use.md):
its warmed 3.375-us Baozi time cannot be compared with a first-call 4.8-us Assimp
ordinary time. Both sides need the same repetition treatment.

## Actual complete callers

Baozi source is `293f27c`, including the
[unchanged-profile-state sharing](2026-11-14-unchanged-profile-state.md).
The independent Rust caller uses the maintained
`baozi_asset_consumer::comparison::measure_file` with Prepare/Memory. The C++
caller uses the maintained `comparison::run` with the same stage, fields, normal
policy and work request, linked to the original pinned Assimp 6.0.6 F32 static
library. No product or maintained consumer body changes.

Every call performs a new complete import and preparation with new Scenes,
operation state and reports. Baozi rebuilds its importer and compiled request;
Assimp rebuilds its Native/Importer and loads its input. Only the maintained
preparation interval supplies `stage_ns`. Earlier imports, result observation and
destruction remain on the original sides of that clock. No Scene, parsed result,
normal buffer, operation or application output is reused between calls.

Each child executes one first call, four excluded internal calls, 128 retained
subsequent calls and one last call. Each of four original fixtures has 23 fresh
children per engine/round, with three excluded and twenty retained. Two rounds
reverse case order and alternate engine order per child. There is no concurrent
build, test, sampler or collector.

All 368 children succeed, representing 49,312 complete calls. Every call's
returned summary fields except time match its engine's initial summary. All 736
first/last observations pass the maintained analytic and precision validator.
These are aggregate source/output observations, not full per-call bit digests.
Each child contributes one median of its 128 subsequent calls; those calls are
not treated as 128 independent child samples.

## Observed medians

Microseconds, round 1 / round 2. The [48-row CSV](2026-11-14-paired-preparation-first-use.csv)
retains first, subsequent-child-median and last statistics and IQRs for each engine.

| Original case | Baozi first | Assimp first | Baozi subsequent | Assimp subsequent |
| --- | ---: | ---: | ---: | ---: |
| OBJ1, missing normals | 41.0835 / 39.979 | 4.875 / 5.0415 | 3.208 / 3.208 | 0.458 / 0.458 |
| OBJ1024, missing normals | 97.2915 / 98.583 | 41.354 / 42.4995 | 55.78125 / 56.5105 | 25.29175 / 25.208 |
| GLB1, preserve | 1.083 / 1.2705 | 0.333 / 0.375 | 0 / 0 | 0.084 / 0.084 |
| STL1, preserve | 1.0415 / 1.1875 | 0.3955 / 0.250 | 0 / 0 | 0.083 / 0.083 |

The tiny Baozi zero medians reflect timer quantization near 41 ns, not zero
execution cost. Preserve cases exercise the accepted summary path and do not
generate normals. They must not be used to claim that changed publication is free.

The callers have different linker contexts from the ordinary CLI workers.
Repetition warms code, input/allocator state, caches and branch behavior together.
These diagnostic times do not replace the complete fresh-child matrix, establish
a new ordinary ratio, isolate a pure allocator/page penalty, or price every stage.
The current [nine-stage clock](2026-11-14-small-preparation-phases.md) measures
first preparations, so its independent cold medians cannot be subtracted from
these subsequent medians.

The next bounded question is how much subsequent preparation remains in numerical
generation versus destination construction and completion. The pinned Assimp
path uses ordinary edge-cross normal arithmetic and in-place mesh updates;
Baozi preserves robust numerical behavior and immutable Scene publication.
Those are concrete responsibility differences, not an inherent language penalty.
The existing large-normal CPU profile does not directly price a one-face operation.
Do not repeat already rejected token/cursor, detector-entry, empty-domain or
getter experiments to answer this new stage question.

Local artifacts under `target/review/format-depth-execution/` are
`paired-small-preparation-{build-manifest,receipt,summary}.json`, the summary CSV
and raw per-child/first/last observations. Diagnostic executable SHA-256 values:

| Caller | SHA-256 |
| --- | --- |
| Baozi | `3e32fa8192bfb2764bf09f06f5f17e448c1cbeef7db32b1c45e567b9f3962fb2` |
| Assimp | `31ce1e14a271d00b4f571335031a0f57899e082aeee0fb1bdd0de327a2e65df3` |

The static reference library, original compile flags, maintained caller sources
and both independent drivers have recorded hashes. Current ordinary source
remains `293f27c`; no product speedup, new RSS result or completed goal is claimed.
