# Locate shared first-use state across complete format imports

A preceding complete OBJ, PLY or glTF import substantially reduces the next new STL import's
diagnostic time. The largest affected named construction boundaries are the common head and
tail. A material part of small STL's first-use cost is therefore shared with other formats;
it is not specific to STL byte decoding. The experiment changes code, allocator, cache and
prediction state together. It does not isolate their individual shares or establish a product
prewarming strategy.

The shipping runtime remains `a76a07f`, with documentation at `53853a1`. No production source
changes. Ordinary STL1 memory Import remains 84.771 / 77.188 us against Assimp 6.0.6
14.729 / 17.021 us in the [qualified comparison](2026-11-15-invocation-local-storage.md).
The new numbers below come from one differently linked diagnostic executable and do not
replace those results.

## One program and bounded intervention

Use the current eleven-span Import overlay and the unchanged complete `comparison::measure_file`
library function. One small diagnostic driver selects an optional complete prior import, then
executes three complete new target imports. Each call creates its own importer, plan, session,
Scene and report; model storage, request state and outputs are not reused. Source loading,
public endpoint clocks, observation and destruction retain their original positions. The driver
prints one JSON object only after all calls finish, with explicit chronological target slots.

There are five prior conditions: none, STL1, OBJ1, PLY triangle1 and GLB1. Targets are the original
STL1 and STL1024 cases. Each condition/target has 23 fresh children per round, with three
excluded children and twenty retained. Two rounds reverse prior/target order and rotate cells
within child index. There is no concurrent build, test, sampler or agent. All **1,748 maintained
analytic/precision validations pass**: 1,380 target calls and 368 nonempty prior calls across
460 children. The [720-row export](2026-11-15-cross-format-first-use.csv) retains all target
calls, stages and IQRs.

Both modes use the same binary, current source, Rust 1.95/O3/ThinLTO/one codegen unit/System/
unwind and original corpus. There is no cross-binary subtraction in the treatment comparison.
None remains a true first complete import in that child. Other conditions intentionally
execute prior work; its real cost is outside the observed target call only because this is a
state-localization experiment. It must not be moved outside a shipping performance endpoint.

## Actual first target calls

Values are medians in microseconds. Head and tail are inclusive materialization children;
their medians are not an exclusive decomposition of the endpoint.

| Prior complete import | STL1 endpoint R1 / R2 | Head R1 / R2 | Tail R1 / R2 |
| --- | ---: | ---: | ---: |
| None | 66.9795 / 70.9790 | 12.1455 / 12.9585 | 12.4790 / 13.2085 |
| STL1 | 19.4370 / 19.6460 | 2.6250 / 2.7295 | 3.6250 / 3.6670 |
| OBJ1 | 32.2705 / 29.5835 | 3.3330 / 3.1665 | 3.7500 / 3.7290 |
| PLY triangle1 | 31.8125 / 29.5835 | 3.1460 / 3.1250 | 4.2290 / 4.1250 |
| GLB1 | 31.1040 / 31.2290 | 2.9165 / 2.9795 | 3.7915 / 3.8750 |

The None endpoint IQRs are 16.6040 / 15.6250 us. After OBJ they are 5.79175 / 5.28075 us;
after PLY 9.4590 / 2.56275 us; after GLB 6.5625 / 3.60375 us. Each cross-format first-target
endpoint difference exceeds both condition IQRs in both rounds. This is a reproducible
state effect, not an accepted source optimization.

Actual materialization is 33.7085 / 36.0215 us without a prior import, versus
17.6880 / 15.9380 us after OBJ, 17.6665 / 16.2920 us after PLY and 17.3955 / 16.9375 us after
GLB. The matched first STL1024 target has the same pattern:

| Prior complete import | STL1024 endpoint R1 / R2, us |
| --- | ---: |
| None | 86.0000 / 89.1880 |
| STL1 | 37.6040 / 37.7295 |
| OBJ1 | 49.0205 / 49.3960 |
| PLY triangle1 | 48.0005 / 47.2290 |
| GLB1 | 48.4370 / 49.5000 |

The STL1-prior condition is a same-format positive control. Cross-format priors do not reach
that target time. The remainder can contain format-specific execution state as well as
different allocation and data effects; it is not a measured exclusive price for STL parsing.
All conditions still execute real detection, decoding, construction, limits and completion.

## Source implication and limit

The ordinary release already contains one concrete `SceneHead::build` entry and one
`finish_scene_tail` entry. Their addresses in the frozen executable are `0x10027b308` and
`0x100276954`. Thus this observation does not discover duplicated format-specific head/tail
algorithms that a new shared callback would remove. The source/error-specific materialize
instances and actual geometry writers are a different scope. Named spans and their page
positions alone do not establish executed instruction cost.

The earlier [executable-page intervention](2026-11-14-current-small-import-causes.md)
already establishes a code-residency contribution on its historical source; stack touching
removes much less. This current cross-format observation now distinguishes shared first-use
state from a purely STL-local explanation. It still cannot allocate the current time among
instruction residency, allocator state, cache, prediction, or a particular removed source
responsibility. It also does not justify a thread pool, async parser, model cache, separate
trusted backend, or broader generic-sharing rewrite.

The [selected-responsibility measurement](2026-11-15-remaining-edit-responsibilities.md)
separately bounds small OBJ's repeated source preflight and geometry plan. Those roughly
one-us/sub-one-us spans do not explain its full ordinary gap. Together these results favor
further attribution of the common executed construction/control path over another small
format-local wrapper deletion. No new production treatment or performance win is claimed.

Machine-local `cross-format-first-use-*` artifacts under `target/review/format-depth-execution/`
retain source hashes, complete overlay, compiler-artifact build, raw child responses and
summaries. Binary SHA-256 is
`008a294e0f5225a284fffebc0ae50a96f2ebecd4f526d56bc94002ec325310cc`.
All 942 integrated verification and 606 ordinary runtime input hashes still match the qualified
source. Two original full110 rounds and five same-method RSS observations remain authoritative;
the four repeated timing breaches leave the active goal unfinished.
