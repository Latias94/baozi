# Integrated direct Scene: full timing and Darwin RSS qualification

The measured implementation is `f2f7864`: direct import and edits, checked domain construction,
actual resource observations, compact numerical rows and original quarantine causes. Its ordinary
binary is `compact-causes-baozi-probe`, SHA-256
`bba33bf329532d5fd50a5494f3234f5696eceb068f3231a05ac476323f445c96`. The source and behavior are
qualified in the [diagnostic-cut review](2026-11-12-compact-runtime-diagnostics.md) and its linked
predecessors. Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

**The memory criterion passes; the timing criterion does not.** Each full round has 34/110 paths
over 3x, with 33 repeated breaches. The active goal remains unfinished, and this result selects the
next attribution work. The complete results are in the [220-row CSV](2026-11-12-direct-scene-full-lanes.csv).

## Methods and checks

Two independent rounds cover the original 14 cases and all 110 stage/input paths, using 20 retained
fresh children after three excluded warmups per series. Original import, preparation, detached
extraction and complete pipeline clocks, native-object lifetimes, copied output and analytic
observations are preserved. Memory and file input remain separate; no warmed extraction, output
omission or concurrency-throughput substitution is introduced. Every input digest, analytic and
precision check passes; each engine has 20 successes in every series.

Both variants use their original profiles: Baozi Rust 1.95.0 O3/ThinLTO/one codegen unit/System/unwind,
and the pinned native F32/F64 controls. The same 1,000,000,000 work ceiling is used consistently
through this architecture's comparisons. All 1,575 build inputs and the 889 main source/consumer
inputs are verified. No build, test or sampler overlaps retained timing.

Five selected memory/pipeline cases separately collect three fresh children each, with no warmup,
under Darwin `/usr/bin/time -l`. The median is the whole child's maximum resident set size in bytes,
not library counters, live output capacity, heap-only allocation or stage-local RSS. These runs
are ineligible for speed claims. The preceding numerical-row binary is measured again with that
same method, separately from ordinary timing.

All current workspace 2,989/six manual skips, 52 docs, strict lint/format, maintained consumer/fuzz,
ten extracted archives and independent-format tests pass. Assimp F32/F64 CTests pass 10/seven.
They establish this finite checked profile, not every format, external ecosystem or other host.

## Remaining time costs

Examples below are current-source medians; each row represents a separately timed endpoint and
must not be added to another row to reconstruct the pipeline. Values are microseconds.

| Memory endpoint | Baozi R1 / R2 | Assimp R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| Single-triangle OBJ preparation | 79.021 / 78.376 | 5.396 / 5.250 | 14.64 / 14.93 |
| Single-triangle STL import | 117.188 / 120.312 | 15.584 / 15.042 | 7.52 / 8.00 |
| STL1024 import | 178.500 / 176.792 | 38.938 / 40.188 | 4.58 / 4.40 |
| Single-triangle STL extraction | 3.125 / 3.042 | 0.416 / 0.500 | 7.51 / 6.08 |
| GLB32 import | 516.438 / 493.896 | 150.792 / 155.229 | 3.42 / 3.18 |

Small unchanged preparation and detached extraction also breach repeatedly. Large-grid pipeline
already falls under 3x; model-size growth alone does not explain the remaining fixed costs.
Existing architecture-level removals and smaller error results are useful changes, but they do not
establish a language explanation or prove which remaining source region dominates an endpoint.

Next measure coarse original boundaries in the current source, especially actual normal preparation,
derived startup, source-bound edit planning/table construction, actual relations, evidence and
consuming completion. STL also needs actual import table/relation attribution. Keep ordinary
binaries unchanged, instrument only isolated diagnostic inputs, and mark observations ineligible for
speed acceptance. No internal thread pool or async rewrite is justified by this result alone.

## Same-method whole-process memory

| Memory/pipeline case | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 17,285,120 | 26,869,760 | 0.643 |
| `obj-grid-128` | 29,081,600 | 38,043,648 | 0.764 |
| `gltf-shared-32` | 5,537,792 | 3,031,040 | 1.827 |
| `ply-f64-neighbors` | 4,227,072 | 4,472,832 | 0.945 |
| `stl-repeated-1024` | 4,554,752 | 2,818,048 | 1.616 |

All five medians satisfy 3x. Against the contemporary numerical-row reference, candidate whole-child
RSS medians decrease by 114,688, 81,920, 81,920, 49,152 and 49,152 bytes respectively. These process
observations do not identify heap savings, error-path allocations or the source of page residency.
The original explicit physical-account snapshot remains unchanged; no accounting value is used as a
substitute for this method.

Machine-local reports are `target/review/format-depth-execution/compact-causes-final-ordinary-{1,2}`,
`compact-causes-final-{darwin-rss,reference-darwin-rss}`, `compact-causes-final-summary.json` and
`compact-causes-regular-rss-comparison.json`. These exact-source results supersede earlier complete
campaigns for current-source status, while preserving those historical measurements as their own
records. Any later runtime change needs its appropriate contemporaneous comparison and final-source
qualification; the target stays unchanged.
