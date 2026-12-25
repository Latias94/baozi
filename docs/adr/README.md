# Architecture Decision Records

[ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) is the architecture
charter for Baozi `0.1.0`. It defines the workspace and first-release architecture. The index
below identifies current decision owners and preserves the supersession history.

This directory is the canonical index for Baozi architecture decisions. Only an `Accepted` ADR is
normative. `Proposed` ADRs are non-authoritative candidates; `Superseded` and `Rejected` ADRs are
historical context.

## Metadata contract

ADR frontmatter is a strict schema defined by the
[ADR governance policy](../contributing/adr-governance.md). Required fields are `status`, `date`,
`authors`, and `decision_type`. Optional fields are `updated`, `depends_on`, `related`, `supersedes`,
`superseded_by`, `evidence`, `tracers`, and `promotion_requires`. Lists use a two-space block list or
`[]`; unknown fields and duplicate keys are review failures. The policy also governs reviewable
amendment history for authority-affecting updates; frontmatter alone is not an approval record.

`depends_on` is normative. `related` is navigation only. Supersession uses reciprocal `supersedes`
and `superseded_by` lists. Promotion requirements are stable gate IDs interpreted by the policy; a
tracer is always one exact tracked regular file, never a directory or glob.

A Proposed ADR may carry an explicitly isolated controlled-trial implementation and trial tracer.
That evidence creates no default, publication, compatibility, or production authority. Promotion may
atomically change the implementation, evidence, tracked tracer, and ADR status in one reviewed change;
only the resulting Accepted state makes the tracer authoritative.

## Review checklist

Before accepting an ADR change, reviewers manually verify the following structural and lifecycle
invariants:

- the numbered file, heading, title, status, and index row agree, and each active ADR has exactly one
  canonical index entry;
- frontmatter uses only the fields defined by the governance policy, with valid scalar/list syntax,
  unique keys, and no duplicate normalized paths;
- active and retired IDs are disjoint and exhaustive through the current maximum, retired IDs are
  permanent and well-formed, and a new ID is greater than that maximum;
- each Accepted ADR depends on other Accepted ADRs, and the dependency graph is acyclic.
  `related` is reviewed as navigation only;
- `supersedes` and `superseded_by` are reciprocal and legal for the involved lifecycle states;
- local links, fragments, fenced examples, and referenced paths resolve with exact casing and remain
  repository-contained; and
- evidence, tracers, promotion gates, and conformance claims are directly relevant and backed by
  review records or the applicable executable gates.

These checks support the index; they do not replace semantic review. Reviewers still decide whether
an ADR has a single owner, whether prose conflicts with another Accepted ADR, whether an amendment
should be a supersession, and whether implementation evidence actually demonstrates conformance.

## Decision ownership

This table is the canonical concern-to-owner registry. The living governance policy defines how
registry changes are reviewed. The table assigns ownership but does not restate the owned decision:
the linked Accepted ADR remains the sole authority for that
decision's semantics. Overlapping decisions must update this registry and identify one owner instead
of relying on ADR number, file date, or merge order.

