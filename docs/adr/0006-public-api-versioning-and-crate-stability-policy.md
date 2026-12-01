---
status: accepted
date: 2026-07-08
updated: 2026-11-02
authors:
  - Codex
decision_type: architecture
supersedes:
  - docs/adr/0024-public-api-hardening-and-stability-tiers.md
evidence:
  - Cargo.toml
  - docs/contributing/release-policy.md
  - docs/release/registry-state.toml
  - docs/release/registry-rehearsal.md
  - crates/baozi/src/lib.rs
  - crates/baozi-import/src/lib.rs
related:
  - docs/adr/0001-baozi-assimp-compatible-architecture.md
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0004-parser-backend-and-format-coverage-policy.md
  - docs/adr/0007-workspace-crate-graph-feature-flags-msrv-and-ci-gates.md
  - docs/adr/0011-format-support-tiers-and-compatibility-charter.md
  - docs/adr/0021-extension-registry-and-format-descriptor-governance.md
  - docs/adr/0025-scene-ir-invariants-and-validation-boundaries.md
---

# ADR 0006: Public API, Versioning, and Crate Stability Policy

## Status and Authority

This ADR is Baozi's single authority for public compatibility promises, stability tiers, breaking
changes, crate publication, and versioning. Other ADRs may define domain semantics, ownership, or
extension behavior, but they must link here rather than create a second compatibility policy.

`Accepted` means that this decision governs new work. It does not claim that every current symbol,
crate manifest, document, or release gate already conforms. The behavior gates
and release rehearsal record the applicable implementation and qualification evidence.

ADR 0024 is superseded by this document. Its useful intent is incorporated here; it is not a second
source of public API rules.

## Context

Baozi needs an ergonomic Rust facade, a source-preserving canonical scene model, deliberately
extensible import infrastructure, and replaceable format backends. These surfaces have different
costs of change. Treating every `pub` item as equally stable would freeze prototype contracts;
treating every surface as indefinitely unstable would make the library unusable.

The original decision established a single model for the first consumer contract. Correcting draft
APIs in place kept the public facade, format backends, and extension boundaries coherent before
publication.

## Decision

### First-release baseline

`0.1.0` establishes the first canonical package contract. Baozi-owned unpublished protocol, schema,
catalog, and fixture families start at `v1` or numeric revision 1. External standards, dependency
versions, caller-owned schemas, field and tag identities, and freshness counters retain their own
versioning.

Before first publication, correct draft contracts in place and update the implementation, callers,
documentation, and independent test vectors together. Keep one scene model and use ordinary domain
names such as `Scene`, `Importer`, and `ImportReport`. Compatibility aliases and migration readers
are reserved for released contracts. Review, evidence, and crate ownership apply to draft changes.
[Release policy](../contributing/release-policy.md)

### Stability Tiers

| Tier | Owned surface | Pre-release promise | Promotion requirement | Released promise |
| --- | --- | --- | --- | --- |
| Facade | common import, inspect, process, and export workflow from `baozi` | coherent and documented | packaged consumer test plus public docs | documented stable API follows the lockstep `0.x` policy |
| Canonical model | owned scene types and validation in `baozi-core` | semantic changes require their owning ADR and coordinated updates | invariant, format, and public workflow evidence | documented stable fields and types follow the lockstep `0.x` policy |
| Extension | importer, asset IO, typed options, exporter, and post-process contracts in owning crates | experimental until promoted | multiple real implementations, object-safety and API review, and examples | stable only after explicit promotion |
| Internal/backend | parser ASTs, conversion scratch, budget internals, and backend helpers | internal | expose a narrower owned contract for promotion | internal even when the package is published |
| Test support | comparison tools, fixtures, and fuzz helpers | workspace-private | separate publication and stability decision | private unless explicitly published |

A stability tier comes from its documented contract. Publishing a crate or exposing a name for
use across crate boundaries leaves that tier in place. Stable public construction and extensibility
are defined in the ecosystem API contract.
[ADR 0050](0050-ecosystem-extensibility-and-api-stability-contract.md)

### Public Facade Boundary

