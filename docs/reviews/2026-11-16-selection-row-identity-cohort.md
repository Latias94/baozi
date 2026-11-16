# Selection-row source comparison across fixed executable-identity cohorts

A bounded follow-up separates the previous single-build observation from a real
architecture decision. Four prespecified signed identities per source produce no
repeated >=1 us increase beyond both cohort IQRs on the four inspected endpoints.
GLB32 Extract's cohort differences are +0.05225/+0.16675 us; OBJ1 Prepare's are
-0.44800/-0.08325 us. This is descriptive evidence, not equivalence or a demonstrated
speedup. All sixteen reports/four original memory lanes pass the original oracles.

The [initial implementation](2026-11-16-selection-row-storage.md) was withdrawn
at its gate and that decision/observations remain intact. Subsequently a
[signature-only same-code control](2026-11-16-allocator-code-identity.md) establishes
an executable-identity effect larger than its recurring unrelated Extract increase.
That changed the evidence available for an explicit reintegration decision; this
follow-up does not silently relabel the initial trial as a success.

## Fixed diagnostic population and actual collection

Use exactly the archived accepted `33bbe7f1` and combined-row `c1d30395` normal
programs, without rebuilding or modifying source. Before collection, record four
equal-length signing identifiers for each, all sixteen reports, orders
0/1/2/3 with reference then candidate and 3/2/1/0 with candidate then reference,
and the four endpoints: OBJ1 Prepare/Extract and GLB32 Prepare/Extract, memory mode.
The candidate stays withdrawn throughout this diagnostic. No signature identity
is selected or discarded after observing its value.

Every signed copy's `__TEXT` contents/addresses match its actual original source
program. The two source programs have independent CDHashes even when an identifier
suffix matches; that suffix is not a matched allocator seed. Use one fixed worker
path/inode for every report, with no write while a child runs. The ordinary
collector keeps twenty retained fresh children after three excluded warmups, original
model/precision oracles, fields/normals/work limit and separately pinned F32/F64
Assimp 6.0.6 controls. No allocator flags, compiler/profile, clock or model bytes
change. All agents, builds, tests and recorders have ended before collection.

Preserve all [64 per-identity rows](2026-11-16-selection-row-identity-cohort.csv).
For each source/endpoint/round, compute the median and inclusive-quartile IQR of
its **four identity medians**. These are separate from the original twenty-child
within-image IQRs. Do not pool children or call the four identities independent
source builds. The declared harm screen requires candidate-minus-reference >=1 us,
above both cohort IQRs, in both rounds. It is not a confidence interval or an
original full-lane acceptance rule.

| Endpoint | Reference cohort us R1 / R2 | Candidate cohort us R1 / R2 | Delta us R1 / R2 |
| --- | ---: | ---: | ---: |
| obj-repeated-1 prepare | 32.29150 / 32.66650 | 31.84350 / 32.58325 | -0.44800 / -0.08325 |
| obj-repeated-1 extract | 1.47900 / 1.60425 | 1.58325 / 1.62500 | +0.10425 / +0.02075 |
| gltf-shared-32 prepare | 0.53125 / 0.61450 | 0.56250 / 0.60400 | +0.03125 / -0.01050 |
| gltf-shared-32 extract | 6.30200 / 6.18775 | 6.35425 / 6.35450 | +0.05225 / +0.16675 |

GLB32 Extract reference cohort IQRs are 0.67725/0.41725 us; candidate cohort IQRs
are 1.01025/0.770875 us. OBJ1 Prepare reference cohort IQRs are 0.64650/0.40150 us;
candidate IQRs are 1.59850/1.890625 us. None of the four endpoints meets the stated
harm screen. Neither the small reductions nor increases establish a source latency
effect. The original single-build increase remains a genuine observation for its
specific binary, with actual allocator-path attribution; this cohort does not erase
that run or resolve every source/identity interaction.

## Explicit architectural decision and unchanged acceptance

The implementation removes a real duplicate descriptor allocation, its independent
admission/drop path and mapping-only initialization. It captures one stable request
before source/morph preflight and retains actual mapping, payload and detached
evidence obligations. Its actual behavior tests, bounded correctness review and
independent consumers were already completed. Its retention does not need a speedup
claim, because reducing those unnecessary responsibilities is part of the user's
product goal. The initially apparent repeated unrelated-path harm is no longer
supported as a stable cross-identity source effect by the broader prespecified
contrast; absence of that signal is still not proof of equivalence.

The [integration plan](../plans/2026-11-16-selection-row-integration-plan.md) therefore
reapplies only the exact reviewed 34-path patch. Verify all 936 final qualification
and 603 runtime hashes against the already executed implementation. Use the
**original normal linker-signed `c1d30395` executable**, never any diagnostic
signature cohort member, for new full 110-path/RSS acceptance. Actual packages and
archive bytes must be qualified for that reapplied source. The old withdrawal,
failed native follow-up and every original sample remain retained.

No formal threshold, endpoint or case is relaxed. Normal single-build full results
can still exceed the parent goal and require further work. This is an architecture
retention decision informed by new attribution, not a way to choose a favorable
binary identity or to declare the three remaining slow paths solved.

Machine-local `selection-row-identity-cohort-20261116-*` retains the prespecified
population/order/screen, all signed image identities and section checks, sixteen
raw reports and cohort summary. `selection-row-integration-20261116-reapply.json`
records the exact patch/hash/source correspondence and the explicit decision scope.
