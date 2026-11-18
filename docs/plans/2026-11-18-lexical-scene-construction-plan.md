---
title: Keep fresh Scene construction in one lexical scope
type: refactor
date: 2026-11-18
artifact_contract: ce-unified-plan/v1
parent: 2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 39975589
---

# Keep fresh Scene construction in one lexical scope

**Outcome: retired on 2026-11-18.** The complete implementation passes behavior
checks, but both ordinary comparison rounds have zero qualifying repeated gains
or regressions. Removing the concrete forwarding boundary grows the linked
instruction section by 490,812 bytes and duplicates several common builders
from one instance to four. Restore the accepted implementation rather than
retain this trial. All 1,069 qualification inputs and 602 ordinary inputs match
the accepted source after restoration. The design below records the tested
proposal, not the current architecture.
[Executed results and limits](../reviews/2026-11-18-lexical-scene-construction.md).

The hidden materializer currently asks Import to supply two fixed forwarding
functions. All located production and test callers select the same Core
algorithm. This exposes a compilation arrangement as a caller responsibility
and transports completed domain owners across the artificial head/tail split.

Remove that protocol. Build the seven domains as lexical locals inside the
existing output-storage callback, with one final table assembly. No partial
Scene, new root allocation, readiness state or replacement callback interface
is needed. This is a common construction-interface change, not a format-specific
parser optimization.

The bounded source audit closes the actual callers, fields and error paths.
Current native evidence does not establish a principal latency saving from
this deletion: most qualified copy instructions belong to session processing.
The separate terminal-owner audit selects no complete rewrite; do not combine
one with this cut.

## Implementation and deletion

1. Move the ordered head and tail statements around the existing typed geometry
   writer in the same materialization callback.
2. Remove `SceneCommonFunctions`, both function aliases, `SceneCommonInput`,
   `SceneHead`, `SceneGeometryOutput`, Import's two forwards and their aliases.
   Remove the callback parameter and migrate every actual caller.
3. Keep completed tables private to Core after the last external type consumer
   disappears. Preserve the actual candidate and publication interface.
4. Remove obsolete maintained ADR instructions and qualify the final source.
   Historical reports keep their original source identities.

## Required behavior

- Preserve spatial, node, appearance, geometry, deformation, animation and
  profile order, including the exact placement of each aggregate deduction.
- Use the original execution, pending output reservation and nested factories.
  Partial locals must die inside the callback before storage refund.
- Keep actual source reads, precise width/bits, geometry source error `E`, its
  borrowing/non-Debug cases and all original semantic/runtime detail.
- Preserve actual scratch lifetime and pre-allocation capacity admission.
- Emit Validate only after complete tables and retained output ownership exist.
  Relations and their interruption remain outside the construction callback.
- Preserve real DraftBuilt, parser acceptance, original terminal precedence,
  final control and generation admission. No publication inside construction.

## Verification and retention

Run the existing direct/Validate/source-error tests first, then affected Core,
Operation, Import and Postprocess tests and strict lint. After integration,
run workspace/docs/consumer/fuzz/format checks with one serial toolchain owner.
No new test framework or Cartesian fault matrix is required for this
orchestration-only change.

Compare the accepted `d6386fae` executable with the final ordinary candidate
using the existing two reversed original32 memory rounds, original clocks and
all model/precision oracles. Preserve absolute values and IQRs. Investigate any
qualifying repeated regression; do not claim a speedup from protocol deletion
or linked sharing alone. Source/error specialization can change when the two
fixed functions disappear and must not be assumed beneficial.

If retained, commit the complete cut and qualify its exact current source with
the original package/archive, full110 and whole-child RSS methods. The parent
goal and its original timing requirement remain active.
