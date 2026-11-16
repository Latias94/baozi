# Current qualification after initialized-byte quota retirement

Runtime `dbf8a27f6260b381b68b69ee4d2871e85e8a46ea` passes every original
model/precision oracle in two complete 110-path rounds. The same three paths
remain above 3x in both rounds: OBJ1 Prepare file/memory and STL1 memory
Import. Each round also has one different short Extract endpoint above 3x.
The original timing requirement and the 1.2x aspiration remain unmet.

This qualifies the [profile-count cleanup](2026-11-17-profile-owner-counts.md)
and [complete byte-policy retirement](2026-11-17-retire-layout-byte-quota.md).
The latter's reversed paired comparison records zero qualifying gains or
regressions and retains its own decision. This full campaign does not isolate
the causal effect of either change.

## Exact source and method

Use the preserved ordinary executable, SHA-256
`f93af958a7a31b34531eda1aa2426c1ee01db1db4d0c5a041975e98a62bd2fb6`,
5,409,840 bytes, with the unchanged Rust 1.95.0 O3/ThinLTO/one-codegen-unit/
System/unwind recipe. The 1,013 ordinary build inputs and 941 qualification
inputs overlap: **1,067 distinct files** match actual committed Git blobs and
the working tree. The qualification freeze records the pre-integration
`20305d6c` base; the separate committed association records `dbf8a27f`.
These identify the same measured and validated source bytes.

Keep Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`, its original
F32/F64 probes, the original fourteen cases, all 110 file/memory paths, fields,
normal policies and endpoint clocks. Each engine retains twenty fresh-child
samples after three excluded warmups. All agents, builds, tests and recorders
end before ordinary collection. After both timing rounds, run the existing
five-case Darwin `time -l` whole-child RSS method with three children per
engine and no warmups. Actual package rehearsal follows serially. No affinity,
prewarming, compiler treatment or source-precision change is introduced.

## Complete ordinary values

The [220-row export](2026-11-17-layout-byte-quota-qualification.csv) preserves
every median, IQR and ratio. Selected medians, microseconds:

| Endpoint | Baozi R1 / R2 | Assimp R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare file | 31.3540 / 32.5625 | 5.3330 / 5.3750 | 5.879 / 6.058 |
| OBJ1 Prepare memory | 34.1455 / 31.5835 | 5.7500 / 5.1250 | 5.938 / 6.163 |
| STL1 Import memory | 69.7295 / 61.9790 | 14.3540 / 14.2080 | 4.858 / 4.362 |
| OBJ16384 Import memory | 2,250.3960 / 2,292.3125 | 2,367.1670 / 2,376.4165 | 0.951 / 0.965 |
| OBJ16384 Extract memory | 41.4790 / 42.3540 | 180.1255 / 179.5620 | 0.230 / 0.236 |
| Grid128 Pipeline memory | 10,329.1875 / 10,213.8330 | 8,613.4165 / 8,605.2080 | 1.199 / 1.187 |
| GLB32 Import memory | 296.0630 / 294.8745 | 151.8330 / 163.2505 | 1.950 / 1.806 |
| STL1024 Import memory | 86.7915 / 82.9170 | 39.4795 / 36.8750 | 2.198 / 2.249 |
| PLY F64 Import memory | 90.6250 / 98.6875 | 136.5830 / 127.7500 | 0.664 / 0.773 |

There are **4 / 4 paths above 3x**, with the same three repeating. Round one's
extra path is PLY triangle1 memory Extract, **1.6455 versus 0.5210 microseconds,
3.158x**. Round two's is STL1 memory Extract, **1.3955 versus 0.4375 microseconds,
3.190x**. Keep these short endpoints and single-round failures in the result.
Above 1.2x there are **42 / 42 paths**, 40 repeating. Neither threshold has
been reached across the full workload.

These results supersede the [971c3f05 full-source authority](2026-11-17-inline-factory-qualification.md)
for current comparisons. Cross-campaign nominal differences do not establish
a treatment gain from deleting one policy or wrapper.

## Whole-child peak RSS

The [five-row export](2026-11-17-layout-byte-quota-qualification-rss.csv)
preserves actual byte medians and ratios. One MiB is 1,048,576 bytes. These
include the complete child runtime and loader footprint; they are not
Scene-only allocation measurements.

| Memory Pipeline case | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.953125 | 25.640625 | 0.583 |
| Grid128 | 24.265625 | 36.31250 | 0.668 |
| GLB32 | 4.703125 | 2.90625 | 1.618 |
| PLY F64 | 3.56250 | 4.234375 | 0.841 |
| STL1024 | 3.671875 | 2.68750 | 1.366 |

All five ratios remain below 3x; GLB32 and STL1024 remain above 1.2x. This is
current qualification, not a paired RSS improvement claim.

## Behavior and actual artifacts

The exact current source passes **2,904 workspace nextest tests, six existing
skips**, all 29 doctests, strict all-target/all-feature workspace Clippy,
independent Assets 145 tests/one skip, Scene ten tests, fuzz library sixteen
tests and every fuzz binary check. Formatting and diff checks pass. Three
tests exclusively describing the withdrawn initialized-byte policy are
removed; actual physical/source/control/atomicity assertions remain.

Actual `scripts/check_packages.py --toolchain 1.95.0 --offline
--gltf-conformance` rehearsal passes. Ten real `.crate` archives contain the
exact expected set and bytes of **443 Rust members**. All twelve feature
configurations build and execute against this run's extracted registry
artifacts. The independent-format suite passes eight tests and direct glTF
conformance passes eight with one existing export-only ignore. The archive
receipt names clean accepted commit `dbf8a27f`, separately from the earlier
freeze base. No online publication or other-host qualification is implied.

Machine-local `layout-byte-quota-20261117-*` retains the original red fixture
and correction, final verification, exact builds, source association, paired
comparison, full timing/RSS reports and actual package receipts. This campaign
does not record a new native trace: the 97,111/85,477 instruction and 41/3
code-page observations remain attached to runtime `971c3f05`. The parent goal
stays active with the remaining small-call difference explicitly unresolved.
