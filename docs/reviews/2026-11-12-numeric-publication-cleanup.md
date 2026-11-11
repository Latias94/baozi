# Remove numerical publication state without a producer

This is the final bounded numerical cleanup after direct Scene edits, `f2ea14b`, under S5 of the
[ordinary Scene plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md).
Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Implementation, integrated verification and the affected ordinary comparison are complete. No
repeatable runtime gain is established; absolute performance acceptance remains open.

## Delete the remaining representation

After the general and finite publication backends were removed, four dimension fields had no
production writer capable of making them nonzero: pending publication, committed output,
canonical committed output and published outcome evidence. Only two private fixtures injected
nonzero values. Public getters, policy parameters and snapshot copies did not make those values
useful runtime state.

Remove those fields from joined/storage rows and immutable snapshots, their two policy axes,
publication-only counter classes/error/checks, and their Import projections. The policy API now
states its actual obligations:

```rust
DimensionPolicy::counter(attempted_limit, consumed_limit)
DimensionPolicy::reservable_bytes(attempted_limit, consumed_limit, live_byte_limit)
```

Every constructor migration removes exactly the former third, committed-limit argument. The
remaining work and live parameters keep their values. Import's duplicated committed-counter/byte
builders merge into the actual work/storage builders. No zero getter, ignored argument or
compatibility backend survives.

The private `WorkGrant` marker also has only one remaining value. Remove its layout field,
arguments and invariant comparisons. Actual ordinary/sealed/closed work modes and Producer/Internal
lanes still govern admission, completion and outstanding ownership.

The actual Import Scene publication result remains 0/1; postprocess retains accepted Scene and
concrete evidence-member counts. The scale probe now prints `committed_scene_publications` from
that result instead of a canonical-byte commitment column that was always zero. Physical
account/allocation/lease ownership, weak rollback, actual work/pending consumption, storage
current/peak bytes, phase identity, quiescence, terminal control and original causes remain.

Tests retire the injected pending-publication case and zero-column assertions. They continue
checking actual source identity, original work prefixes, cancellation, generation effects, real
Scene count, temporary-live cleanup, physical lifetime and actual evidence capacity boundaries.
Payload size changes may alter those real capacity observations; they do not justify disabling
limits or substituting output bytes for storage lifetime.

## Verification and measurement

The first affected run executes 1,143 tests: 1,142 pass, one fails and two retain their manual skip.
The sole failure is the postprocess caller's hardcoded 104-byte first policy row: its actual original
`Dimensions` admission now requests 56 bytes against the same zero limit. The full error/source
pointer-identity chain remains correct. Remove that internal-layout literal from the caller test;
keep its exact typed purpose, zero bound, positive actual request, original source identity, work
prefix, input invariance and zero-publication assertions. The lower-level exact/one-short evidence
capacity tests pass unchanged and continue deriving their observations from actual storage sizes.

The corrected integrated source passes:

- 2,989 workspace tests, with six existing manual skips; run
  `6c0e327a-4b75-4c64-b2fc-c2b9b4f21e61`. The one retired test is the private nonzero pending injection.
- All 52 doctests, strict workspace all-target Clippy and format checks.
- Assets' 142 tests/one skip and Scene's nine tests, including the independent format. Both
  consumers pass strict all-target Clippy; all 16 fuzz library regressions and every fuzz binary
  compile, with the fuzz format check passing.
- Ten real archives through exact offline directory-source resolution, supported feature builds
  and execution, and eight independent-format/owned-output tests from extracted products.
- All 10 F32 and seven F64 pinned Assimp CTests.

The machine-local command receipt is
`target/review/format-depth-execution/numeric-rows-final-verification-1.json`. A bounded source
review reports zero additional confirmed defects; its local receipt is
`.git/baozi-review/format-depth-execution/numeric-rows-source-review.md`. It covers actual work,
mixed-policy tightening, label order, sealing/lanes, snapshot capacity, weak release and constructor
migration, rather than rechecking the seven Scene algorithms. Both review and runtime preserve the
caller error's source identity after removing its obsolete layout literal.

All 889 current source/consumer inputs are frozen for the ordinary build. The preceding direct-edit
measurement does not qualify this changed numerical schema. The parent goal remains active,
including the final two complete 110-path comparisons and same-method whole-process RSS acceptance.

## Ordinary comparison

The candidate is `numeric-rows-baozi-probe`, SHA-256
`cb9fb38395f0a34c1dc05381329df04f167991f9e59dd1698d13bfc512acf10e`. Its reference is the direct-edit
binary `67df18db518da7a9795813ac7f361de93ac73a8642833f66e9014be62884f671`. Both use Rust 1.95.0,
O3/ThinLTO/one codegen unit/System/unwind and the same absolute isolated build-source path. The
1,575 candidate input hashes are verified around the build; the main source is never restored.

Two rounds use reference → candidate and candidate → reference, all 55 existing memory endpoints,
20 retained fresh children after three excluded warmups, original clocks/outputs/flags and the same
1,000,000,000 work ceiling. All semantic/precision checks and child statuses pass against the pinned
F32/F64 controls. Build/test/sampling activities remain serial. A repeated change requires matching
direction in both rounds and an absolute median delta above both Baozi IQRs in each round.

There are **zero repeated gains and zero repeated regressions**. Candidate breaches are **20/55 and
19/55**; simultaneous reference breaches are 18/55 and 20/55. The GLB8 preparation and STL1024
pipeline threshold crossings have time deltas below both IQRs; they do not establish a new stable
time regression or an absolute target win. The [55-row CSV](2026-11-12-numeric-publication-memory-lanes.csv)
retains every median, IQR and comparator ratio.

Linked Mach-O instructions decrease from 4,322,492 to 4,320,872 bytes (1,620 bytes). This is a static
size observation. The row-size decrease and successful actual-capacity tests do not substitute for
whole-process memory measurement. No new full110/RSS result is claimed. Retain this cleanup for
removing the orphaned state and public API rather than claiming a speedup.

The subsequent diagnostic-residue unit will retire the still-always-`None` numerical completed-phase
placeholder and narrow account quarantine errors to their original first evidence. It preserves
actual session completion and explicit account snapshots. Its implementation and measurements are
separate from this source.
