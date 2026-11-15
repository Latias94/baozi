# Separate selected-edit work from preceding process state

After the [primitive-local repair](2026-11-15-primitive-local-attributes.md), one selected
three-vertex Normal operation has 47 actions at 512 primitives and 51 at 8,192, with the same
1,500 B invocation peak. Yet subsequent complete calls rise from roughly 3.6 us to 24 us.
Two locating builds and one same-executable history intervention show that preceding large
imports can produce a comparable delay without increasing the target Scene or operation work.
They do not identify an additional linear traversal or price cache, allocator and scheduling
contributions separately. No production treatment or ordinary speedup is claimed.

Runtime remains `2ab9bbc93d3fd2e5da585d92e6a6f73e580a5640`. All 882 qualified runtime inputs
remain unchanged. The [complete current ordinary comparison](2026-11-15-primitive-local-attributes.md)
still owns the fourteen-case/110-path and five-case RSS qualification. Four small-model timing
identities remain unresolved; this follow-up does not close the original goal.

## Inspect the actual selected ownership path

A bounded independent source reader follows explicit singleton discovery, normal preparation,
Core selection/planning, actual storage, publication and retired-owner destruction. It finds
zero additional unmetered whole-Scene traversals. The metadata binary comparisons and boundary
row reads are actually metered. Single publication replaces one fixed child; retirement drops
that primitive's local owner graph, whose shared numerical payloads remain alive in the replacement.
No sibling table, ancestor geometry owner or global profile directory drops inside the call.

This is a bounded negative result, not proof that every implementation cost is optimal. Assimp's
public normal dispatcher does visit all meshes and skips those with authored normals. Baozi's
singleton route does not execute that whole-Scene dispatcher. Similar 8,192-primitive elapsed
values cannot establish identical mechanisms.

## Locate completion before subdividing the earlier path

The first isolated diagnostic adds two timestamps around Core's
`finish_output -> commit -> drop(retired)`. Record the inner elapsed value through one atomic
and read/reset it after the original public outer timer. The same seven cases and callers pass
42 children / 336 complete operations across both engines. First calls remain separate from
the median of seven new subsequent calls within each child; no Scene is edited twice.

Microseconds, subsequent complete-call medians:

| Target count / position | Outer | Completion | Same-call earlier residual |
| --- | ---: | ---: | ---: |
| 512 / first | 4.959 | 0.625 | 4.334 |
| 512 / last | 5.042 | 0.750 | 4.292 |
| 8,192 / first | 21.958 | 2.416 | 19.666 |
| 8,192 / last | 23.917 | 2.375 | 21.459 |

The residual is computed per call before aggregation. Separate medians need not sum to the
outer median. Completion grows, but it does not account for most of the observed difference.

A second isolated build adds four disjoint earlier intervals: runtime startup, actual normal
preparation, replacement/mapping bridge, and Core build. It keeps the completion interval and
passes the same 42 children / 336 complete operations and original value/pointer/generation
checks. Subsequent first-target observations in us are:

| Target count | Startup | Normal preparation | Replacement bridge | Core build | Completion | Outer |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 512 | 0.208 | 0.791 | 0.250 | 1.375 | 0.541 | 4.167 |
| 8,192 | 1.542 | 6.250 | 1.333 | 9.791 | 2.458 | 24.500 |

The increase is distributed across responsibilities whose source scope is selection-local.
This does not select a new O(N) loop. These instrumented binaries are distinct from ordinary
qualification; their endpoint values are locating observations rather than improvements.

## Change recent import history while holding the target fixed

Use one executable with the unchanged production libraries. Each call first imports a new
target Scene, captures all target positions/authored normals and IDs, then optionally imports
and destroys an unrelated one-primitive or 8,192-primitive Scene. Both intervening inputs have
the same triangle values and complete input checks. Only afterward time public `generate_normals`
on the target. Keep every original output value, unchanged numerical address, target and
generation/report assertion. The intervening work stays outside that clock.

Three fresh children per combination run eight fresh target Scenes each: 18 children / 144
target operations, plus 96 checked intervening imports. Case order reverses in the middle
child. Every observation passes; no first call or slow observation is discarded.

Microseconds. Subsequent medians first aggregate seven calls within each child, then three
child medians. The [18-row export](2026-11-15-selected-edit-state-history.csv) retains all
eight calls per child and the actual unchanged counters.

| Target primitives | Intervening import primitives | First call median | Subsequent median | Target actions |
| ---: | ---: | ---: | ---: | ---: |
| 512 | none | 36.792 | 5.333 | 47 |
| 512 | 1 | 34.458 | 4.000 | 47 |
| 512 | 8,192 | 44.417 | 25.042 | 47 |
| 8,192 | none | 43.375 | 24.000 | 51 |
| 8,192 | 1 | 48.584 | 24.333 | 51 |
| 8,192 | 8,192 | 47.750 | 27.708 | 51 |

An unrelated large import can make the unchanged 512-primitive target operation take about
25 us while it still performs exactly 47 actions and retains a 1,500 B invocation peak.
Target size is therefore not necessary to produce a delay of this scale. A later tiny import
does not restore the large target's faster state, so this is not a reversible warm/cold switch
or a production prewarming recommendation. The intervention combines actual import, input
checking and destruction state; it does not isolate one cache level or allocator mechanism.

The initial history build incorrectly reused the old caller artifact despite a changed source
path. Its six-argument contract preflight failed before any collection. Retain that rejected
receipt. An independent package/program name forces the actual new caller build; require a
non-fresh compiler artifact and verify the new arguments, returned history field and expected
target counters before accepting observations. No ordinary or earlier diagnostic result is
reclassified from this rejected build.

## Consequence

Keep the observed large repair and its actual source locality. Do not implement another
whole-Scene rewrite to explain this residual: no extra such traversal was found, and the
history intervention reproduces comparable latency without changing target work. Further
source work needs an actual product defect or a distinguishing current cost, rather than
assuming each extra microsecond represents another removable validation pass.

Diagnostic SHA-256 identities:

- Completion: `38d7554d88bbfbddad45711d5642fb130179c0c3942076c138041c24f8e8b1d3`.
- Earlier phases: `81896a3f5e56628a3a60c78856e278c96770efbde2fdfbaf25b342d04d771d4b`.
- Verified history: `9854a9f2c51870934d63b95adb2b2174c96aab478f5b62f15164b358134cf294`.

All builds and collections run serially with no active agents or competing sampler during
collection. Only the owned isolated overlays are restored; main runtime source is unchanged.
Machine-local `primitive-local-residual-completion-20261115-*`,
`primitive-local-residual-phases-20261115-*` and `primitive-local-history-20261115-*` retain
raw calls, per-call durations/residuals, exact source/build identities and the rejected preflight.