| Concern | Canonical owner | Ownership boundary |
| --- | --- | --- |
| Architecture, crate graph, feature defaults, MSRV, dependency policy, and ecosystem boundaries | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) | Controls the public facade and supersedes conflicting pre-reset architecture. |
| Open Scene storage, scene-local IDs, validation, math, coordinate conventions, appearance, cameras, lights, and metadata | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) | ADRs 0030 and 0031 still own mesh and deformer semantics. |
| Asset IO, lexical paths, external-reference policy, and shared or seekable data | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) | Filesystem authorization depends on the backend. ADR 0014 governs trust and isolation claims. |
| Format plugins, detection, options, import modes, structural limits, diagnostics, and cooperative control | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) | Each import applies structural limits and a shared byte budget. ADR 0039 owns source scene selection and closure. |
| Composable post-processing, remapping, presets, and in-place pass behavior | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) | Passes edit the scene in place and can leave edits on failure. |
| Runtime neutrality, host concurrency, execution backends, and subscriber ownership | [ADR 0002](0002-runtime-concurrency-observability.md) | ADR 0049 owns control within a single import. |
| Parser backend admission, isolation, and replacement | [ADR 0004](0004-parser-backend-and-format-coverage-policy.md) | Does not own format maturity or facade features. |
| Test layers, fixture provenance, independent oracles, and external-oracle safety | [ADR 0005](0005-testing-fuzzing-and-differential-oracle-strategy.md) | Build and target policy remain separate decisions. |
| Public compatibility, stability tiers, publication, and versioning | [ADR 0006](0006-public-api-versioning-and-crate-stability-policy.md) | The release policy defines lockstep compatibility through `0.x`. |
| Public scene construction and extension contracts | [ADR 0050](0050-ecosystem-extensibility-and-api-stability-contract.md) | ADR 0006 owns compatibility and stability promotion. |
| Format maturity, capability claims, and promotion evidence | [ADR 0011](0011-format-support-tiers-and-compatibility-charter.md) | Registration or feature availability does not imply maturity. |
| Parser trust, unsafe code, FFI, and isolation claims | [ADR 0014](0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md) | In-process plugins are trusted application code. |
| Logical mesh, primitive topology, attribute domains, and cardinality | [ADR 0030](0030-logical-mesh-primitive-and-attribute-domain.md) | ADR 0031 owns deformation. |
| Skinning, influence rows, morphs, curves, and deformer semantics | [ADR 0031](0031-animation-skin-morph-and-deformer-contract.md) | ADR 0049 owns mutable storage and in-place edits. |
| Supported target profiles and portability claims | [ADR 0034](0034-supported-targets-and-portability.md) | ADR 0049 owns feature wiring and the baseline CI policy. |
| Source-document scene selection, projection closure, and cross-scene references | [ADR 0039](0039-source-document-scene-selection-and-import-closure.md) | ADR 0049 owns `ImportReport` and the public import workflow. |
| OpenUSD runtime import profile | [ADR 0051](0051-usd-runtime-profile.md) | Covers USDA, the supported Crate encoding, and USDZ within the profile. |
| Headless procedural 3D modeling kernel, Recipe v1 IR, and CSG provenance | [ADR 0052](0052-headless-procedural-modeling-kernel.md) | Covers `baozi-model`, `baozi build`, and `baozi3d.model` upstream of `baozi_core::Scene`. |
| Web/Edge entrypoints and `portable-v1` parity | [ADR 0053](0053-web-edge-runtimes-and-portable-parity.md) | ADR 0034 continues to own platform support tiers and qualification. |
| Animation, skeleton-palette, and VRM conditioning passes, timeline markers, and typed MToon factors | [ADR 0054](0054-animation-skeleton-and-vrm-conditioning.md) | Extends ADR 0031 and ADR 0049 without coupling Baozi to downstream animation runtimes. |
| General archive/container security contract | None while ADR 0037 is Proposed | Supported formats document their current container behavior. |
| General export transaction and loss contract | None while ADR 0038 is Proposed | The exporter guide documents current writer behavior. |
| Producer attestation, closed-input qualification, and import build identity | None while ADR 0043 is Proposed | ADR 0043 owns no production/default/cache/cooker/release authority until an atomic Accepted promotion satisfies its gates. |

Import limits apply to a single import. They do not govern how many completed scenes and reports
an application retains.

Superseded ADRs own no active concern. The index below and the individual records retain the
historical supersession chain.

## Requirement-to-authority traceability

These stable labels locate current architectural or governance authority. Where the reset retired
a requirement, its row records that disposition. Implementation plans schedule work without
replacing the linked decisions.