The `baozi` facade exposes source selection and typed options, validated import results or
structured failures, inspection of the owned scene, and optional conditioning, evaluation, and
export. Backend parser types, native handles, SIMD storage, budget implementation details, and
unchecked validation-proof constructors stay private.

The facade can re-export documented extension entry points from their owning crates. An
`Importer` method or a facade module uses the owning extension's stability tier.
[Format onboarding](../contributing/format-onboarding.md)

### Construction and Invariants

- Extensible hosts, reports, and descriptors use constructors and accessors. Domain records follow
  ADR 0050's rules for exhaustive values and extensible public fields.
- Callers may assemble and edit the owned scene. `Scene::validate` and `Scene::into_validated`
  check invariants, and public operation boundaries apply their documented validation contract.
- Duplicate registration and other caller-controlled conflicts return structured errors.
- Public formats expose Baozi-owned domain and error types. Parser and Assimp types stay private.
[ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) · [ADR 0050](0050-ecosystem-extensibility-and-api-stability-contract.md)

### Error and Diagnostic Compatibility

Structured categories, stable diagnostic codes, object/source paths, severity, and typed evidence
are compatibility candidates. English message prose, debug formatting, and backend-specific causes
are not compatibility identifiers.

Tests of stable contracts assert structured fields. Full-message snapshots are allowed for user
experience review but do not create a permanent message-string promise unless a separate contract
says so.

### Feature Compatibility

Documented facade features are public API only after their capability is real and promotion gates
pass. Before promotion, misleading or empty features are deleted rather than preserved.

Once released as stable:

- renaming or removing a feature is a breaking change
- changing a feature's semantics or adding material dependency/runtime cost requires release notes
- default-feature changes require an explicit compatibility review
- backend-selection features remain private to format crates and cannot change canonical semantics

ADR 0004 owns parser backend admission, ADR 0049 owns feature composition, and ADR 0011 owns
format maturity and evidence. This ADR owns their compatibility consequences.

### Crate Publication

A crate needs a documented consumer role, closed dependency topology, package simulation, license
metadata, public documentation, and an assigned stability tier before it is published. Each
release-unit member and every required or optional first-party dependency share the workspace
version. Publication supplies a registry dependency while the documented stability tiers govern
its APIs.

The first canonical release unit contains 22 packages:

- Scene, import, and processing: `baozi-core`, `baozi-import`, `baozi-binary-derive`,
  `baozi-postprocess`.
- Format readers: `baozi-format-mesh`, `baozi-format-gltf`, `baozi-format-3mf`, `baozi-format-fbx`,
  `baozi-format-collada`, `baozi-format-usd`, `baozi-format-bvh`, `baozi-format-robotics`.
- Evaluation and codecs: `baozi-eval`, `baozi-eval-derive`, `baozi-draco`, `baozi-image-codec`.
- Export engine and writers: `baozi-export`, `baozi-export-gltf`, `baozi-export-usd`,
  `baozi-export-3mf`.
- Entry points: `baozi`, `baozi-cli`.

Fuzz targets, workspace consumers, fixture trees, reference checkouts, and the standalone Bevy
adapter stay outside this release unit.
[Workspace manifest](../../Cargo.toml) · [Release policy](../contributing/release-policy.md)

### Existing Registry State and Canonical Release Train

The crates.io registry already contains `baozi 0.0.1`, published on 2026-07-09 with placeholder
metadata and no supporting release train. Its immutable bytes and noncanonical status are recorded
before the first canonical train, along with its live yank state. Preserve its archive and version.
The canonical train starts at workspace version `0.1.0` with the package set proven by simulation.

Publish and verify the complete canonical release unit before retiring the placeholder. A fresh
registry-only consumer builds and runs the facade and its dependencies and installs the dependent
CLI. After that verification, yank `baozi 0.0.1` and confirm its live yank state. A partial train
leaves retirement pending. A failed yank can be retried using the scoped retirement credential.
Yanking changes discovery and leaves the published archives and the verified replacement intact.

