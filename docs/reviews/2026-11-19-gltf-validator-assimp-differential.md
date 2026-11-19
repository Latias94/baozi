# glTF Validator, Assimp and Baozi differential

2026-11-19. The user asked whether Baozi's glTF checks reject inputs accepted by
the official Validator and mature loaders. This execution compares identical
source bytes, including all eight existing official sample assets. It measures
acceptance, failure classification and selected retained values, not elapsed
time, process memory, rendered equivalence or full glTF conformance.

## Executable and source identities

- Published glTF 2.0.1, source `8e798b02d254cea97659a333cfcb20875b62bdd4`.
- Official `gltf-validator@2.0.0-dev.3.10`, source
  `bcd52cc4ba5f333b2999a58f67cc05ddf28b4fb1`, archive SHA-256
  `4e03dbdc3bc0d1342afd5d2d7ae341a7e3474502ccb872b02dbbaddaee0fdec6`.
  The run verifies extracted files and uses unlimited issues, no ignored codes
  and no severity overrides. External resources are copied to `Uint8Array`
  before entering the official tool.
- Assimp 6.0.6, `a79ff6bbce54d3e01186a918dc6374ed55317426`, the existing F32
  static build, matching exported headers and its generated configuration.
  Each child directly calls `Assimp::Importer::ReadFile(path, 0)`. The runtime
  version is also observed. The reference checkout's newer HEAD is not used.
- Baozi baseline `7ae77d91cb01f30e6aae5cac0238cb29beb5bf77`, public
  `Importer::read_bytes` for embedded cases and `read_asset` with the complete
  immutable namespace for official multi-file samples. Rust 1.95, the shared
  target and dependencies already fixed by the root lockfile are used.

All 22 official resource members match the repository's existing `SHA256SUMS`;
no upstream asset is rewritten. Each loader executes in an independent child
with a ten-second timeout. Complete stdout, stderr, exit status, source/resource
hashes and executable hashes are retained in the machine-local directory
`target/review/format-depth-execution/gltf-validator-differential-20261119/`.
The finite harness and official tool are diagnostic artifacts, not production
dependencies or another validation framework.

## Baseline observations

The 31 inputs contain **26 with zero Validator errors** and **five invalid
controls**. Warnings, infos and hints remain visible. On the zero-error inputs,
the baseline accepts **19/26**. After the corrections below, Baozi accepts
**22/26**, and still rejects all five invalid controls. Two further failures
change from invalid document to an explicit capability limitation. All 19
previous successful observations remain unchanged. Assimp's complete observations
and executable identity remain unchanged across both runs. The
[31-case table](2026-11-19-gltf-validator-assimp-cases.csv) retains source hashes,
Validator error/warning counts and each loader's before/after outcome. A
zero-error Validator result alone does not establish a loader's supported
representation or usable texture content.

The eight unchanged official samples all have zero Validator errors. Seven
import in baseline Baozi; SimpleSkin reaches the existing strict authored
quaternion policy. RiggedSimple and CesiumMan each retain a Validator warning
about a skinned mesh node placement. SimpleSkin has no warnings and one
buffer-view target hint.

| Case | Validator | Baseline Baozi | Pinned Assimp |
| --- | --- | --- | --- |
| Packed UBYTE VEC4 and USHORT VEC4 joints, each with/without stride | No errors | Accept | Four children exit by signal 11 |
| Packed USHORT VEC2 UVs, with/without stride | No errors | Accept | Accept |
| Extra inverse-bind matrices | No errors | Accept joint-associated prefix | Accept |
| `alphaCutoff=1.5` | No errors | Retain 1.5 | Retain 1.5 |
| Signed orthographic magnification | One warning, no errors | Preserve reflected image axis | Accept |
| Unused texture with omitted `source` | No errors | Invalid document | Accept |
| Selected texture with omitted image provider | No errors | Invalid document | Accept, zero material image-file bindings |
| Perspective planes 1 / 1.00000001 | No errors | Invalid document | Accept, observed planes `[1,1]` |
| Perspective `yfov=3.25` | One warning, no errors | Unsupported projection | Accept |
| FLOAT normal/tangent length approximately 1.0002 | No errors | Invalid accessor | Accept |
| SimpleSkin | No errors | Strict quaternion-policy rejection | Accept |
| Implicit-zero POSITION | No errors | Accept | Reject |
| Packed UBYTE VEC2 UVs without required alignment | One error | Reject | Accept |
| Too few inverse-bind matrices | One error | Reject | Reject |
| Negative alpha cutoff | One error | Reject | Retain negative cutoff |
| Present out-of-range image reference in an unused texture | One error | Reject | Accept |
| FLOAT normal length approximately 0.9 | Three errors | Reject | Accept |

A second, minimal Assimp executable brackets only `ReadFile` with stderr
markers. The same four optional-inverse-bind cases crash before its return;
the ordinary control and explicit-matrix control succeed. This distinguishes
loader execution from observation code. At the fixed source,
`glTF2Importer.cpp:1341` unconditionally dereferences
`node.skin->inverseBindMatrices`. The published specification makes that member
optional. These are observations of this exact build/input set, not a claim
about every Assimp release.

## Responsibility corrections

