---
title: Represent the actual primary input without a fabricated backend
type: refactor
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: d69b9949
status: complete
---

# Actual primary input ownership

Borrowed-byte imports currently construct `DirectBytesAuthority`, an AssetIo
that never opens anything, solely to obtain an invented backend domain.
Mandatory IO/domain fields then propagate through parsing, diagnostics,
dependency failure origins and primary graph matching. A complete source audit
identifies all those consumers. Removing only the adapter would leave real
contracts unresolved.

Replace this with the actual primary binding: asset-backed input retains its
real IO/domain/acquired snapshot; borrowed input retains the caller's immutable
slice and label. Both enter the same detection, parsing, authoring and completion
pipeline. This is a shared input-interface change across the supported formats,
not an STL specialization.

The user authorizes breaking prerelease changes and deletion of obsolete
implementations. All Baozi-owned protocols remain v1. The existing registration
health count cleanup is a separate bounded unit; finish and commit it before
editing this source slice. Its ordinary values must keep their own identity.

## Product behavior and deliberate interface break

- Preserve the caller's AssetPath label for selection hints, diagnostics,
  failure origins, SourceScope documents and session-opaque resources.
- Borrowed input has no real backend. Required dependency failures expose
  `DependencySourceIdentity::Borrowed { path }`; asset failures expose their
  existing actual DependencyIdentity. A borrowed label is not a persistent
  byte identity.
- Change `DependencyFailureContext::origin()` to the owned source-origin
  representation. Its path accessor works for either kind; authority access
  requires the Asset variant or returns Option. Migrate the facade, consumers,
  assertions and maintained documentation directly, without a legacy alias.
- Actual dependency targets and acquired snapshots keep their real
  DependencyIdentity and nonoptional AuthorityDomain. Real AssetIo identity,
  resolver authorization, opened-object checks and cache isolation remain.
- The ImportPlan read APIs, Format parse interface, source/bytes/root_origin/
  dependency helpers and public diagnostic path/bytes access remain practical
  for independent formats.

Do not introduce a dummy provider, another namespace nonce, global registry,
proof/slot protocol, alternative parser backend or compatibility mode.

## One bound primary value

Move the primary snapshot/backing facts into one private bound value. It has
common byte access and actual `Asset { io, frozen_domain, backend_hard_limit }`
or `Borrowed` backing. Keep the source label owned where terminal report/failure
composition needs it; a borrowed view groups that label, exact bytes and backing.
Avoid self-referential storage and unnecessary path cloning.

Before binding, represent the real entry input with an internal asset/bytes
choice. One execution path binds it, then calls selection and parsing once.
Remove the duplicated `execute_bytes` orchestration, `DirectBytesAuthority`
and independently supplied mandatory IO/authority pairs.

Pass the coherent primary view through ParseContextParts, ParseContext,
ParseViews, ParseOperation and ParseServices. Derive source/bytes/backend facts
from it; do not rebuild missing-state checks for fields that no longer vary
independently. The actual acquired or borrowed snapshot remains alive until the
existing transient cleanup boundary.

## Actual diagnostic and dependency identities

Borrowed diagnostic sources reuse the existing session issuer to distinguish
two sessions borrowing the same slice/path. Asset diagnostic sources keep their
actual backend identity. Preserve path, exact slice matching and text
classification through every cursor and recovery reconstruction. The existing
issuer is the lifetime/source fact; allocate no replacement domain or identity.

Primary dependency origins retain the existing issuer and Primary discriminant,
and derive any backend from the bound primary. Nested snapshot origins retain
their actual backend/cache index. Keep private constructors and issuer rejection
before role/reference/IO work.

Borrowed dependencies retain the original sequence:

1. Poll and reject any latched cause.
2. Check issuer, frozen role and declaring origin.
3. Admit the actual reference and graph relation.
4. Admit length and normalize the requested path.
5. Produce the existing normalized dependency-policy denial.
6. Complete the original required/optional failure handling.

Use one shared denial helper preserving DenyDependencies' fallible path copy and
failure classification. Borrowed input never reaches resolver authorization,
target preparation, cache lookup or open. DenyDependencies remains usable for
real asset imports. Custom resolver and registered same-authority behavior
continue only with real asset-backed declaring sources.

