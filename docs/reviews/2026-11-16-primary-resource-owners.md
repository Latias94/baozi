# Keep exact resource keys with their existing owners

Remove graph-owned copies of exact dependency identities and the duplicate successful
evidence source path. Primary comparisons borrow the active session's original authority/path;
dependency comparisons use the acquisition cache's exact Available identity and existing node
binding. Successful `source()` borrows its own primary observation. This consolidates actual
ownership without removing resource observations, authorization, source provenance or cache duties.

The two reversed ordinary 32-path comparisons record one qualifying gain and one qualifying
regression. The source treatment is retained for the complete ownership deletion. It is not
presented as a principal latency repair; the GLB32 Extract median increase remains explicitly
unattributed after a bounded native follow-up.

## Source responsibilities

Previously every graph node owned `DependencyIdentity` and a separate retained path reservation,
in addition to its public observation. The primary session already owns the exact primary pair;
the acquisition cache already owns every dependency key. The graph's only exact-key reads were
primary lookup and existing-target completion. Delete `GraphNode.exact_identity`,
`_exact_path_storage`, `clone_graph_path` and the private/retained clone-mode switch. Public
safe identity copying and its actual storage admission remain.

Both target preparation and completion receive the fixed primary session pair, including for
nested requests. Origin-qualified authorization still uses each dependency's declaring origin.
Completion still checks cached exact identity and immutable slice pointer/length. Existing
dependency targets require the original `cache_to_node` binding and declared byte length;
primary targets compare the actual authority and path. Available cache records cannot be
reclaimed or overwritten; only Resolving entries can return to the free list. Stale relation,
depth/cycle planning, cancellation and atomic linking remain in their original order. The
no-longer-used authority argument to `bind_primary` is removed together with its callers.

The successful evidence's separate `AssetPath` and successful report-parts transport are
deleted. `ImportReport::source()` and `ImportEvidence::source()` return the primary identity
owned by that same evidence's `ImportResources`; they are no longer `const fn`. There is no
compatibility field. Active parsing and every failure retain the original session source,
including terminal rejection after staged success. Only actual final success drops that
session path. SceneProfile stays independently owned, as do redirected acquired identities
and normalized requested references with their distinct meanings.

This differs from the earlier resource-observation cut: sealing already moved its payloads.
The new change removes extra exact-key owners and an alias inside one successful evidence
owner. No replay proof, lazy activation, shared Scene/report arena, identity registry, token
or cache mode is introduced.

## Verification

Rust 1.95 all-features Import initially passes all 469 tests and strict Clippy. After deleting
the unused bind argument, strict Clippy correctly finds five now-unused authority locals in
fixtures. Remove those locals rather than adding underscore variables or lint exceptions.
Final source passes 2,884 workspace tests with six existing skips, 29 doctests, strict
all-target/all-features workspace Clippy, Assets 145/one skip, Scene ten including the external
format, fuzz-library sixteen, all fuzz binaries, fmt and diff checks.

Existing accounting tests now assert only real public identity backing and exact remaining
capacity. Existing cache, authority, depth, stale-revision and snapshot tests retain their
behavioral checks. Expanded private mismatch cases additionally check wrong node binding and
declared length; those are defensive branch tests, not reproductions through public APIs.
The existing recovery test now drops Scene before reading the detached successful source;
its terminal-observer cancellation counterpart retains the original failure source.

A bounded independent source review finds no confirmed defect in nested origins, exact
authority comparisons, cache-slot reuse, commit order or source lifetime. This static review
is distinct from the executable results. No Core, Operation, format or consumer implementation
changes in this unit.

## Ordinary results

Reference runtime is fully qualified `66e680f3`, saved normal executable `aaa88eff…`.
Candidate normal executable is SHA-256
`5b9ebbfc23f5daa837930da624f60b03beeab72d3dcfe16f69c68356b34da59a`, 5,590,768 bytes.
Use the same Rust 1.95 release profile, consumer, inputs, precision, field/normal policies,
work allowance and clocks. All agents are closed and no toolchain or trace competes with
ordinary collection. Run reference→candidate, then candidate→reference, on the original
32 memory paths with twenty retained fresh children and three excluded warmups per engine/path.
Every original analytical and scalar-width oracle passes. The
[64-row export](2026-11-16-primary-resource-owners.csv) retains all medians and IQRs.