The reviewed registry-state manifest is the sole expected-state authority for a release. The draft
records the package set. A release-approved manifest binds its schema version, registry identity,
release version and tag, full source commit SHA, and complete release-unit package set. Each
package entry records expected presence, registry-stable owner kind and ID set, credential route,
maximum token TTL, and the complete approved
Trusted Publisher configuration set when OIDC is allowed. Display names are documentary only. The
release workflow must prove the tag and checkout SHA match the manifest, exhaust all paginated owner
and publisher results, and reject missing, duplicate, unknown, extra, or stale entries. Until this
manifest passes release validation, publication is disabled. The manifest defines the expected
values used to check live state.
[Registry rehearsal](../release/registry-rehearsal.md) · [Draft manifest](../release/registry-state.toml)

Registry authentication follows the expected registry state for each name.

- before publishing the first package, one complete preflight queries every release-unit name and
  current owner set; every name must be absent as expected or owned exactly as approved, and any
  unexpected occupation, owner drift, timeout, or partial response stops the train before an
  immutable upload;
- immediately before each upload, automation repeats the exact-name and owner check for that
  package; the initial preflight reduces avoidable partial trains but does not reserve a crates.io
  name, so a late occupation still stops the train and enters the documented partial-train recovery
  path;
- the first publication of each absent release-unit name requires an explicitly approved crates.io
  API token with endpoint scope `publish-new`, an exact crate-name scope, and an expiry;
- the existing `baozi` package may use crates.io Trusted Publishing/OIDC for a later canonical
  version only after the complete live publisher configuration set exactly matches the manifest and
  a token exchange verifies the selected repository owner, repository, workflow, and environment;
  crate owner identity and repository owner identity remain distinct fields, and inability to
  enumerate the complete configured set blocks all publication unless an independently protected,
  equally current complete snapshot can be exhaustively compared; an exact-crate token fallback is
  allowed only after set equality succeeds, a typed service-availability failure occurs before token
  issuance, and the protected release environment records an approval; any claim, binding,
  configuration, or authentication rejection stops the train;
- yanking uses a separate expiring exact-crate `yank` token; wildcard crate scopes, unrelated
  endpoint scopes, and no-expiry credentials are forbidden; API tokens have a manifest-declared
  maximum TTL no greater than 24 hours, and an `always()` cleanup attempts and verifies immediate
  revocation; cancellation, runner loss, or registry outage cannot be called a successful revoke,
  so an unverified cleanup blocks later publication, emits an alert, and requires confirmed manual
  revocation or expiry before another credential is used;
- tokens never enter the repository, workflow logs, or package metadata, and a failed token/OIDC
  authentication stops the train before the facade or any later package is published; and
- an OIDC setup is not evidence of artifact reproducibility or provenance by itself.

The mandatory pre-release evidence is package topology, lockstep versions, extracted-package
consumer tests, metadata/license checks, and immutable registry-artifact verification. Review
cryptographic provenance, attestation, SBOM, signatures, and reproducible-build claims as separate
release-evidence axes. A tool or format that cannot provide stable, reviewable evidence is not made a
hard gate merely because it is available in a particular CI image.

Publish in dependency order. Supporting libraries precede the facade, and the dependent CLI
package follows it.

```mermaid
flowchart LR
    Libraries[Supporting libraries in dependency order] --> Facade[baozi]
    Facade --> Cli[baozi-cli]
```

Before the first publish command, CI packages every member, tests the extracted packages against
registry-style dependencies, verifies license/readme/repository metadata and documentation, and
proves that the version and dependency requirements form one closed release train. After each
package upload, verify its immutable registry artifact before continuing.
Packaging and upload both use the lockfile; the real command is
`cargo publish --locked --registry crates-io -p <crate>`. Automation records the local `.crate`
SHA-256, then uses bounded retries to download the exact published `.crate`. The downloaded archive
SHA-256, registry checksum, and local archive SHA-256 must all match before the next package starts;
metadata equality without the consumer-visible archive is insufficient.
The historical API response fingerprint for `baozi 0.0.1` is documentary only: live checks compare
its immutable version/archive tuple and query mutable yank/owner state independently.

Registry publication is not transactional, so recovery is explicit:

- on a package failure, stop the train immediately before any further upload;
- never overwrite or rebuild an already published version, and never loosen dependency requirements
  merely to continue a partial train;
- if the remaining packages can be corrected without changing published bytes or versioned
  contracts, resume the same dependency-ordered train after registry verification;