Primary graph matching receives an optional real asset identity. Borrowed input
still owns graph node zero and its actual accounting, but cannot match an
external backend target back to that primary through an invented domain.

## Retained obligations

Keep attempted PrimaryBytes/TotalAssetBytes admission, the configured primary
maximum, both consumed dimensions, graph binding, AcquirePrimary delivery and
PrimaryBound ordering. Borrowed acquisition owns no byte-buffer reservation and
adds no AssetOpen count. Actual parser, graph, evidence and canonical storage
remain admitted by their real owners.

Keep selected request/text-profile intersections and any real backend hard cap;
the borrowed variant has no backend cap. Keep configured work/path/reference/
graph/depth/diagnostic/loss/SourceScope/live-memory/validation limits and original
typed first causes. An invalid path or exhausted budget must not be replaced by
an unconditional policy denial.

Optional omission still requires both an Optional descriptor role and explicit
loss permission. Control, budget, extension and reader-contract failures remain
ineligible for optional success. Embedded bytes/data URIs retain their own
budgets and source behavior.

SourceScope keeps its independent issuer, source-label/request checks,
cardinality/reservation, one-record rule and retained report ownership.
Precision, options qualification and existing numeric readers do not change.
Real extension panic/poison handling stays; deleting the concrete dummy
authority call removes no actual foreign extension boundary.

Keep actual Validate/DraftBuilt, post-parser polling, scratch release, staged
evidence ownership, final control, generation and publication ordering. Core
construction and edit publication are outside this refactor.

## Implementation and acceptance

Complete the producer/consumer migration before removing the old fields and
adapter. Inspect real consumers rather than extending script-based Rust
analysis. Use existing public and private boundary tests; add a regression only
where the new actual-input distinction lacks coverage.

Required cases include direct bytes without external IO; required/optional
dependency denial; malformed-path and tight-budget precedence; same path/slice
across independent sessions; foreign origins/diagnostic sources; real backend
identity mismatch and cache isolation; nested OBJ/MTL relative textures; glTF
external and embedded resources; exact precision; Validate cancellation and
post-submit failure without publication.

Only the parent runs Cargo, using Rust1.95, nextest, strict checks and fmt.
Run complete workspace/docs/consumers/fuzz and actual archive/independent-format
acceptance at this architecture checkpoint. Close every agent before ordinary
collection. Use the unchanged normal build and original reversed controls,
then final original110/RSS; do not move an endpoint, prewarm input or predict
an improvement from deleted fields.

The opportunity is an accurate, simpler input contract. Ordinary performance
benefit remains unknown. The parent timing goal stays active; no old source
measurement supplies qualification for the replacement.

The completed source-consumer audit is
`.git/baozi-review/format-depth-execution/direct-bytes-authority-necessity-20261117.md`.
Assimp's memory entry uses a real MemoryIOSystem that serves a stream and can
delegate sidecars. Reference its shared orchestration, while retaining Baozi's
explicit borrowed-input dependency policy and actual source identities.

## Implementation checkpoint

The complete input/interface migration is implemented without a compatibility
alias. Workspace2912/6skip,29docs, strict workspace/fuzz checks,
assets145/1skip, Scene10, fuzz16/all-binaries and fmt pass. The normal build
includes the new primary module and all frozen inputs remain unchanged.

Both reversed 32-path comparisons pass the original oracles with zero qualifying
repeated gains or regressions; this is a contract simplification, not a measured
stable speedup. Both original110 rounds pass the original oracles, with 41 paths
above1.2 and three above3 each. All five same-method RSS medians are below3.
The parent performance objective remains unmet and active.

The [report](../reviews/2026-11-17-real-primary-binding.md) and 64/220/5-row
CSV files retain actual medians, IQRs and byte values. Accepted implementation
`4cf352e0` passes actual packages: ten archives match all443 Rust members,
twelve registry-only feature configurations build/execute, independent format
eight and direct glTF eight/one skip pass. All1069 distinct ordinary/verification
inputs match accepted Git blobs and checkout bytes. This bounded unit is
complete; the parent's three repeated timing failures remain open.
