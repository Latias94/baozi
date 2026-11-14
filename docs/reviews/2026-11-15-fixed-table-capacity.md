# Qualify fixed-table capacity once

The private typed-table writer no longer repeats the physical capacity check at every push or
requalifies the original capacity envelope at finish. Allocation already admits and qualifies the
actual backing; the closed writers keep that Vec and plan together and never grow its capacity.
Push still checks the planned row bound. Finish still requires the exact planned length and sums
the checked bytes of the actual capacity. General-purpose `CapacityPlan::finish` is unchanged.

This is a shared construction simplification, not a format-specific optimization. The production
branch audit covers fresh construction, Selected geometry, each Space writer, finite/index storage
and profile metadata. The writers cannot hand out their retained Vec for replacement or growth;
their bounded extension checks preserve the same capacity premise. Numeric validation, source
relations, admission, work and cancellation remain in their original owners.

## Measured result

Two rounds over 24 memory Import/Prepare/Pipeline paths produce **zero repeated gains and zero
repeated regressions**. Every output and precision oracle passes. A repeated change requires the
same direction and a difference larger than both variant IQRs in each round. This cleanup does
not explain or resolve the remaining small-model gap.

Values below are medians in microseconds, with round one / round two. The
[48-row export](2026-11-15-fixed-table-capacity.csv) includes both variants' IQRs and their own
Assimp 6.0.6 observations for every path.

| Memory path | Before R1 / R2 | After R1 / R2 | Assimp beside after R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 39.7710 / 43.9590 | 38.4790 / 38.9790 | 4.5835 / 4.2710 |
| OBJ16384 Import | 2569.4165 / 2483.6460 | 2533.1250 / 2415.3545 | 2497.1040 / 2355.5000 |
| Grid128 Import | 11446.9995 / 11397.4585 | 11383.8545 / 11479.2920 | 7724.7500 / 7732.8960 |
| GLB32 Import | 274.1460 / 319.4995 | 272.8750 / 262.1250 | 146.2085 / 147.0205 |
| STL1 Import | 68.6035 / 83.3335 | 73.2295 / 78.3335 | 14.4375 / 14.5625 |

For OBJ1 Prepare, before IQRs are 14.7600 / 10.72925 us and after IQRs are
12.4060 / 12.91675 us. The nominal reductions of 1.2920 / 4.9800 us do not exceed either
round's variability. STL1 changes direction between rounds. Neither is a measured improvement.

Both binaries use the same isolated absolute source path, Rust 1.95.0, O3/ThinLTO/one codegen
unit, System allocator and unwinding. Each cell retains twenty fresh child processes after three
excluded children. Round one runs reference then candidate; round two reverses them. No build,
test or sampler runs alongside collection. This is the affected-path comparison, not a new
complete 110-path or RSS qualification.

The ordinary binaries are 5,767,584 and 5,752,544 bytes. Named factory spans shrink from
173,364 to 161,912 bytes; these spans include alignment and are not an instruction-cost or
latency measurement. SHA-256 values:

- Reference: `ac988a8ccded42afa9231db0586490a63a5a90650f6670f1eeee57dea0d85b32`.
- Candidate: `af839675ab54a0f3eb5dcedd4ad3023a036e6907fa4df45eaec319c7a11871fa`.

## Verification and decision

The frozen candidate passes 713 Core tests/four skips and 353 Postprocess tests/two skips,
strict all-target/all-feature Core Clippy and workspace formatting. The source audit and both
measurement rounds completed before integration. Retain the smaller, accurate private writer
contract for its removal of duplicate responsibilities; claim no stable performance benefit.

Machine-local `fixed-table-capacity-*` artifacts under `target/review/format-depth-execution/`
retain source inputs, builds, raw observations and verification receipts. The private audit is
`.git/baozi-review/format-depth-execution/fixed-table-capacity-stability.md`. The last complete
two-round qualification remains [invocation-local storage](2026-11-15-invocation-local-storage.md).
Unique Scene-domain ownership is the next separate architectural unit; this result must not be
credited to it.