- otherwise mark the train aborted, advance the lockstep version for every release-unit package,
  rebuild and reverify the complete train, then publish the replacement train from the leaves;
- an orphaned supporting version may be yanked only with a recorded reason after a usable replacement
  exists; yanking is not rollback and cannot justify reusing that version; and
- if a faulty facade was already published, recovery is a new SemVer release and release note, never
  mutation of the published artifact.

### Release Versioning

Before the first canonical release, correct draft contracts in place. The noncanonical placeholder
does not establish a compatibility baseline.

For a published `0.x` minor line:

- Use lockstep patch releases for nonbreaking fixes. Preserve the documented public API, feature
  names and behavior, default features, and supported Rust version.
- Ship intentional user-visible breaks in a lockstep minor release. Document affected APIs,
  features, and migration steps in the changelog.
- Promote stability tiers only through explicit review. A deprecation window is optional when
  a replacement helps users of a released experimental contract.
- Use one version for all release-unit packages, including supporting packages with experimental
  direct-consumer surfaces.
[Release policy](../contributing/release-policy.md)

## Architecture

```mermaid
flowchart TD
    Consumer[Consumer code] --> Facade[baozi facade tier]
    Consumer --> Core[canonical model tier]
    Advanced[Deliberate extension author] --> Extension[extension tier]
    Facade --> Core
    Facade --> Outcome[structured outcome evidence]
    Extension --> Import[baozi-import contracts]
    Import --> Format[format-private implementation]
    Format --> Backend[replaceable parser backend]
    Format --> Core
    Budget[budget and control internals] --> Import
```

Compatibility flows outward only through owned contracts. Internal visibility does not flow a
stability promise back to consumers.

## Alternatives Considered

### Option A: Preserve the prototype alongside version-suffixed replacements

Pros:

- minimizes immediate call-site churn
- permits old and new models to coexist temporarily

Cons:

- doubles the model, validation, documentation, and test surface
- creates adapters that can silently lose semantics
- spends compatibility budget on an unpublished contract

Decision: rejected. One public model keeps the first release coherent.

### Option B: Treat every public workspace item as stable

Pros:

- simple rule for users to understand
- enables early third-party extension work

Cons:

- Rust cross-crate visibility accidentally freezes internal mechanics
- makes resource, proof, and backend boundaries expensive to correct
- prevents format evidence from shaping extension contracts

Decision: rejected. Stability is assigned by tier and explicit promotion.

### Option C: Keep every API unstable until `1.0`

Pros:

- maximum refactoring freedom
- minimal release process before `1.0`

Cons:

- gives early consumers no dependable common workflow
- obscures which breaks are architectural and which are accidental
- delays packaging and documentation discipline

Decision: rejected. The facade and canonical model earn stability progressively.

### Option D: Tiered stability with one first-release contract

Pros:

- fixes the model while Baozi has no stable consumers
- gives common workflows a smaller, reviewable contract
- keeps parser and extension internals replaceable
- provides a clear path to SemVer stability

Cons:

- requires explicit promotion evidence and documentation ownership
- downstream prototype users must update without a compatibility adapter

Decision: chosen.

## Consequences

Positive:

- the project can make necessary breaking corrections without carrying two architectures
- consumers can distinguish supported workflows from merely public workspace mechanics
- backend replacement does not determine public versioning
- stability promotion becomes an evidence-backed engineering decision

Negative:

- prototype call sites and tests must be updated atomically as part of the cutover
- extension authors accept churn until their contracts are promoted
- release tooling must understand features, crate topology, and API tiers

## Risks and Mitigations

