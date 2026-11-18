---
title: Preserve custom fields during numeric space conversion
type: fix
date: 2026-11-18
artifact_contract: ce-unified-plan/v1
parent: 2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: f1639b59
---

# Preserve custom fields during numeric space conversion

**Implementation checkpoint:** Both real regressions fail on the original
Custom guard and pass after its deletion. The complete facade handoff binary
passes four tests and the selected Core/Postprocess space suite passes 120.
The frozen combined source now passes workspace 2,945/six existing skips, all
29 doctests, strict workspace checks, independent consumers and fuzz. Ten actual
archives match all 613 Rust members and ten READMEs; twelve configurations,
independent-format eight and glTF eight/one ignore pass. Both full110 rounds
pass all oracles but have eleven paths above 3x each; five same-method RSS cases
pass. This implementation is complete; the parent timing goal remains active.
No new performance gain is claimed for this product correction.
[Executed failure, implementation and limits](../reviews/2026-11-18-custom-field-space.md).

The U6/U7 completion audit identifies weak direct coverage for imported custom
fields followed by numeric coordinate conversion. Two real PLY/glTF public
regressions expose an unconditional rejection of every custom field whenever
coordinates change. This prevents conversion of ordinary temperatures, IDs and
opaque vectors even though the existing writer assigns spatial behavior only
to Position, Normal and Tangent.

Remove that blanket rejection and its now-producerless public error variant.
Keep unknown custom values, exact scalar types, names, domains and provenance;
numeric conversion changes only known spatial semantics. If triangle winding
changes, Corner custom fields follow the same existing corner permutation as
other Corner fields. Do not infer semantic meaning from a name, tuple width or
format. No policy flag, format exception or compatibility route is needed.

Assimp 6.0.6's `MakeLeftHandedProcess::ProcessMesh` in
`code/PostProcessing/ConvertToLHProcess.cpp` transforms explicit position,
normal, tangent and bone fields; `ScaleProcess.cpp` similarly scales known
position/animation data. This supports semantic dispatch, not a claim that
Assimp exposes Baozi's admitted arbitrary custom fields.

First execute both real regressions against the original guard. Then remove
the guard and its error mapping, migrate only tests for the retired rejection,
and preserve actual numeric, topology and tangent-encoding failures. Test
reflection plus unit scaling with a new generation and exact opaque-field
bits; reuse the existing winding-only and rollback tests. Complete integrated
workspace, consumer and artifact checks with the pending Import ownership
qualification. Performance is not the rationale for this product correction;
do not assign it the preceding Import-only candidate's timing results.
