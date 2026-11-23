# Format diagnostics and consumer contracts

## Format semantics

The material regression at `787aa7ed` reproduces on `cd1ca2de`. A shorthand
diffuse value emits `obj.mtl_bad_color` and leaves the default white. Applying
the same missing-component rules as `Ka` and `Ks` makes `Kd 0.25` yield
`(0.25, 0.25, 0.25)`, matching the expanded RGB form. Invalid operands still
produce a warning and keep the preceding value. The fixed Assimp probe
returns `(0.25, 0, 0)` for shorthand and `(0.25, 0.25, 0.25)` for expanded RGB.
The Wavefront RGB shorthand supplies the expected value for this case.
[Wavefront MTL reference](https://github.com/mokiat/java-data-front/blob/master/documents/MTL%20Specification.txt)
· [Material regressions](../../crates/baozi-format-obj/tests/materials.rs)

All three GLBs contain a two-key translation with binary F32 times `[0, 1]`.
Assimp 6.0.6 uses the decoded times in each case. Baozi's selected profile
requires the declarations specified by glTF and checks backed values using
the F32 endpoints of the existing increasing-time traversal after sparse
substitution. The mismatch establishes a source-contract violation. The
original Baozi reader derived duration from the actual time stream.
[glTF animation specification](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#animations)
· [Animation regressions](../../crates/baozi-format-gltf/tests/animation.rs)

| Declared timestamp bounds | Khronos Validator `2.0.0-dev.3.10` | Assimp 6.0.6 | Current Baozi |
| --- | --- | --- | --- |
| `[0]` / `[1]` | 0 errors | `[0, 1]` | `[0, 1]` |
| Both absent | `ANIMATION_SAMPLER_INPUT_ACCESSOR_WITHOUT_BOUNDS` | `[0, 1]` | `InvalidAccessor`, missing bounds |
| `[42]` / `[43]` | `ACCESSOR_MIN_MISMATCH`, `ACCESSOR_ELEMENT_OUT_OF_MIN_BOUND`, `ACCESSOR_MAX_MISMATCH` | `[0, 1]` | `InvalidAccessor`, endpoint mismatch |

## Source locations and public use

The conformed line supplies the raw span, column, and originating source.
The public emitter accepts both the primary source and acquired sidecars and
checks the issuing session before invoking diagnostic details. OBJ and MTL
warnings at line 2, column 3 now carry distinct paths and exact token spans
through BOM and CRLF handling. An independent format reads a text sidecar
and emits one diagnostic with its range, location, and details using only
public interfaces.
[Text source and session tests](../../crates/baozi-import/src/scope/direct.rs)
· [Independent consumer tests](../../tools/consumers/scene/tests/external_format.rs)

The `max_attribute_streams_per_primitive` limit names the checked owner.
The regression imports two primitives with two streams each under a local
cap of two and an aggregate cap of four, then rejects a third stream on one
primitive. The Scene guide describes optional direct origins, changed-owner
validation, and consumer requirements. The examples exercise owned geometry
with a Corner UV seam and exact F64 values and a minimal no-options format.
[Limit regression](../../crates/baozi-format-gltf/tests/attribute_sets.rs)
· [Scene guide](../model/scene-ir.md)
· [Consumer examples](../../tools/consumers/scene/README.md)

## Animation space conversion

Both conversion passes reuse the signed and scaled TRS tuple computed for
the first scalar. Every scalar still uses the original action boundary.
The completed output retains identical timestamp, curve binding, key and
cubic-derivative bits and the same admitted work count. An independent
Rust 1.95.0 release probe times `convert_scene_space` after importing the
same asset. Each round uses twenty fresh processes per variant after three
warmups and reverses variant and case order in round two.

| Cubic keys per channel | Former median, rounds 1 / 2 | Current median, rounds 1 / 2 | Work actions |
| --- | ---: | ---: | ---: |
| 16 | 26.709 / 25.646 µs | 23.042 / 24.979 µs | 1,014 |
| 32,768 | 20.278 / 20.303 ms | 15.323 / 15.353 ms | 1,998,886 |

The large three-channel TRS fixture improves by about 24.4% in both rounds.
The smaller fixture's shifts fall within the interquartile spreads. The
paired probes measure Baozi conversion for this workload, which has no
equivalent stage in the maintained Assimp geometry benchmark.
[Space conversion implementation](../../crates/baozi-core/src/canonical_scene/store/typed_storage/edit/space_animation.rs)

## Smoothing membership

Two selected OBJ primitives with disjoint source vertices can still have
intersecting ordinal ranges. A paired fixture moves one small primitive's
vertex declaration across a 2,048-face grid. The former implementation
requests 214,432 B of scratch under a 131,072 B limit. Testing membership
only in the intersection brings both orders within the same storage and
4,096-action limits and preserves both sets of normals.
[Overlap regression](../../crates/baozi-postprocess/tests/normals_boundary.rs)

## Assimp comparison

Commit `a4b501ff` supplies the Baozi Rust 1.95.0 release probe with SHA-256
`9893ab1e74b0f5f44d213aef9805827062c9d85d8f26947488804de8c404e87f`.
The comparison uses the original 14 models and the F32/F64 Assimp 6.0.6
probes at `a79ff6bbce54d3e01186a918dc6374ed55317426`. Both rounds check all
110 paired outputs. Each timing median uses twenty fresh processes per
engine and path after three warmups.

| Stage | Paths | At most 1.2×, rounds 1 / 2 | At most 3×, rounds 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 19 | 27 / 27 |
| Prepare | 26 | 10 / 10 | 24 / 24 |
| Extract | 28 | 16 / 16 | 28 / 28 |
| Pipeline | 28 | 23 / 24 | 28 / 28 |
| Total | 110 | 68 / 69 | 107 / 107 |

The first three paths below exceed 3× in both rounds. Medians are in µs.

| Endpoint | Baozi, rounds 1 / 2 | Assimp, rounds 1 / 2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| Single-triangle OBJ file Prepare | 25.438 / 25.104 | 5.000 / 4.896 | 5.088 / 5.127 |
| Single-triangle OBJ memory Prepare | 27.292 / 26.417 | 5.271 / 5.354 | 5.178 / 4.934 |
| Single-facet STL memory Import | 53.521 / 45.813 | 15.917 / 14.709 | 3.363 / 3.115 |
| OBJ Grid128 memory Pipeline | 10,288.042 / 10,159.334 | 8,672.625 / 8,689.000 | 1.186 / 1.169 |
| GLB32 memory Pipeline | 313.396 / 302.667 | 190.354 / 186.000 | 1.646 / 1.627 |
| OBJ16384 memory Extract | 39.147 / 41.000 | 173.604 / 179.980 | 0.225 / 0.228 |

The failed timing paths match the preceding report's two-round exceptions.
Its Processor Trace attributed the short operations to executed instructions
and first-touch code pages around preparation and import. The animation
conversion study measures a separate operation on an animated input.
[All endpoint medians and IQRs](2026-11-23-format-diagnostics-and-consumer-contracts-lanes.csv)
· [Earlier first-call traces](2026-11-23-image-ranges-and-bounded-edits.md#first-call-processor-trace)

Peak whole-process RSS uses Darwin `/usr/bin/time -l` with three fresh
processes per engine and case.

| Memory Pipeline case | Baozi median B | Assimp median B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ 16,384 repeated faces | 12,582,912 | 26,869,760 | 0.468 |
| OBJ Grid128 | 29,163,520 | 38,076,416 | 0.766 |
| GLB32 shared geometry | 4,866,048 | 3,031,040 | 1.605 |
| PLY F64 neighbors | 3,768,320 | 4,489,216 | 0.839 |
| STL 1,024 repeated facets | 3,817,472 | 2,834,432 | 1.347 |

## Import policy row trial

The trial emits the 37 initial Import policies directly into the final
ledger rows. It removes the intermediate array and its traversal while
keeping the same numeric roles, live budgets, error labels, and allocation
ownership. All 753 affected Operation and Import tests and strict Clippy
pass. Two rounds cover 48 original paths each and reverse the order of the
two Baozi variants. All original model and precision checks pass.

| Single-facet STL memory Import | Round 1 median / IQR, µs | Round 2 median / IQR, µs |
| --- | ---: | ---: |
| Accepted Baozi | 46.271 / 16.125 | 50.834 / 17.146 |
| Trial Baozi | 45.750 / 17.187 | 46.167 / 8.323 |
| Assimp in the trial rounds | 14.042 / 3.166 | 14.084 / 4.396 |

No path moves past both Baozi IQRs and its timing floor in the same direction
in both rounds. Processor Trace observes 3,188 versus 2,475 instructions in
the policy startup subtree and one first-mapped constant page in both builds.
The subsequent session observes 48,535 versus 48,571 instructions and 37
versus 36 first-mapped main-image code pages. The two captured workers pass
their output checks, match their loaded image UUIDs, and contain zero gaps
in the counted ranges. The patch is retired and all 601 release inputs match
the accepted source again. Raw receipts use the `direct-policy-rows-20261123`
prefix under `target/review/format-depth-execution`.

## Verification

The workspace all-feature suite passed 3,158 tests with six skipped and
31 doctests passed. The independent Scene, Assets, glTF conformance, and
Render WGPU suites passed 11, 189, 8, and 55 tests, respectively. The latter
three skipped 1, 1, and 32 tests. The fuzz library passed 16 tests and all
fuzz binaries compiled. The diagnostics, owned mesh, and minimal format
examples ran successfully. Strict workspace and Scene consumer Clippy and
formatting checks passed. Offline rehearsal ran 12 consumer configurations
and nine external-format tests from ten archives, and compared all 616
Rust members byte for byte with their sources.
[Implementation plan](../plans/2026-11-23-format-diagnostics-and-consumer-contracts-plan.md)
