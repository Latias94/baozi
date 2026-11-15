# Retire stable-policy singleton completion after a neutral comparison

The proposed action-policy restriction and simplified completion are **not retained**. Two
reversed rounds over 24 memory Import/Prepare/Pipeline paths produce zero repeated gains and
zero repeated regressions. A smaller executable alone does not justify adding a host-dependent
completion precondition or removing an interface capability as a performance repair. The
remaining small-model difference is still unexplained by this treatment.

## Actual treatment and result

The candidate prohibits tightening joint work/storage policy between an ordinary action's Begin
and Complete. Only two repository fault-injection tests require that interleaving; actual Core
edits narrow their work allowance before materialization. With policy stable during the action,
ordinary and Copy callbacks transfer one admitted pending unit to consumed using the existing
factory arithmetic, rather than the generic multidimensional completion projection. Generic
Ledger/StoreInvocation policy and completion paths remain unchanged.

The five-file candidate keeps Begin admission, attempted failure increments, literal consumed
prefix, control debt, frame closure, cancellation, panic and terminal ownership. It is different
from the retired arity-only experiment, but still requires evidence of benefit. The original
interface, completion calls and tests have now been restored exactly; no alternate completion
path, policy cache or compatibility branch remains.

Values are medians in microseconds, round one / round two. Assimp columns belong to each
variant's own observation. The [48-row export](2026-11-15-action-policy-boundaries.csv) contains
all paired values, IQRs and ratios.

| Memory endpoint | Baseline | Candidate | Baseline Assimp | Candidate Assimp |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare | 43.3125 / 39.9170 | 41.2500 / 39.8125 | 5.6875 / 5.5420 | 5.5625 / 5.5205 |
| STL1 Import | 86.5625 / 75.2085 | 83.1875 / 82.8330 | 16.8335 / 15.0420 | 15.9790 / 15.6460 |
| Repeated16384 Prepare | 587.1460 / 580.2085 | 590.9165 / 590.9370 | 548.1040 / 534.8960 | 545.3960 / 541.8960 |
| Grid128 Import | 10,459.3960 / 10,358.7085 | 10,628.3335 / 10,627.5210 | 7,813.2920 / 7,820.0835 | 7,818.8960 / 7,850.4375 |

OBJ1 Prepare reductions are 2.0625 / 0.1045 us, below baseline IQRs 13.2395 / 12.8755 us and
candidate IQRs 9.7600 / 10.89475 us. STL1 Import changes direction between rounds. Grid's nominal
increases are also below both IQRs. A repeated change requires the same sign beyond both
variants' IQRs in both rounds; none of the 24 paths meets it.

The baseline is the frozen current `b9c929b` runtime at the same absolute isolated source path:
SHA-256 `69f8a528920c60a7987d7c93495259fc736ef602f7de43a9c2aa0c644ff84244`,
5,698,480 bytes. Candidate SHA-256 is
`fe43918cca495215c13be2f2697710ad7eaf00124492b801e87e876d11a73af4`, 5,682,032 bytes.
Both use Rust 1.95.0, O3/ThinLTO/CGU1/System/unwind. Each cell retains twenty fresh children after
three excluded children. Round one runs baseline then candidate; round two reverses order.
All analytical and precision checks pass. All three agents are closed before timing, and no
build, test or other sampler overlaps collection.

## Behavior qualification and removal

Candidate qualification passes Operation/Postprocess 595 tests/two skips, a subsequent real
pending-action storage-rejection regression, workspace 2,881/six skips, 29 doctests, Assets
145/one skip, Scene nine and fuzz-library sixteen. Workspace all-target/all-feature check,
strict Clippy and formatting pass. The bounded independent review finds zero substantive defects,
including storage/control failure during a pending action and unwind cleanup. These qualify
the experimental source; they do not establish a performance win.

After measurement, main verifies the five source hashes against the frozen candidate inputs,
saves the exact patch, checks its reversal and restores only the five owned Rust diffs plus the
related ADR hunk. Each restored path matches its baseline blob byte-for-byte. The candidate,
original baseline binary, source hashes, raw children, independent review and qualification
receipts remain under `target/review/format-depth-execution/` with the unique prefix
`bounded-action-policy-20261115`. No historical artifact is overwritten.

This is not a new complete 110-path, RSS or archive campaign. The production source remains
`b9c929b`; the [sole-invocation report](2026-11-15-sole-invocation-owner.md) remains the last
complete runtime/package qualification and predates the separately qualified Node-domain cleanup.

## What the new source reviews add

The requested STL and Prepare reviews compare current production paths with local Assimp 6.0.6.
They do not establish a new major elapsed cause.

- Binary STL already borrows 50-byte records and reads bounded chunks directly into final finite
  storage. Its old complete decoded arrays are gone. Assimp likewise fills final arrays, but
  expands each Face Normal three times and stores explicit face indices; those representations
  are not Baozi's required output.
- A concrete shared redundancy remains: the final material writer calls `MaterialFactors::validate`
  after private leaf constructors have already enforced those numerical invariants. The current
  release executable has two direct calls to that validator, including the fresh writer. This
  establishes executable work, not its dynamic cost or a 65-us explanation. Keep real cross-field,
  name and reference closure while assessing this separate cut.
- Prepare still rediscovers some attributes and materializes a borrowed replacement Vec from
  existing prepared owners. These are static simplification notes. Final descriptor ranges,
  remaps and failure-preserving destination construction have real consumers; the reviews do
  not justify deleting them wholesale or commissioning another large rewrite from their presence.

The lesson is to remove an unsupported explanation along with its unsuccessful implementation.
The demonstrated OBJ optional-channel representation gain remains valid; this neutral shared
kernel treatment does not extend that claim to accounting in general.