1. **Optional image source.** The private schema retains `Option<Index>`.
   Whole-document reference validation checks present indices. An unused
   source-less texture stays omitted; a selected texture with no supported image
   supplier returns `UnsupportedFeature` / `texture-source` before dependency
   IO. It does not fabricate image bytes or silently remove a material binding.
2. **Source versus destination precision.** Camera declarations retain F64
   until their source constraints run. The existing Core F32 projection
   constructor then owns representability. Positive underflow and collapsed
   near/far planes report `UnsupportedFeature` / `camera-projection`. Negative
   source values that would round to negative zero remain invalid documents.
3. **Clip-local source identity.** Core checks channel source order within each
   clip, keeping global retained ranges and metadata owners. The adapter retains
   the original local channel index, including gaps. Two clips with local source
   index one have distinct owners and `(clip, channel)` origins. The old adapter
   manufactured global labels two and four for that regression.
4. **Direction compatibility.** The first change replaces Baozi's separate
   squared-length envelope `1e-4` for FLOAT base NORMAL/TANGENT XYZ, but mistakenly
   uses the Validator's Vec4 length threshold `0.00769` and a squared-interval
   comparison. A subsequent official `1.007` direction negative exposes the
   wrong threshold. The [authored/effective follow-up](2026-11-19-authored-effective-rotation.md)
   corrects it to the actual Vec3 threshold `0.00674` and the executable's
   square-root comparison. Source bits, finite checks, exact tangent handedness,
   sparse replacement, morph displacement semantics and existing work/cancellation
   boundaries remain intact. These are adapter-owned rules. The original 31-case
   receipts do not cover the erroneous interval and remain historical.

Published glTF 2.0.1 and the official executable also establish that complete
four-byte-aligned packed short elements need no redundant explicit stride.
The preceding repair commit already corrects that check. Shared vertex views
still require a stride. Current unreleased specification-source wording is not
silently substituted for the published specification.

## Remaining architectural boundary

Four zero-error inputs remain rejected: a field of view outside Core's
perspective domain, planes that collapse in F32, a selected texture without a
supported image provider, and SimpleSkin's quaternion-policy case. The first
three return typed capability failures. The changes do not implement those
missing representations, discard selected data or claim complete Validator
acceptance.

The SimpleSkin rejection is reproducible, not an invalid-source verdict. Core
currently uses one narrow predicate for authored quaternion admission, expands
raw static TRS components into matrices, and separately normalizes temporary
animation samples in Assets. An importer-only epsilon exception would leave
Core construction/conversion and static/effective rotation inconsistent.

The bounded source audit identifies a complete follow-up: preserve authored
component storage and snapshots, give authored admission an explicit compatible
length envelope, and normalize temporary effective rotations consistently in
Core static derivation and detached evaluation. CUBICSPLINE derivatives and
input samples remain raw until evaluation of the curve. All actual conversion
and authoring consumers must participate. No persistent normalized copy,
per-key policy tag or proof layer is needed. The old
[quaternion adjudication](../research/2026-11-02-quaternion-compatibility.md)
remains historical until that complete contract is implemented and executed.

## Verification and experiment limits

Seven focused regressions execute before the fixes: six fail for the intended
causes and the existing explicit-invalid-reference control passes. The first
broader post-fix run passes 1,345/1,346; its only failure is an older assertion
that an unused empty texture is invalid. That negative now authors a present
out-of-range source, and dedicated positive/negative tests cover the distinction.
The later Core/glTF run passes **1,346 / four skips**; Assets passes
**156 / one skip**. Both strict all-target/all-feature Clippy runs pass. The
excluded direct glTF conformance consumer passes **8 / one skip**. Formatting
passes; the serial runner checks the same 1,079 input hashes between steps.
The final observer build rechecks that freeze and reruns all 31 identical inputs.
These observations do not replace the parent plan's current-source package,
full timing/RSS and whole-product acceptance work.

A bounded independent static review reports no P1/P2 findings. Its suggested
typed-subject assertions are added for both new capability failures.

Machine-local raw evidence includes `regressions-red.json`,
`green-verification.json` (including its one stale-negative failure),
`final-verification.json`, `candidate-final-source-freeze.json`,
`observer-build.json`, `observer-after-build.json`, `loaders-before.json`,
`loaders-after.json`, `comparison-summary.json`, and
`assimp-read-only-receipt.json`. The final result is an executed difference,
not a source-only inference or a new performance claim.

Two setup corrections remain recorded: the first six skin fixtures lacked a
common joint root and were fixed before loader comparison; the first extra
official-resource invocation passed pooled Node Buffers directly and produced
false binary errors. Copying to `Uint8Array` restores the independently known
results. Failed reports are retained. Neither setup attempt classifies source
legality or qualifies a loader.

## Primary references

- [Published glTF specification](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html):
  accessor alignment, optional texture source, cameras and skin declarations.
- [Pinned Validator source](https://github.com/KhronosGroup/glTF-Validator/tree/bcd52cc4ba5f333b2999a58f67cc05ddf28b4fb1):
  `errors.dart` thresholds and complete accessor-element alignment.
- [Pinned Assimp glTF importer](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Importer.cpp):
  actual typed imports and the optional-inverse-bind dereference.
