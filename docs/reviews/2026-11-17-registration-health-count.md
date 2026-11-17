# Registration health retains its actual poison state

Each format callback previously acquired a private active-invocation permit.
The same word stored a permanent poison bit and an active count. A permit
cloned the health Arc, incremented that count at admission and decremented it
on Drop. The count had no waiter, configured quota, resource-accounting or
observation consumer; its sole read was an artificial machine-word overflow
refusal. The actual needed state is the shared permanent poison flag.

The one-file change in `baozi-import/src/registry.rs` replaces that word with
an `AtomicBool`. Admission retains a real
`compare_exchange(false, false, AcqRel, Acquire)` linearization point;
poisoning retains an AcqRel RMW and post-callback checks retain Acquire.
Remove the counter, its masks/overflow branch, the permit, its destructor and
the per-callback Arc clone. The existing PreparedInvocation and frozen/pending
registration owners keep the original shared flag alive.

Parser/detector/default/override callbacks retain their existing panic capture,
bounded payload handling, first-error and importer-boundary ordering. In-flight
success still observes poison; an original ScopeAbort remains ahead of a later
poison fault. Reentrant/concurrent callback capability stays available.
`invoke_extension` needs only a synchronous health borrow, so its private
parameter becomes `&RegistrationHealth`.

This is a shared registration simplification for built-in and independent
formats. It adds no version, compatibility adapter, alternate callback backend,
new allocation or publication fact. All prerelease contracts remain v1.
The only deliberate lost refusal is at
`2^(usize::BITS - 1) - 1` simultaneous private permits, not an actual configured
resource limit. No principal performance repair is inferred from deleting it.

## Existing boundary validation

The current all-features Import nextest run passes **477 tests**, including
poison linearization, in-flight abort precedence, default compilation poisoning,
parser boundaries and concurrent reentrancy. Strict all-target/all-feature
Import Clippy and workspace format/diff checks pass. All 944 frozen verification
inputs remain unchanged throughout the run. No assertion or test is removed.

A bounded independent concurrency review reads the exact diff and actual
caller closure, including payload disposal and health lifetime. It finds zero
additional defects within that scope; its full 84-line report is read before
the agent is closed. This is not a whole-repository correctness certification.
The prior full workspace, archive and complete-110 authority remains
[`5a153ec6`](2026-11-17-terminal-ownership.md); it is not relabelled as this
new source.

## Ordinary measurement

The normal candidate builds from the original absolute isolation path with
Rust1.95, O3, ThinLTO, one codegen unit, System and unwind. SHA-256 is
`0fb30c2e300098e224cc4616aaf1b1992034e10a30799b760fed9236d6073d74`,
5,391,376 bytes. All 1,011 original isolation inputs are restored and current
production inputs are unchanged. Reference is the saved current normal
`9ba20096`, not either private clock diagnostic.

Both reversed original32 memory comparisons pass every original analytical,
source-width, precision and model oracle. They retain **zero qualifying gains
and zero qualifying regressions** under the existing same-direction,
one-microsecond and both-IQR screen. This is not equivalence. The
[64-row export](2026-11-17-registration-health-count-paired.csv) records all
absolute medians, dispersion and same-round Assimp controls.

Microseconds, round one / round two:

| Original memory endpoint | Previous Baozi | Current Baozi | Same-round Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 34.0000 / 31.4790 | 35.7085 / 32.5420 | 5.2295 / 4.9790 |
| STL1 Import | 60.8125 / 59.4380 | 62.1245 / 63.1455 | 14.7500 / 15.6660 |
| GLB1 Import | 200.2915 / 210.8960 | 177.8540 / 171.9170 | 129.6875 / 126.4585 |
| GLB32 Import | 276.8125 / 281.9375 | 288.0625 / 281.1250 | 157.2705 / 160.6040 |
| Grid128 Pipeline | 10,177.8335 / 10,126.2710 | 10,185.1660 / 10,213.2915 | 8,570.0835 / 8,552.0625 |

The nominal GLB1 decreases and STL1/OBJ1 increases remain within the recorded
dispersion. Do not classify this counter deletion as the principal remaining
performance repair. Keep it for removing a complete unused accounting/token
path while preserving the actual shared health contract.

The next real-primary-binding architecture checkpoint supplies a new complete
workspace/archive/110/RSS campaign. The previous full authority remains attached
to `5a153ec6`; these 32-path measurements do not replace it.
Machine-local `registration-health-count-20261117-*` retains exact inputs,
verification/build/restoration and subsequent measurement receipts. The bounded
review is
`.git/baozi-review/format-depth-execution/registration-health-count-review-20261117.md`.
The parent goal remains active and unmet.
