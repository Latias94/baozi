# Authored components and effective rotations

The [glTF differential](2026-11-19-gltf-validator-assimp-differential.md) reproduces
SimpleSkin's rejection despite zero official Validator errors. The cause is
deeper than the adapter: Core's old global squared-length tolerance governs
authored admission, while static TRS expands raw quaternion components and
detached animation sampling normalizes temporary effective rotations. A source
tuple can therefore produce different effective arithmetic depending on whether
it is read statically or sampled from a channel.

The [implementation plan](../plans/2026-11-19-authored-effective-rotation-plan.md)
changes these responsibilities together. It also removes an unnecessary global
restriction: once effective rotation is normalized, every finite nonzero authored
quaternion has a defined orientation. A format's unit-length requirement belongs
to that adapter. The original source and its scalar bits remain authoritative.

## Final responsibilities

| Owner | Behavior |
| --- | --- |
| Core authored rotation | Finite nonzero F32 XYZW, including subnormal and large magnitudes. Raw reads, signs, signed zeros and snapshot bits are preserved. No global length epsilon remains. |
| Core rotation arithmetic | `normalize_rotation_f64` scales by the largest magnitude before taking the norm. Any finite nonzero temporary tuple is admitted, including tiny compensated cubic results. Zero/nonfinite input returns `None`. |
| Static TRS and base pose | Use that temporary unit rotation for `T * R * S`; roots and descendants share the kernel. Authored Matrix remains its exact separate representation. |
| glTF source | Retain the pinned Validator's `0.00769` absolute length envelope. Static JSON checks each component in source `[-1,1]` before narrowing, then checks length on the materialized F32 tuple. Binary animation checks the decoded F32 tuple. |
| Coordinate conversion | Transport raw values and derivatives by the existing signed-axis rule, then apply the actual Core finite/nonzero invariant to values. No source normalization or hemisphere rewrite. |
| Assets default/STEP/LINEAR | Default TRS and temporary sampled rotations share the normalizer. LINEAR keeps normalized endpoints, shortest-path SLERP and normalized result. |
| Assets CUBICSPLINE | Keep raw key values, raw derivatives, actual interval scaling and compensated accumulation; normalize only the temporary result. Exact zero retains its typed failure. |

The unpublished v1 removes `Quat::is_unit`, its global tolerance and the old
non-unit error variants. The real failures are named `ZeroLengthRotation` and
`ZeroLengthQuaternion`, with `animation.zero-length-quaternion` at the public
Scene error. There is no compatibility alias, per-key policy field, second
quaternion store or new proof/validation framework.

`Mat4::from_trs` remains an unchecked math helper: zero/nonfinite quaternion
input yields nonfinite rotation arithmetic rather than a panic or identity
fallback. Validated transforms cannot supply that input. World composition,
numeric range, physical ownership, control and first-cause checks remain at
their existing owners.

## Mature reference and numeric policy

The fixed Assimp 6.0.6 source reads raw glTF quaternion values and uses raw
`GetMatrix` arithmetic. Its generic interpolation utility also does not
automatically normalize. Acceptance by that loader does not establish a unit
effective matrix or a full cubic evaluation oracle. Baozi follows its useful
source-preserving responsibility while defining effective rotation consistently
for static and animated consumers.

The official Validator's executable provides a narrower implementation detail
than the phrase "source precision": static JSON component ranges are checked as
JSON numbers, then its norm operates on a `Float32Array`. The added input
`[0,0,0.5,0.874893786]` passes that actual program. Checking its norm before F32
materialization would add another overrestriction. Camera near/far ordering
keeps its distinct source-domain obligation from the earlier fix.

The FLOAT NORMAL/TANGENT check now uses the Validator's actual square-root
length comparison. The preceding squared-interval implementation is equivalent
over real numbers but can disagree at floating-point boundaries; no performance
claim justifies keeping a stronger comparison. Source values remain unchanged.

## Public workflow and observations to verify

Two source workers own Core and Assets separately; main owns glTF, the facade,
contract documents and serial verification. Source-only handoffs are not test
results. All tools reuse the root target with Rust1.95.

The unchanged five-file SimpleSkin workflow checks every retained rotation
component, joint, influence and inverse-bind matrix against original bytes,
copies through public readers, destroys the import owners and evaluates the
detached asset. Actual draw/source-corner correspondence identifies test vertices.
At t=1, source vertices9 and4 must reach `(-1,1.5,0)` and `(-0.25,0.75,0)`;
the t=.25/.5 analytic formulas use decoded source components rather than a
rounded ideal angle or production SLERP. A converted Preserve/PositionOnly lane
checks the same geometry after reflected-centimeter transport.