| Requirement | Canonical authority |
| --- | --- |
| R1 - bounded, order-independent detection | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R2 - bounded parser and graph work | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R3 - object-bound dependency access | Superseded by the `AssetIo` policy in [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md). |
| R4 - final validation | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R5 - stable primary and dependency snapshots | Superseded by `SharedBytes` and seekable streams in [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md). |
| R6 - success and failure evidence | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md), [ADR 0039](0039-source-document-scene-selection-and-import-closure.md) |
| R7 - invocation work, byte ledgers, and final-owner release | Superseded by structural import limits in [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md). |
| R8 - configuration, registry, source selection, and runtime control | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md), [ADR 0039](0039-source-document-scene-selection-and-import-closure.md) |
| R9 - logical meshes and primitives | [ADR 0030](0030-logical-mesh-primitive-and-attribute-domain.md) |
| R10 - domain-aware attributes | [ADR 0030](0030-logical-mesh-primitive-and-attribute-domain.md), [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R11 - variable skin influences and matrix spaces | [ADR 0031](0031-animation-skin-morph-and-deformer-contract.md) |
| R12 - morph and animation preservation | [ADR 0031](0031-animation-skin-morph-and-deformer-contract.md) |
| R13 - appearance, camera/light semantics, scene space, and numeric scope | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R14 - generation identity, source-bound ownership, and edit remaps | Superseded by scene-local IDs and in-place passes in [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md). |
| R15 - first-party format semantic preservation | [ADR 0004](0004-parser-backend-and-format-coverage-policy.md), [ADR 0011](0011-format-support-tiers-and-compatibility-charter.md), [ADR 0039](0039-source-document-scene-selection-and-import-closure.md), [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R16 - compiled typed postprocess plans and replay | Superseded by the composable pipeline in [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md). |
| R17 - postprocess diagnostics and validated output | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R18 - robust bounded triangulation | [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R19 - architecture authority, compatibility, targets, and conformance | [ADR governance policy](../contributing/adr-governance.md), [ADR 0006](0006-public-api-versioning-and-crate-stability-policy.md), [ADR 0034](0034-supported-targets-and-portability.md), [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R20 - executable quality and maturity evidence | [ADR 0005](0005-testing-fuzzing-and-differential-oracle-strategy.md), [ADR 0011](0011-format-support-tiers-and-compatibility-charter.md), [ADR 0034](0034-supported-targets-and-portability.md), [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R21 - public workflow | [ADR 0006](0006-public-api-versioning-and-crate-stability-policy.md), [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) |
| R22 - complete dependency graph and successful input manifest | Superseded by per-import asset observations in [ADR 0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md). |

## Retired ADR IDs

This unique, four-digit, numerically sorted table is the machine-readable registry for permanently
unavailable IDs. Every row uses the canonical `Permanently unassigned` disposition and a nonempty
reason. Active and retired IDs are disjoint and exhaustive from 0001 through their current maximum.
A retired ID has no ADR authority, cannot appear in the index, and is never reused; a new ADR takes
an ID above the maximum.

| ADR ID | Disposition | Reason |
| --- | --- | --- |
| 0028 | Permanently unassigned | Removed during the initial pre-release baseline because the process-policy record was not an architectural decision. |

## Index

| ADR | Title | Status | Authority |
| --- | --- | --- | --- |
| [0001](0001-baozi-assimp-compatible-architecture.md) | Rust-Owned Canonical Import Architecture | Superseded | Historical (superseded by 0049) |
| [0002](0002-runtime-concurrency-observability.md) | Runtime Neutrality, Host Concurrency, and Execution Backends | Accepted | Normative |
| [0003](0003-core-scene-ir-and-material-model.md) | Canonical Scene IR Ownership and State Model | Superseded | Historical |
| [0004](0004-parser-backend-and-format-coverage-policy.md) | Parser Backend and Format Coverage Policy | Accepted | Normative |
| [0005](0005-testing-fuzzing-and-differential-oracle-strategy.md) | Testing, Fuzzing, and Differential Oracle Strategy | Accepted | Normative |
| [0006](0006-public-api-versioning-and-crate-stability-policy.md) | Public API, Versioning, and Crate Stability Policy | Accepted | Normative |
| [0007](0007-workspace-crate-graph-feature-flags-msrv-and-ci-gates.md) | Workspace Crate Graph, Feature Membership, MSRV, and CI Gates | Superseded | Historical (superseded by 0049) |
| [0008](0008-math-coordinate-units-and-numeric-policy.md) | Math Types, Scene Space, Units, and Numeric Policy | Superseded | Historical (superseded by 0049) |
| [0009](0009-data-ownership-zero-copy-lifetimes-and-memory-layout.md) | Data Ownership, Zero-Copy, Lifetimes, and Memory Layout | Superseded | Historical (superseded by 0049) |
| [0010](0010-asset-io-virtual-filesystem-uri-archive-and-path-security.md) | Asset IO, Virtual Filesystem, URI, and Path Security | Superseded | Historical (superseded by 0049) |
| [0011](0011-format-support-tiers-and-compatibility-charter.md) | Format Maturity and Evidence Charter | Accepted | Normative |
| [0012](0012-material-texture-image-and-color-space-policy.md) | Material, Image, Texture, Sampler, and Color-Space Policy | Superseded | Historical (superseded by 0049) |
| [0013](0013-post-process-pipeline-semantics-presets-and-mutation-model.md) | Direct Postprocess Operations, Composition, and Triangulation Boundary | Superseded | Historical (superseded by 0049) |
| [0014](0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md) | Parser Security, Unsafe, FFI, and Panic Boundaries | Accepted | Normative |
| [0015](0015-mesh-topology-vertex-attributes-skinning-and-animation-semantics.md) | Mesh, Attribute, Skinning, and Animation Semantics | Superseded | Historical |
| [0016](0016-import-options-presets-and-configuration-precedence.md) | Import Options, Presets, and Configuration Precedence | Superseded | Historical (superseded by 0049) |
| [0017](0017-serialization-snapshot-and-cache-boundary.md) | Serialization, Snapshot, and Cache Boundary | Superseded | Historical (superseded by 0049) |
| [0018](0018-parser-tooling-and-format-owned-parser-policy.md) | Parser Tooling and Format-Owned Parser Policy | Superseded | Historical (superseded by 0049) |
| [0019](0019-parser-diagnostic-streaming-and-generated-code-contract.md) | Parser Diagnostics, Input Consumption, and Generated Code | Superseded | Historical (superseded by 0049) |
| [0020](0020-import-lifecycle-and-report-contract.md) | Import Lifecycle, ParseScope, and Outcome Contract | Superseded | Historical |
| [0021](0021-extension-registry-and-format-descriptor-governance.md) | Extension Registry and Format Descriptor Governance | Superseded | Historical (superseded by 0049) |
| [0022](0022-per-import-resource-ledger-and-budget-accounting.md) | Per-Import Resource Ledger and Phase Budget Accounting | Superseded | Historical |
| [0023](0023-material-and-custom-attribute-extension-model.md) | Material and Custom Attribute Extension Model | Superseded | Historical (superseded by 0049) |
| [0024](0024-public-api-hardening-and-stability-tiers.md) | Public API Hardening and Stability Tiers | Superseded | Historical |
| [0025](0025-scene-ir-invariants-and-validation-boundaries.md) | Scene IR Invariants and Validation Boundaries | Superseded | Historical |
| [0026](0026-validation-snapshot-and-fuzz-gates.md) | Validation, Snapshot, and Fuzz Evidence Contract | Superseded | Historical (superseded by 0049) |
| [0027](0027-gltf-backend-ownership-and-replacement-policy.md) | glTF Backend Ownership and Replacement Policy | Superseded | Historical (superseded by 0049) |
| [0029](0029-format-detection-stable-input-and-failure-contract.md) | Format Detection, Stable Input, and Failure Evidence | Superseded | Historical (superseded by 0049) |
| [0030](0030-logical-mesh-primitive-and-attribute-domain.md) | Logical Mesh, Primitive, and Attribute Domains | Accepted | Normative |
| [0031](0031-animation-skin-morph-and-deformer-contract.md) | Animation, Skin, Morph, and Deformer Contract | Accepted | Normative |
| [0032](0032-postprocess-remap-and-derived-data-contract.md) | Postprocess Remap, Edit Transaction, and Derived Data Contract | Superseded | Historical (superseded by 0049) |
| [0033](0033-operation-control-and-observability.md) | Operation Control and Observability | Superseded | Historical (superseded by 0049) |
| [0034](0034-supported-targets-and-portability.md) | Supported Targets and Portability | Accepted | Normative |
| [0035](0035-text-decoding-conformance-and-recovery.md) | Text Decoding Conformance and Recovery | Superseded | Historical (superseded by 0049) |
| [0036](0036-source-identity-provenance-and-metadata.md) | Source Identity, Provenance, and Metadata | Superseded | Historical |
| [0037](0037-archive-and-container-security.md) | Archive and Container Security | Proposed | Non-authoritative |
| [0038](0038-export-transaction-and-loss-contract.md) | Export Transaction and Loss Contract | Proposed | Non-authoritative |
| [0039](0039-source-document-scene-selection-and-import-closure.md) | Source Document Scene Selection and Import Closure | Accepted | Normative |
| [0040](0040-camera-and-light-canonical-semantics.md) | Camera and Light Canonical Semantics | Superseded | Historical (superseded by 0049) |
| [0041](0041-resource-dependency-graph-and-successful-input-manifest.md) | Resource Acquisition and Import Observations | Superseded | Historical (superseded by 0049) |
| [0042](0042-shared-canonical-storage-accounts-and-generation-lineage.md) | Shared Canonical Storage Accounts and Generation Lineage | Superseded | Historical |
| [0043](0043-producer-attestation-closed-input-qualification-and-import-build-identity.md) | Producer Attestation, Closed-Input Qualification, and Import Build Identity | Proposed | Non-authoritative |
| [0044](0044-retained-physical-storage-ownership-and-account-lineage.md) | Invocation-Local Storage Admission and Physical Ownership | Superseded | Historical (superseded by 0049) |
| [0045](0045-canonical-scene-ownership-construction-and-generation.md) | Canonical Scene Ownership, Construction, and Generation | Superseded | Historical (superseded by 0049) |
| [0046](0046-import-session-lifecycle-and-outcome-ownership.md) | Import Session Lifecycle and Outcome Ownership | Superseded | Historical (superseded by 0049) |
| [0047](0047-operation-ledger-evidence-and-resource-accounting.md) | Operation Ledger Evidence and Resource Accounting | Superseded | Historical (superseded by 0049) |
| [0048](0048-direct-source-facts-without-derivation-graphs.md) | Direct Source Facts Without Derivation Graphs | Superseded | Historical (superseded by 0049) |
| [0049](0049-fearless-architecture-reset-and-ecosystem-foundation.md) | Fearless Pre-Release Architecture Reset and Rust Ecosystem Foundation | Accepted | Normative (Controlling Charter) |
| [0050](0050-ecosystem-extensibility-and-api-stability-contract.md) | Ecosystem Extensibility and API Stability Contract | Accepted | Normative |
| [0051](0051-usd-runtime-profile.md) | OpenUSD Runtime Profile Boundary | Accepted | Normative |
| [0052](0052-headless-procedural-modeling-kernel.md) | Headless Procedural 3D Modeling Kernel | Accepted | Normative |
| [0053](0053-web-edge-runtimes-and-portable-parity.md) | Web/Edge Runtimes and Portable Parity | Accepted | Normative |
| [0054](0054-animation-skeleton-and-vrm-conditioning.md) | Animation, Skeleton, and VRM Conditioning Contract | Accepted | Normative |
