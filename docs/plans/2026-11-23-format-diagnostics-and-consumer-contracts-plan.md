---
title: Format Diagnostics and Consumer Contracts - Plan
type: fix
date: 2026-11-23
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Format Diagnostics and Consumer Contracts - Plan

## Goal Capsule

Callers can trust the material values, diagnostic locations, and guarantees exposed by a
successful import. Format authors can exercise those same interfaces through a small example.
The user review at `787aa7ed` supplies the cases. Format specifications govern source semantics,
the pinned Khronos Validator checks glTF examples, and Assimp 6.0.6 supplies an interoperability
comparison. Deliver and verify the work in focused local commits under the
[format-depth plan](2026-11-10-1234-refactor-format-depth-extension-plan.md).

## Product Contract

`Kd` shorthand currently changes a supported material value. Text recovery can report a full
location, while ordinary OBJ and MTL warnings discard it at emission. The Scene guide and several
public names promise more than their implementations provide.

- **R1** Preserve RGB shorthand and each MTL property's existing invalid-value policy.
- **R2** Report the source, original byte span, and line and column for located OBJ and MTL
  warnings. Accept locations from either file through the public interface for format writers.
- **R3** Use primitive terminology for the per-primitive attribute-stream limit and describe the
  actual guarantees of classified loss, source checks, Scene validation, and downstream use.
- **R4** Apply the glTF input bounds rules to animation timestamps that the profile reads.
- **R5** Show how to import, authorize sidecars, read diagnostics, and build owned geometry.
  Provide a minimal format-writer example and record supported feature combinations.
- **R6** Measure animation space conversion before deciding whether to change its implementation.

## Planning Contract

- **KTD1** The MTL adapter owns RGB decoding. Share the missing-component rule and pass the
  appropriate numeric decoder and arity policy at each statement. The Wavefront specification
  supplies the single-component result.
- **KTD2** A diagnostic source borrows its issuing session and actual resource. A conformed line
  can issue a location whose lifetime follows that source. Reuse the existing session check and
  warning emission path. This gives primary and sidecar diagnostics one interface.
- **KTD3** The glTF adapter checks required scalar bounds during its existing accessor preflight.
  Once a backed time stream is known to increase strictly, its endpoints supply the actual
  bounds. Use the same F32 interpretation as other glTF accessor bounds, including the
  specification's exception for data-less accessors. Keep source checks scoped to input consumed
  by the importer.
- **KTD4** Keep the Scene model, its generation boundaries, and its edit transactions as the
  implementation base. Document the current checks and direct source facts. A requirement to
  reject all uninterpreted source semantics needs format-by-format coverage before it can become
  a public policy.
- **KTD5** Compare tuple conversion with the existing implementation on the same animated asset
  and workspace. Preserve scalar budget units, the numerical oracle, and control behavior.
  Use elapsed time and repeatability to decide whether the change earns its place.

## Implementation Units

| Unit | Requirement and approach | Main paths and verification |
|---|---|---|
| U1 | R1. Use the common RGB decoding rule in the OBJ adapter. | `crates/baozi-format-obj/src/mtl.rs` and `crates/baozi-format-obj/tests/materials.rs`. Compare one, two, and three components, `Ka` and `Ks`, and malformed input. |
| U2 | R2. Carry source identity through text conformance and route warnings through one location-aware interface. | `crates/baozi-import/src/{diagnostic,text_input,scope}.rs` and OBJ parser tests. Check BOM or CRLF offsets, distinct files at the same coordinate, and foreign-session rejection. |
| U3 | R3. Rename the limit and update the model, glossary, loss policy, and format guides. | `crates/baozi-import/src/{limits,config}.rs`, `docs/model/scene-ir.md`, and `CONTEXT.md`. Exercise a logical mesh whose primitives individually fit while their summed streams exceed the per-primitive cap. |
| U4 | R4. Check declared animation time bounds before dependency reads and reuse decoded endpoints. | `crates/baozi-format-gltf/src/parser/animation.rs` and `crates/baozi-format-gltf/tests/animation.rs`. Compare correct, missing, malformed, and mismatched declarations with the Validator and Assimp. Cover sparse data and F32 rounding. |
| U5 | R5. Link a compiling public-interface path from the README. Depends on U2 and U3. | `README.md`, `docs/model/scene-ir.md`, and `tools/consumers/scene`. Verify examples through the public interface including a sidecar diagnostic. |
| U6 | R6. Measure complete space conversions and localize the affected calculation. | `crates/baozi-core/src/canonical_scene/store/typed_storage/edit/space_animation.rs`. Check output bits, cubic derivatives, bounded polling, and unchanged and failed generations. |

## Verification Contract

Use Rust 1.95.0. Reproduce the reported behaviors at the current source, then run the affected
`cargo nextest` suites, workspace tests with all features, doctests, strict Clippy, and
`cargo fmt --all -- --check`. Compile and run the independent Scene consumer with its external
format fixture. Keep old and new release measurements and correctness outputs together.

## Definition of Done

The four findings have runnable regressions or corrected primary documentation. The primitive
limit has one public spelling. Examples compile against the public interface. The performance
decision is recorded with the measured workload. Superseded implementations and temporary
experiments are removed from the production tree.
