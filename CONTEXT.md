# Baozi Scene Import

> **Active Architecture Charter (2026-11-26 Reset)**: Baozi is undergoing a pre-release v2
> architecture reset governed by [ADR 0049](docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md)
> and [the Fearless Architecture Reset Plan](docs/plans/2026-11-26-fearless-architecture-reset-plan.md).
> Where legacy generation/transactional terms below conflict with ADR 0049, ADR 0049 governs.

Baozi turns heterogeneous model assets into one loss-aware scene domain that can be inspected,
validated, and deliberately transformed without inheriting a source format's object model.

## Scene Structure

**Scene**:
The published aggregate of retained hierarchy, geometry, appearance, deformation, animation,
spatial conventions, and source facts.

**Logical Mesh**:
A named or source-identifiable geometry object that groups one or more primitives and their shared
morph target definitions. _Avoid_: Primitive, geometry buffer

**Primitive**:
A homogeneous draw or topology unit with one topology, optional material binding, index stream,
attribute set, and bounds. _Avoid_: Mesh, face

**Mesh Instance**:
A placement of a logical mesh owned by exactly one scene node, with optional skin and morph-weight
overrides. _Avoid_: Mesh copy, node mesh

**Attribute**:
A typed, named stream whose values apply to one declared attribute domain.

**Attribute Domain**:
The identity set over which an attribute is defined: vertex, corner, or face within a primitive.
_Avoid_: Attribute rate, channel kind

## Appearance

**Image**:
An owned immutable encoded-image payload, independent of how it is sampled or used. Its bytes
remain available after the resolver is dropped.
_Avoid_: Texture

**Sampler**:
Filtering and address behavior used when sampling an image.

**Texture**:
The reusable pairing of an image and a sampler. _Avoid_: Image, material slot

**Texture Binding**:
A material use of a texture with a role, color interpretation, coordinates, transform, channels,
and strength. _Avoid_: Texture

## Deformation And Time

**Skin**:
An ordered joint palette and bind-space contract used by mesh instances for skeletal deformation.
_Avoid_: Skeleton

**Morph Target**:
A logical deformation target whose per-primitive deltas can be sparse or dense and whose weight can
come from mesh defaults, instance overrides, or animation. _Avoid_: Animation mesh, shape key

**Animation Clip**:
A collection of time-domain channels that target scene objects and declare interpolation and
out-of-range behavior. _Avoid_: Timeline, action

## Identity And Change

**Dense ID**:
A generation-qualified scene-local handle whose meaning lasts only for one validated scene
generation. Primitive and morph-target IDs are additionally qualified by their owning logical mesh.
_Avoid_: Source ID, persistent ID

**Scene Generation ID**:
An opaque, collision-free token for one immutable scene state. Only a validated result exposes its
token publicly; concurrent or branched edits always receive different tokens even when equal.

**Source Identity**:
A sanitized resource identity, format ID, and format-owned original object locator. A resource
identity can be stable or session-opaque.
_Avoid_: Dense ID, host path

**Direct Source Origin**:
An optional link from a Scene owner to one original source declaration.
_Avoid_: Contributor graph, edit history

**Metadata**:
Bounded descriptive values attached to a canonical owner or a source object.

**Validated Scene**:
A published Scene generation whose typed owners and required relationships passed Core validation.

**Scene Edit**:
An isolated change transaction that either yields a new validated scene generation or publishes
nothing.

**Remap**:
The explicit relation between identities or attribute-domain elements before and after a scene
transformation.

**Derived Data**:
Values computed from canonical data, such as base-pose world transforms and static bounds.
An operation that generates normals or tangents writes canonical attributes.
_Avoid_: Source data