SimpleSkin has no source normals. The default implicit-flat-on-skin restriction
remains separately typed; this cut does not implement skinned normal generation.
Source-preserving manifest loops explicitly select Preserve and check source
normal presence. The old manifest rejection loop is replaced with an actual
near-boundary format negative and adjacent positive, avoiding a vacuous loop.

The first full verification attempt stops in compilation of a new borrowed test
array (`E0716`); no tests execute. Main gives that array an explicit local
lifetime and retains the failed receipt. The second full workspace execution
passes **3,057 / six skips** across 169 binaries, run
`e0afad3c-0af4-4944-8edd-280a238188e5`. Assets passes **159 / one skip** across 24
binaries, including the unchanged SimpleSkin import/drop/evaluate/converted
workflow and its separate default-normal-policy failure. The runner verifies
the same 1,080 input hashes around the commands. These are behavior observations,
not latency, RSS or package qualification.

Bounded Core and glTF/Assets reviews find no rotation-behavior P1/P2 issue. The
latter identifies an outdated expectation-manifest digest. After the test runner
finishes, main updates only the fixture README and expectations entries and
checks all 63 existing inventory members. Upstream entries and bytes remain
unchanged. The original review receipt is retained alongside a separate closure.
The broad quality runner then passes all ten steps: **32 doctests**, strict
workspace/Assets Clippy, Renderer **40 / 26 explicit-GPU skips**, Scene **10**,
direct glTF consumer **8 / one skip**, fuzz library **16**, all fuzz-bin
compilation and formatting. The repeated executable differential has its own
receipt. These checks precede the two-file Vec3-envelope correction below;
targeted final-source checks qualify that correction separately.

A later, discriminating negative exposes a mistake in the earlier direction
change: the pinned Validator uses `0.00674` for three-dimensional NORMAL and
TANGENT XYZ, whereas `0.00769` belongs to four-component quaternions. Inputs
with actual F32 direction length `1.0069999694824219` produce three official
errors each but are accepted by the initial Baozi direction envelope. The raw
red receipt is `vec3-envelope-red.json`. After the frozen quality runner
finishes, the format-only constant and independently bracketed adjacent-F32
tests are corrected. Final-source glTF nextest passes **566/566**, strict
all-target/all-feature glTF Clippy passes, Assets passes **159 / one skip**,
and workspace formatting passes. All 1,080 frozen inputs remain unchanged.
The first correction attempt stops at a disk-full linker error, and the next
finds a missing cached code-generation object. Neither executes tests. After
cleaning rebuildable historical package outputs and the affected glTF package,
the final retry passes. Both failed receipts remain beside the successful one;
original archives, source snapshots and measurements are preserved.
The existing 31/36-input receipts remain historical; their finite negative sets
did not cover this interval. Those older receipts do not qualify the correction.

The final [38-input differential](2026-11-19-authored-effective-rotation-cases.csv)
adds five static-rotation source controls and two discriminating direction
negatives to the preceding 31-input set. Of 29
zero-Validator-error inputs, acceptance rises from **22 to 26** for this rotation
cut. All **nine invalid controls are rejected**, including both previously
accepted `1.007` directions. The preceding 36-input observation remains a
historical checkpoint with seven invalid controls. Every one of the **eight
unchanged official samples imports**, including SimpleSkin. The four newly
accepted cases are SimpleSkin, the static near-unit witness and two literals
whose source/materialized precision distinction is observed in the official
Validator. All preceding successful raw-position/count observations are unchanged;
this does not claim unchanged effective static matrices, whose corrected
interpretation is verified separately by geometry tests.

Only three zero-error inputs remain rejected, all typed `UnsupportedFeature`:
the camera field of view outside the supported projection domain, distinct
planes collapsing in F32, and a selected texture without a supported image
provider. Those limitations remain visible. Assimp's executable and all of its
observations remain unchanged between the controls. No full-conformance or
runtime-speed claim follows from this finite comparison.

The final observer is built against the same source freeze and saved separately
from the earlier observer. The original `1a5d7b71` observer and pinned Assimp
execute the same 38 hashed inputs. Their raw outputs and the final observer's
outputs are retained in `loaders-rotation-v13-before.json` and
`loaders-rotation-v13-final.json` under the machine-local differential evidence.
The final summary is `authored-effective-rotation-20261119/final-differential-summary.json`.
The CSV records the observed format error codes as well as acceptance.
