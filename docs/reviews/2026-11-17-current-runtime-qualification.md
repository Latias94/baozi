# Current refactor state and complete qualification

Runtime `9db5d290ffe02e332854d93316b595a06c3b93fa` has complete current-source
behavior, ordinary timing, whole-child memory and actual package evidence.
The four-format product and independent extension paths are implemented;
the original timing requirement is **still unmet**. Keep the parent goal active.

Since the preceding complete source `b5ab4949`, the accepted changes scope
opaque JSON admission, delete unused Operation capabilities, complete STL
resources through the host, reconcile maintained package profiles, and separate
polling/exact-writing capabilities from unrelated progress/storage types.
All Baozi-owned contracts remain v1. No compatibility backend is retained.

## Current source and executed behavior

The [poll/writer report](2026-11-17-poll-and-writer-control.md) owns the actual
capability change and its affected comparison. Integrated current-source
verification passes:

- Workspace all-features nextest: **2,918 passed, six existing skips**.
- Workspace all-features doctests: **29 passed**.
- Workspace all-target/all-feature Clippy with `-D warnings`: pass.
- Assets **145 passed, one existing skip**; Scene **ten passed**, including
  eight independent-format cases.
- Fuzz library **16 passed**; all fuzz binaries compile; fmt/diff checks pass.

The final clean normal rebuild has the same executable SHA-256 as the tested
candidate:
`230cc8fb421bf9ae8b56d65862ccf3486807aac1647aea18081041f210a06450`.
It uses Rust 1.95/O3/ThinLTO/CGU1/System/unwind, the original caller and absolute
isolated build path. Only the builder's saved isolated inputs are restored.
All 1,013 ordinary inputs and 1,070 qualification inputs, a union of **1,070
tracked files**, stay byte-matched to the accepted source. Four unrelated private
diagnostic-driver inputs in the earlier integrated freeze remain separately
identified; they are not passed to `git show` as product files.

The bounded parent audit finds no additional missing R1–R9 behavior in the
inspected source and acceptance assertions. It identifies three real maintained
documentation mismatches: the material ADR's Height prohibition, the OBJ package
profile's point/line/material omissions, and the PLY package/support summaries.
Commit `a32c4270` closes those descriptions without changing maturity status.
This static audit is not substituted for the real integrated and artifact runs.

## Complete ordinary timing

After every agent, build, test and competing sampler ends, collect two original
14-case/110-path rounds. Keep fields, precision, normal policies, billion-unit
allowance, endpoint clocks and Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Use its separate F32/F64 controls.
Every series retains twenty successful fresh children per engine after the
original three excluded warmup pairs. All original model/precision oracles pass.

Microseconds, round one / round two:

| Original endpoint | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 32.876 / 32.709 | 5.188 / 4.875 | 6.337 / 6.709 |
| OBJ1 Prepare, memory | 34.438 / 31.417 | 5.000 / 4.980 | 6.888 / 6.309 |
| STL1 Import, memory | 65.958 / 71.105 | 16.021 / 18.375 | 4.117 / 3.870 |
| STL1024 Import, memory | 82.854 / 75.834 | 38.229 / 40.771 | 2.167 / 1.860 |
| GLB1 Import, memory | 182.104 / 188.646 | 119.563 / 129.605 | 1.523 / 1.456 |
| GLB32 Import, memory | 277.208 / 287.271 | 161.625 / 151.480 | 1.715 / 1.896 |
| Grid128 Pipeline, memory | 10,292.375 / 10,237.188 | 8,527.979 / 8,492.646 | 1.207 / 1.205 |
| OBJ16384 Extract, memory | 42.271 / 41.959 | 179.334 / 177.125 | 0.236 / 0.237 |

The [220-row CSV](2026-11-17-current-runtime-complete-lanes.csv) retains every
median, IQR and ratio. Each round has **66 paths at or below 1.2x and 44 above**;
42 of those identities repeat above 1.2x. Baozi is faster on 58/60 paths.
Exactly **three paths exceed 3x in both rounds**: OBJ1 Prepare file/memory and
STL1 memory Import. No other current full-round path exceeds 3x.

The separate original 32-path reversed comparison establishes zero stable
gains or regressions for the last capability change. It is not relabeled as
an improvement because selected linked ranges shrink. Earlier matched changes
retain their own outcomes; in particular, the
[opaque-data change](2026-11-17-opaque-json-admission.md) measurably removes
unnecessary work on the separately declared wide opaque inputs, with no stable
gain on the original GLB32 control.

The planning baseline's Grid128 Pipeline was 77.093/76.749 ms versus
8.803/8.766 ms; its GLB32 Import was 1.537/1.556 ms versus 0.141/0.138 ms.
The values above show substantial accumulated progress, with added source
semantics retained. They are historical before/current observations across
multiple accepted changes, not a matched attribution to the latest commit.

## Same-method whole-child memory

Run the unchanged five-case Darwin process-peak method after ordinary timing,
with three successful children per engine, no warmups and the original pipeline
endpoint. MiB:

| Input | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.922 | 25.656 | 0.582 |
| Grid128 | 24.219 | 36.297 | 0.667 |
| GLB32 | 4.609 | 2.906 | 1.586 |
| PLY F64 neighbors | 3.500 | 4.266 | 0.821 |
| STL1024 | 3.578 | 2.688 | 1.331 |

All five pass the original 3x memory requirement; GLB32 and STL1024 remain
above the 1.2x aspiration. These are whole-child peaks, not isolated Scene
capacity or heap attribution. The [RSS CSV](2026-11-17-current-runtime-rss.csv)
preserves bytes and ratios.

## Actual packages and independent extension

After all timing and RSS finish, the existing offline package rehearsal passes
on current source. Ten real archives have exactly **443 Rust members**, with
member sets and bytes checked against the frozen checkout. All ten packaged
READMEs also match, including the corrected OBJ/PLY profiles.

Twelve extracted-package feature configurations build and execute. The unchanged
independent format/application passes eight cases, including nested IO, typed
options/failures, source-domain behavior and owned output. The direct extracted
glTF conformance consumer passes eight with one documented reference-hazard skip.
Assimp's unchanged F32 control passes ten CTests; F64 passes seven. No package is
uploaded and no registry, push or PR action occurs.

Machine-local `poll-writer-final-20261117-*` retains exact source/build identities,
both full reports, RSS observations, the actual staging path and archive hashes,
member/README verification and comparator results. The real package command is
`python3 scripts/check_packages.py --toolchain 1.95.0 --offline --gltf-conformance`.

## Remaining work

The final-source behavior, artifact and comparison evidence is now current.
The original timing gate remains open, and the 1.2x aspiration is farther from
complete than the three original breaches alone. No language-wide conclusion
or missing-thread explanation follows.

Prior same-treatment first/subsequent-call experiments establish that tiny
Import and larger primitive scaling are distinct problems. They jointly change
residency, allocator, cache and branch state, so they do not price a pure page
penalty. Earlier native traces belong to their named earlier executables.
The remaining tiny-call difference is not fully explained by one demonstrated
removable responsibility on this current source. Do not turn another neutral
layout or hint experiment into a claimed root-cause repair.

Continue only from new causal evidence or an actual source/ownership/extension
problem. Keep required numerical, source, resource and cancellation duties at
their real owners. This report qualifies the completed work and explicitly
leaves the parent objective unfinished.
