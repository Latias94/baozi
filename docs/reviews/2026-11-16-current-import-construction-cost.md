# Current small Import cost remains distributed through construction

After [static format declarations](2026-11-16-static-format-declarations.md), current ordinary
STL1 Import is still 89.521/92.250 us versus Assimp 15.4585/16.2085. This observation follows
the actual current Import path before selecting another source change. Seven coarse regions
place the main interval in selected parsing/construction. A second diagnostic divides actual
Core construction into nine disjoint regions; no one final validation or reporting pass
explains the remaining difference.

Both diagnostics start from qualified production commit `461e20e6`. They copy source into
private directories and preserve the original byte-import caller, clocks, source/options,
budgets, callbacks, tables, progress, cancellation and completion. Add only fixed coarse
clocks and atomic observations. Read all observations after the original Import clock stops.
No clock is added per row or scalar, no check is removed and no invocation is primed or reused.
These changed programs are diagnostic-only and not timing-eligible for the ordinary goal.

For each diagnostic, two rounds reverse STL1/STL1024 case order. Each case/round excludes three
fresh children and retains twenty. All **92 complete calls plus two original-binary controls**
pass the original analytical/precision validator, with every non-time output equal to its
plain control. Every expected span fires exactly once per child. No agent, build, test or
other sampler overlaps collection. All original/copied source and binary hashes match after
collection. The instruments do not extend the public production API.

## Seven complete-import regions

The first program observes numeric-plan construction, the actual operation/session startup,
primary binding, automatic format selection, selected parse/construction, staging and final
completion/reporting. Per-child span sums do not exceed that child's original Import duration;
the remaining gaps include timer/bookkeeping, call/return and work outside the seven regions.
Component medians are not subtracted from another executable or added to price a routine.

| First diagnostic, medians in us | STL1 R1/R2 | STL1024 R1/R2 |
| --- | ---: | ---: |
| Whole Import | 70.0205 / 72.7705 | 86.2500 / 80.3545 |
| Numeric plan | 3.0420 / 2.9165 | 2.8335 / 2.6875 |
| Operation owner and session data | 4.5625 / 4.5205 | 4.5625 / 4.2710 |
| Primary binding | 5.0210 / 4.8125 | 4.7705 / 4.5420 |
| Format selection | 9.2085 / 8.8750 | 9.3125 / 8.2710 |
| Selected parsing and construction | 42.1665 / 44.4580 | 59.0620 / 55.0415 |
| Body staging | 0.6250 / 0.6045 | 0.6250 / 0.5840 |
| Finish and report | 2.4375 / 2.4795 | 2.6040 / 2.2910 |
| Unmeasured gaps | 2.7295 / 2.6260 | 2.6860 / 2.6035 |

The [36-row export](2026-11-16-current-import-regions.csv) includes medians and IQRs. This
diagnostic's whole Import is below its ordinary counterpart even though no duties are removed.
Changed compilation/layout and observation context prevent treating the difference as a gain.
The terminal snapshot remains the actual full Import product; this interval does not select
another terminal-evidence rewrite as the principal repair.

## Nine actual construction regions

The next private program retains those seven observations and adds nine nested Core intervals.
They follow the actual order of `NodeSceneConstruction::materialize`, `SceneHead::build` and
`finish_scene_tail`; no separate reconstruction or synthetic domain pass is introduced.
The nine spans' sum is no larger than their containing selected-parse interval in every child.
The remaining parent interval includes actual STL framing/declaration and host submission,
envelope checking, instrumentation and gaps not assigned to a construction region.

| Second diagnostic Core interval, medians in us | STL1 R1/R2 | STL1024 R1/R2 |
| --- | ---: | ---: |
| Node compilation | 4.5210 / 4.5205 | 4.4375 / 4.4170 |
| Spatial measurement and retention | 1.2090 / 1.2080 | 1.2500 / 1.2085 |
| Node retention | 1.3960 / 1.3545 | 1.4375 / 1.3750 |
| Appearance measurement and retention | 3.6040 / 3.6040 | 3.6455 / 3.5835 |
| Geometry measurement | 2.7500 / 2.7085 | 2.6250 / 2.7080 |
| Geometry retention | 5.7910 / 5.7085 | 21.3755 / 21.3750 |
| Deformation and animation | 4.1245 / 4.0830 | 4.5415 / 4.3545 |
| Profile and compiled-node temporary drop | 5.2920 / 5.3540 | 5.7295 / 5.4585 |
| Relations and candidate construction | 1.7920 / 1.8750 | 2.0000 / 1.9170 |

This program's selected-parse intervals are 39.1665/39.4170 us for STL1 and
56.8130/55.7500 us for STL1024. Whole Import is 64.8750/64.0625 and 81.6460/80.3540.
The [72-row export](2026-11-16-current-construction-regions.csv) includes the outer/nested
medians and IQRs. Those program-specific values cannot be spliced into the earlier coarse
program or ordinary totals. Each row is an inclusive region, not a price for checks alone.

Geometry retention's larger interval on STL1024 is consistent with its additional real
numerical output. The default material and Profile source/resource facts are actual products;
their regions cannot be deleted because the comparison later selects only Position. Deformation
and animation on this STL input have no authored payloads, and already use inline storage with
no standalone heap header. The older empty-domain ownership repair is not proposed again.

One narrower question is now eligible for a source audit: does a final inline payload with
**zero actual backing and no shared header** need an active storage reservation and physical
attribution token? The common factory currently creates them even for zero. This concerns
physical ownership, distinct from the real work/control and whole-candidate identity. Mutable
scratch reservations and their growth are separate consumers. No implementation is selected
before that bounded lifetime/consumer audit; the observed domain region is not a saving bound.

The first construction-diagnostic build was refused by `--locked` after the private caller
added a direct Core dependency. Preserve its failed receipt. The successful v2 exposes the
same inert observations through its already existing dependency chain, with no lock-file or
production change. All subsequent children use that successful frozen binary.

Diagnostic SHA-256 values: coarse
`0657d5215c0cb8a4e7e645e78d2501a6ebfee0121d49eea8d21b98e53f7a809e`, nested
`87cf0c73273f968029d9e61f6d9ba329b6ef369c531196747c9327dff86d05ca`.
Machine-local `current-import-spans-20261116-*` and `current-scene-spans-20261116-v2-*`
retain commands, source identities, original children, exact non-time comparisons and receipts.
This report changes no production source and requires no repeated full package/test campaign.
The current complete ordinary/RSS authority remains `461e20e6`; the parent goal stays active.
