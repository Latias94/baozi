# Attribute final inline owners only when backing exists

A checked final inline value with zero backing and no shared header no longer creates a
storage reservation or promotes its invocation's ledger. The factory still runs preparation,
real semantic/work admission, the checked builder, returned-capacity verification, control and
first-cause handling. Actual positive backing, all shared headers, and mutable zero-byte scratch
capabilities keep their original admission and physical lifetime rules.

This removes an artificial failure as well as unnecessary ownership. Before the change, a
zero-backing `u64` construction with the exact 384-byte administrative allowance attempted to
promote the ledger and failed with `SharedStorage: 512 > 384`. It now completes with one actual
work unit, zero physical peak and the original generation. The same test covers a retained role
that has no reservable-byte policy: absent storage needs no such permission. These former
zero-storage-only failure gates are intentionally retired, rather than recreated for compatibility.

The [plan](../plans/2026-11-16-physical-inline-attribution-plan.md) follows the
[construction observation](2026-11-16-current-import-construction-cost.md). The latter's roughly
four-microsecond empty-domain interval is inclusive diagnostic evidence, not the price of
attribution and not a predicted saving. Empty-domain inline representation was already present;
this change concerns the remaining physical token and admission, not another domain layout.

## One existing factory and the actual storage boundary

The common factory returns the value and an optional private attribution. A zero inline envelope
creates no reservation. A positive envelope still admits its full planned backing plus any real
shared header before either preparation or build callbacks. All paths check actual capacity
against that original envelope before exposing a value. A positive envelope ending with zero
actual backing releases its unused admission; positive final backing retains resize, output
classification and transfer of the original attribution.

`RetainedStorage` reuses its existing optional attribution field. Explicit reservation binding
continues to supply an attribution even at zero, because that public scratch capability can
grow and participates in invocation quiescence. `SharedRetainedStorage` always requires an
attribution: its allocation header makes its actual storage positive. There is no public
untracked constructor, second backend, validation mode, dummy reservation or proof object.

The caught-build, partial-payload destruction, sticky failure, completed work, candidate origin,
generation and final control rules remain. On rejection, the payload is destroyed before its
optional reservation. A new regression returns a real one-byte Vec against a zero envelope;
the factory rejects it, preserves the completed work and ProductGraph first cause, and exposes
no successful output. Whole-candidate origin remains independent of a payload's physical token.

## Validation

Operation's 247 tests and the all-target/all-feature workspace check pass. The final workspace
run has 2,903 passes/six skips; all 29 doctests, strict workspace Clippy, Assets 145/one skip,
Scene ten, fuzz 16 plus all binary checks, formatting and diff checks pass. A bounded independent
review finds no confirmed constructible defect. It checked the physical zero/positive paths,
callback/error ordering, actual-capacity rejection, shared headers, scratch growth, whole-origin
rejection and payload-before-refund lifetime; it ran no builds or measurements.

The initial new test fixture incorrectly requested a promoted-ledger-only test probe. Correcting
that fixture produced the real pre-change failure quoted above; the fixture panic is not claimed
as a product regression. Both failed receipts are retained. The complete qualification also
checks ten actual package archives, all 441 Rust source members, twelve independent feature
builds/executions, eight external-format tests and eight glTF conformance tests/one skip.
All 937 frozen source/manifest inputs remain exact.

## Ordinary performance

The unchanged ordinary caller is built with Rust 1.95.0, opt-level 3, ThinLTO, one codegen unit,
System allocator and unwind. Reference is the qualified static-declaration binary from
`461e20e6`, SHA-256
`4164028b113be25ab091cb2a8d225bb04a26e635100941184f5dd9196c14ae65`.
Candidate is the seven-Rust-path change over `205bcc84`, SHA-256
`759ca0feeaafa2c7a4c57639e4718617a802201e575332318126788c83a7c731`.
Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

Two reversed comparisons of 32 original memory paths have **zero repeated gains and zero
repeated regressions**. Per path/engine exclude three fresh children and retain twenty. Round
one runs reference then candidate; round two reverses the order. All original analytical and
precision validators pass. No agent, build, test or other sampler overlaps collection. A repeated
change must exceed both variants' IQRs in the same direction in both rounds.

| Paired memory path | Reference R1/R2, us | Candidate R1/R2, us | Candidate Assimp R1/R2, us |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 37.1460 / 36.6250 | 38.7710 / 39.6670 | 5.5835 / 5.6250 |
| STL1 Import | 87.0420 / 89.8330 | 79.2495 / 87.2915 | 14.5830 / 15.6875 |
| STL1 Pipeline | 126.2710 / 118.2710 | 118.0210 / 116.0625 | 41.2505 / 36.6665 |
| GLB32 Extract | 5.9165 / 5.7500 | 6.5620 / 6.8750 | 6.3125 / 6.2710 |

The [64-row paired export](2026-11-16-physical-inline-attribution-memory.csv) preserves every
median, IQR, absolute delta and decision. The lower STL medians do not establish a stable gain;
the higher OBJ Prepare and GLB Extract medians do not establish a stable regression. Retain
the change for its actual physical contract and removed artificial failure, without claiming
that it repairs the principal latency difference.

Both complete ordinary rounds cover all original 14 cases and 110 paths. All oracles pass;
47/46 paths exceed 1.2x, and five exceed 3x in each round. Four identities repeat: OBJ1 Prepare
for file/memory and STL1 memory Import/Pipeline. The fifth is STL1 Extract, memory in round one
and file in round two. These threshold crossings are distinct from the paired stability test.

| Complete memory path | Baozi R1/R2, us | Assimp R1/R2, us |
| --- | ---: | ---: |
| OBJ1 Prepare | 38.4995 / 39.1245 | 5.4165 / 5.5210 |
| STL1 Import | 90.2085 / 90.9165 | 18.5210 / 16.1040 |
| STL1 Pipeline | 119.7710 / 132.9375 | 36.9790 / 41.8125 |
| Grid128 Pipeline | 10576.8545 / 10510.2295 | 8782.3120 / 8759.8960 |
| GLB32 Import | 333.1040 / 320.0210 | 155.2500 / 153.1455 |
| GLB32 Extract | 6.9165 / 6.5625 | 6.4790 / 6.1870 |
| OBJ16384 Extract | 52.9795 / 52.5005 | 189.1250 / 186.2085 |

The [220-row complete export](2026-11-16-physical-inline-attribution-complete.csv) retains
every absolute median and IQR. The small Import/Prepare gap remains. The historical OBJ16384
Extract difference also remains unexplained; its absolute Baozi result is still faster than
the corresponding Assimp result. None of these observations identifies a Rust-versus-C++ cause.

All five unchanged same-method Darwin whole-child RSS cases pass the original 3x ceiling.
GLB32 and STL1024 still exceed the user's 1.2x aspiration. The
[five-row export](2026-11-16-physical-inline-attribution-rss.csv) includes byte medians and IQRs;
these process peaks are distinct from invocation-attributed storage.

| RSS case | Baozi median, bytes | Assimp median, bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16023552 | 26853376 | 0.597 |
| Grid128 | 25739264 | 38043648 | 0.677 |
| GLB32 | 5193728 | 3031040 | 1.714 |
| PLY F64 neighbors | 4030464 | 4472832 | 0.901 |
| STL1024 | 4112384 | 2818048 | 1.459 |

Machine-local `physical-inline-attribution-20261116-*` retain original red/green, source,
package, build, review and child measurement receipts. All 937 frozen inputs still match after
collection. The original parent goal remains active; this module does not complete its timing
acceptance or the 1.2x ambition.