Selected medians in microseconds:

| Endpoint | Round | Baozi reference | Baozi candidate | Reference/candidate IQR | Assimp in reference/candidate campaign |
| --- | ---: | ---: | ---: | ---: | ---: |
| OBJ16384 Import | 1 | 2,457.6875 | 2,302.1460 | 120.5823 / 148.6248 | 2,537.0205 / 2,411.2915 |
| OBJ16384 Import | 2 | 2,455.8125 | 2,390.2295 | 60.4793 / 63.0830 | 2,573.3750 / 2,536.1665 |
| GLB32 Extract | 1 | 6.4790 | 7.7290 | 1.1250 / 0.6040 | 7.7915 / 8.3125 |
| GLB32 Extract | 2 | 6.1250 | 7.2080 | 0.8435 / 0.7605 | 8.3545 / 8.0210 |
| STL1 Import | 1 | 71.3335 | 78.5420 | 34.1040 / 24.9480 | 16.2505 / 15.3335 |
| STL1 Import | 2 | 73.5210 | 72.8335 | 25.2503 / 19.0305 | 15.9790 / 14.7705 |
| OBJ1 Prepare | 1 | 35.9585 | 33.4375 | 9.6558 / 12.7600 | 5.6460 / 4.9375 |
| OBJ1 Prepare | 2 | 36.7915 | 33.5415 | 9.0313 / 10.4790 | 5.1665 / 5.0830 |

OBJ16384 Import passes the predeclared repeated-gain screen. GLB32 Extract passes the
repeated-regression screen: +1.2500/+1.0830 us. The screen requires at least 1 us and a
difference beyond both source IQRs in both campaigns. IQR is practical sample dispersion,
not a confidence interval. Source variants are separate campaign blocks; their adjacent
pairs are engines. Assimp controls also vary. Do not attribute a proportional gain to the
number of path clones or describe the result as unchanged overall performance.

## Investigate the extraction regression before retention

The ordinary extraction implementation and original clock boundaries have no source change.
Inspection alone cannot rule out an upstream allocation-state or linked-image effect. Take
one bounded Processor Trace capture per saved executable for the original GLB32 memory
Extract, after ordinary collection. Both targets/recorders exit zero; original oracles and
complete non-time JSON agree. Actual UUID/function-start qualification identifies each
`comparison::extract` interval, with no exported gaps.

| Single traced GLB32 Extract | Reference | Candidate |
| --- | ---: | ---: |
| Main executable instructions | 37,500 | 37,500 |
| `libsystem_malloc` instructions | 33,300 | 32,136 |
| Other library instructions | 0 | 30 |
| Total user instructions | 70,800 | 69,666 |
| Main-code faults | 0 | 0 |
| Zero Fills outside main `__TEXT` | 3 | 2 |

This pair shows no additional main-program work or code fault explaining the ordinary
regression. Allocator paths differ, and fewer instructions/faults in one traced candidate do
not price ordinary latency or demonstrate equivalence. The 1.1–1.3-us ordinary increase
therefore remains unattributed, not dismissed. Retain the complete ownership consolidation
on its source/design basis with that measured limitation, without another layout, allocator
or cold-start tuning variant. The principal small-model timing failures remain open.

Machine-local artifacts use prefix `primary-resource-owners-20261116` for the contract,
source hashes, verification, build, four ordinary reports and native pair. An initially
inefficient XML projection was interrupted and recomputed from the untouched exports using
one image index; no recorder was rerun and no sample replaced. The parent U1–U9 goal remains
active. Full 110-path/RSS/archive authority still belongs to the preceding identified
`66e680f3` source at implementation closure. The subsequent
[current-source qualification](2026-11-16-primary-resource-qualification.md) completes those
observations for committed runtime `c95d8e7d`, retaining all four repeated timing failures
and the earlier paired extraction regression.