| Risk | Severity | Likelihood | Mitigation |
| --- | --- | --- | --- |
| A second ADR recreates a compatibility policy | High | Medium | ADR index/checker treats this ADR as the sole authority and requires links from related decisions |
| A `pub` internal type is mistaken for stable API | High | High | Crate docs label tiers; package/API review checks facade and published crates |
| Canonical reset leaves old aliases or dual storage | High | Medium | Repository-wide source, API, documentation, and package gates reject replacement suffixes, adapters, legacy symbols, and duplicate models |
| Facade exposes proof, ledger, or backend details | High | Medium | Compile-fail tests and public API review enforce construction/capability boundaries |
| Experimental users are surprised by a break | Medium | High | Mark extension tiers explicitly and record user-visible `0.x` breaks after publication |
| Feature names promise unavailable behavior | Medium | Medium | Promotion requires executable feature and packaged-consumer evidence; delete empty features |
| Registry publish fails after earlier crates are immutable | High | Medium | publish supporting libraries, then the facade, then the CLI. Stop on failure and advance the lockstep train when same-version recovery is impossible |
| Supporting package visibility is mistaken for product stability | High | Medium | document the stability tiers of supporting packages and require explicit promotion |
| The existing placeholder package is mistaken for the canonical contract | Critical | High | record its noncanonical status before the train, verify the canonical registry-only consumer before yanking `baozi 0.0.1`, never reuse its version, and track a failed yank as incomplete retirement |
| A release-unit name changes after the initial preflight | Critical | Low | preflight every name and exact owner set before the first upload, recheck the current package immediately before upload, stop on drift, and use partial-train recovery because crates.io offers no name reservation |
| Expected owners or credential routes are inferred from mutable live state | Critical | Medium | require a reviewed tag/commit-bound registry-state manifest with exhaustive stable owner IDs and fail closed on missing or incomplete pagination |
| First-publication authentication is unavailable or overprivileged | High | Medium | use exact-crate scoped credentials with a maximum 24-hour TTL, verify best-effort immediate revocation, block after unverified cleanup, and allow OIDC only when the complete publisher configuration set matches the manifest |
| A live mutable API response is compared with a historical byte digest | High | High | normalize the captured immutable tuple, check live yank/owners separately, and never use the raw response fingerprint as a live equality gate |
| Registry metadata matches while the downloadable archive is absent or wrong | Critical | Low | bounded-retry the exact archive download and require local archive, registry checksum, and downloaded bytes to have one SHA-256 |
| Provenance/SBOM/signing tooling drifts or is unavailable | Medium | Medium | review each release claim separately and pin its tools and inputs |

## Acceptance Criteria

| Contract | Measurable evidence |
| --- | --- |
| One authority | Direct review confirms exactly one accepted public compatibility authority and resolves ADR 0024's `superseded_by` link |
| No parallel compatibility model | repository search and API baseline contain no version-suffixed replacement, old/new adapter, or duplicate Scene model |
| Facade boundary | public API review exposes the common workflow, documented extension entry points, and bounded evidence while keeping backend and budget internals private |
| Invariant boundary | API and behavior tests verify proof construction and rejection of invalid scenes at validation boundaries |
| Backend isolation | public API and rustdoc contain no third-party parser or Assimp implementation types |
| Feature truthfulness | each documented feature has observable behavior and passes its isolated test/package gate |
| Release readiness | extracted-package consumers exercise the public import and processing workflow and the CLI |
| Closed release topology | package simulation proves every required and optional facade dependency is registry-publishable at one lockstep version, with licenses, metadata, docs, and extracted-package tests |
| Failure recovery | publication orders supporting libraries before the facade and the CLI last. A fault rehearsal demonstrates a stop on failure without version drift or reuse |
| Registry state | a tag/commit-bound machine manifest is the sole expected-state authority for the complete release unit; normalized exact-version evidence records the immutable `baozi 0.0.1` version/archive tuple without treating mutable live JSON bytes as stable; a fresh registry-only consumer proves the complete canonical train usable before placeholder retirement; a subsequent live check proves `0.0.1` is yanked, and no publish workflow targets the old version |
| Name preflight and upload-time recheck | before the first upload, workflow tests query every release-unit name and exact owner set, so failures visible then produce zero publications; every upload repeats its exact-name/owner check, and an injected late race stops before that upload, with any earlier immutable packages handled by partial-train recovery |
| Authentication boundary | workflow tests prove a never-published supporting crate can reach only an exact-crate `publish-new` job with at most a 24-hour TTL, update/yank jobs use distinct endpoint scopes, unverified cleanup blocks later publication, and an existing package may select OIDC only after exhaustive publisher-set equality plus a successful exact-bound exchange; wildcard/no-expiry/excess-scope credentials fail |
| Locked artifact identity | package and real publish commands use `--locked`; dry-run is never authentication evidence; each upload records the local `.crate` SHA-256 and requires exact owner/version plus equality of local archive, registry checksum, and bounded-retry downloaded archive before continuing |
| Evidence-axis separation | attestation, SBOM, signatures, and reproducibility each have an explicit release gate or documented deferral |

