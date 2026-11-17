# Complete primary-only authoring at the existing host

STL now uses the existing host resource-completion path in both its single-
and multiple-mesh authoring routes. The host supplies the actual primary
resource and selected registered format identity; STL retains its numerical
sources, material semantics, Mesh locators and direct owner origins.

The shared completion path uses fixed one-row resource/snapshot descriptors
when no dependencies were registered. This avoids two temporary vector
backings for source-only and primary-image authoring. The separate format
migration removes STL's duplicate label constructor, fallback policy, static
FormatId reconstruction and unrelated empty-domain assembly.

The ordinary comparison establishes **zero stable gains and zero stable
regressions**. Keep this responsibility and policy consolidation without
claiming a repair for the remaining small-call performance differences.

## Actual responsibilities

`ParseContext::selected_format_id()` returns a locally owned copy of the
selected registry entry's validated FormatId. A producer can borrow it for
source declarations while synchronously submitting through the mutable
context. It does not reparse a string or expose another registry.

The existing automatic-completion predicate is unchanged: resource and
snapshot tables must both be empty, and the input must actually need session
resources through registered dependencies, resource-backed images or supplied
source identities. Empty profiles continue to produce zero profile resources
and source rows. Explicit profile tables retain their existing contract and
mixed registered/explicit tables still fail.

Inside that path, construct the primary identity with the existing metered
host policy. With no registered dependencies, keep that identity and its
allowance alive around fixed resource/snapshot arrays and the original
checked publication call. Otherwise use the existing dependency-vector path,
preserving original registration order, actual snapshots and resource IDs.
The snapshot descriptor borrows actual bytes through materialization; it does
not request another copy of the whole source into Scene.

Both STL routes use `StaticSceneBuilder` and `context.submit`. The original
Mesh source ordinals, source IDs, resource zero, LogicalMesh/Primitive origins,
facet precision/domains, implicit indices and material/color behavior remain.
There is no invented Document source, all-owner coverage, new service trait,
source remapper or second completion mechanism. OBJ already registers its
actual resources; PLY remains empty-profile; glTF's different resource/source
projection and URI policy are outside this cut.

## Observable policy change

STL now follows the host's existing label policy:

- Suitable logical labels keep their spelling and `CallerLabel`.
- Rejected, oversized or reserved `session/resource/` labels use
  `session/resource/0` and `Generated`.
- Real allocation or admission failure remains terminal and is not retried
  under a fallback spelling.

The old STL `session/stl-primary` helper and `SessionFallback` selection are
deleted. Explicit authoring callers may still supply SessionFallback rows.
The shared enum and explicit-profile behavior are unchanged.

The host meters temporary identity storage that STL previously constructed
without this admission. A reported peak or tight-budget frontier may therefore
change even though its resource/snapshot descriptors stay on the stack.
The existing exact-live-byte test calibrates the new real peak, accepts it,
and requires a one-byte-short typed Ledger failure.
All Baozi-owned contracts remain v1.

## Executed behavior

Rust 1.95.0 commands run serially in the root target; all five changed source/
test files remain byte-matched through the final build and collection.

- Import and STL all-features nextest: **565 passed** (483 Import, 82 STL).
- Strict Import/STL all-target/all-feature Clippy: pass.
- OBJ all-features nextest: **197 passed**.
- Import/STL doctests: **18 passed**.
- Assets: **145 passed, one existing skip**.
- Scene consumer: **10 passed**, including eight independent-format tests.
- Fuzz library: **16 passed**; all fuzz binary checks pass.
- Workspace formatting and diff checks: pass.

One new real source-only authoring fixture checks selected FormatId, primary
zero, stable source IDs and a literal Primitive locator, exact direct origin,
no invented Scene/Mesh origin, and ordinary/rejected/reserved labels.
The existing STL facet test covers ASCII single/multiple solids and binary,
ordinary/rejected/oversized/reserved labels, exact scalar bits, real primary
length, resource/source IDs and absence of unrelated origins. Existing omitted
solid ordinals, acquired images, explicit snapshots, generated labels,
allocation admission, cancellation and terminal-failure tests remain.

The initial compile stops at a missing FormatId import; no tests run in that
attempt. After that import is added, focused checks pass. The first Scene
all-features invocation omits its documented expected-format environment and
fails only the default two-format assertion; all eight external-format tests
already pass. Repeating with `BAOZI_EXPECT_FORMATS=gltf,obj,ply,stl` passes all
ten without a source change. Both failures remain in the local receipts.

The bounded ownership audit is read in full and its agent closes. The STL
worker's complete diff is reviewed and the worker closes before toolchain
execution. This is affected-source and consumer verification, not a new
full-workspace or actual-package rehearsal.

## Ordinary measured values

Reference is accepted runtime `9f5afef5`, normal executable
`fa0e2dee3c93f7b282574ed06333e5bf2ee8b16d7dc7f0b155030d6fb8ce9ee3`.
Candidate is
`29739ebe2736fa0e35d590c59f1a1884537c50a3312c315921a22086aaef425a`,
5,407,456 bytes. Whole-file size is not a performance estimate.
The original Rust 1.95/O3/ThinLTO/CGU1/System/unwind recipe and absolute isolated
source path remain unchanged; only the builder's own saved inputs are restored.

After all agents, builds and tests finish, collect original 32 memory paths,
reference/candidate then candidate/reference. Each engine/path retains twenty
successful fresh children after three excluded warmups. Original fields,
precision, normal policies, clocks, billion-unit work allowance and pinned
Assimp 6.0.6 F32/F64 controls remain. All four collections complete and all
analytical/precision oracles pass.

Microseconds, round one / round two:

| Original memory endpoint | Reference Baozi | Current Baozi | Assimp in current collection |
|---|---:|---:|---:|
| STL1 Import | 62.042 / 55.896 | 61.522 / 67.146 | 15.000 / 14.313 |
| OBJ1 Prepare | 31.000 / 33.021 | 31.959 / 30.396 | 4.646 / 4.729 |
| GLB32 Import | 285.729 / 247.188 | 262.146 / 277.105 | 149.084 / 144.646 |

The existing screen finds zero repeated improvements or regressions of at
least one microsecond beyond both variants' corresponding IQRs in both rounds.
STL1 Import and GLB32 Import change direction. Nominal STL1024 Import increases
are within dispersion. This is not equivalence or a principal latency finding.
The [64-row CSV](2026-11-17-primary-only-authoring.csv) retains every median,
IQR, same-collection Assimp result and separation decision.

Machine-local `primary-only-authoring-20261117-*` retains source freezes,
real checks, initial failures, normal build, exact restoration and raw
comparisons. The last complete 110-path/RSS/archive authority remains
[`b5ab4949`](2026-11-17-semantic-attributes-qualification.md).
Final current-source qualification and the parent goal remain open.
