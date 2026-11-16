# Remove constant-zero domain scratch metrics

Seven private domain measurement interfaces exposed `scratch_bytes()` after
their local scratch had ended; every implementation returned literal zero.
`SceneDomainMetrics` carried that value through all seven metric builders,
and `remaining_limits_after` subtracted it from the Scene scratch allowance.
Remove the getters, aggregate field, assignments and subtraction together.

This removes a stale interface, without retiring a limit. Actual node graph
planning still compares each required scratch capacity against
`SceneValidationLimits::max_scratch_bytes` before growth. Central relations
still size and admit their actual scratch, return the original ScratchBytes
detail on refusal, and release their physical reservation. Their completed
lifetimes do not contribute a cumulative byte count to later domains. The
same actual live budget also continues to cover simultaneous allocations.

Existing tests retain real reservation/resize/allocation observations, inclusive
and one-short graph scratch limits, interrupted cleanup and later-domain
availability. Remove assertions that merely invoked a deleted zero getter.
The existing aggregate remainder fixture now supplies a nonzero scratch
allowance of 37 and checks that it survives all logical-domain subtractions
unchanged. No additional test framework or public compatibility method is added.

Core all-feature nextest passes **740 tests, four existing skips**. Strict
Core all-target/all-feature Clippy, Import/Postprocess all-target/all-feature
checks and workspace formatting/diff checks pass. An initial test-only
unused-binding cleanup matched a different, similarly shaped measurement
call and caused `E0425` before tests ran. Correct the binding at its actual
consumer and remove the unused one by enclosing test name; production code
is unchanged by that correction. The first red log remains separate from
the six successful affected checks. No tests are added or removed.

No timing or RSS claim is made for deleting pure zero facts. The complete
comparison and actual-package authority remains
[runtime dbf8a27f](2026-11-17-layout-byte-quota-qualification.md), before this
cleanup. It is not relabelled as a new campaign. The parent's original
performance requirement remains unmet.