## Implementation Evidence

Conformance is demonstrated through the following durable evidence locations. Their contents record
implementation state but do not alter this decision's authority:

- [Release policy](../contributing/release-policy.md)
- [Registry rehearsal](../release/registry-rehearsal.md)
- [Packaged consumer verification](../../scripts/check_packaged_consumer.py)
- [Facade source](../../crates/baozi/src/lib.rs)
- [Import contracts](../../crates/baozi-import/src/lib.rs)
- [Core scene contracts](../../crates/baozi-core/src/lib.rs)

Transient pass/fail counts, current symbol gaps, and work-unit completion belong in those evidence
records. They must not change this ADR's accepted decision status.

## Amendment History

### 2026-11-01: Retire the placeholder after a usable replacement

- Affected: `Existing Registry State and Canonical Release Train`, `Risks and
  Mitigations`, and `Acceptance Criteria`.
- Previous: the placeholder had to be yanked before the first canonical train.
- New: record its status before the train, verify all canonical artifacts and a
  fresh registry-only facade consumer, then yank the placeholder and confirm the
  live result. A partial train leaves retirement pending; a failed yank does not
  invalidate already verified replacement artifacts.
- Impact: the old version remains discoverable until a usable replacement exists.
  No version is reused and owner/authentication/artifact checks are unchanged.
- Review: explicit release-owner instruction in the 2026-11-01 first-release
  usability audit.
- Rationale: establish the real consumer installation path before retiring the
  only currently published version.

### 2026-07-17: Account for the existing placeholder registry artifact

- Affected: `Crate Publication`, `Existing Registry State and Canonical Release Train`,
  `Release Versioning`, `Risks and Mitigations`, and
  `Acceptance Criteria`.
- Previous: the policy described the next release as the first public product and assumed every
  package name was absent from crates.io.
- New: `baozi 0.0.1` is recorded as an immutable, noncanonical placeholder; the canonical train
  begins at `0.1.0`; a tag/commit-bound manifest supplies the expected registry state; every
  release-unit name/owner is preflighted before the train and rechecked before its upload; API tokens
  use expiring exact-crate endpoint scopes with bounded TTL and verified cleanup; an existing facade
  name may use Trusted Publishing only after exhaustive configuration-set equality; real publication
  is locked and verified by local, registry, and downloaded archive equality.
- Impact: no published bytes or version is reused, discoverable name conflicts move before the train,
  late races stop at the affected upload and use explicit partial-train recovery, unknown publisher
  authority cannot be bypassed by changing credentials, and authentication/artifact/provenance
  evidence axes remain distinct.
- Review: 2026-07-17 crates.io registry-state and release-governance review.
- Rationale: registry publication is irreversible and non-transactional. Discoverable
  name/owner/authentication failures must move before the first upload, each name must be rechecked
  at its upload boundary, and every published byte identity must be checked before advancing the
  dependency train.

## External Evidence

- The historical exact-version response for `baozi 0.0.1`, retrieved on 2026-07-17, contained
  `1388` UTF-8 bytes with SHA-256
  `afd7d3d57fb9503fc745ac247d7d260f3cb0a06f665ce2fb51e563590e46bff2`. The immutable `.crate`
  SHA-256 is `e74b14d1e2410f8a062bb423f7bbc8bc9fdaa9cf4ac64b10efccc562d62bbd28`. The draft registry
  manifest records the archive identity and a dated yank observation. Check live yank state again
  at release time.
  [Exact-version API](https://crates.io/api/v1/crates/baozi/0.0.1) · [Draft manifest](../release/registry-state.toml)
- The crates.io source at commit `e9c29a333bcb7c14e82adb59309e0220a771648a` defines `publish-new`,
  `publish-update`, and `yank` endpoint scopes, crate-name patterns, and token expiry. Baozi narrows
  crate patterns to exact names.
