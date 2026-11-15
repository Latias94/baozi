# A synchronous host need not register its work ownership twice

A new bounded source audit identifies one complete structural candidate: replace the ledger-wide
producer registry with work owned by its actual synchronous host. Current formats receive concrete
services and typed input callbacks, without an active `ActionHost`, `WorkFrame` or consuming finish
capability. All four real producer-admission sites are inside Operation. The host owns the client
call and already exclusively borrows the invocation's actual work rows.

The existing movable frame stores positions, remaining amounts and active/faulted state while
the ledger separately stores `producer_open` and row `pending_consumed`. The retained numerical
factory additionally lends its actual row while maintaining that global transfer protocol.
Callback-local observed actions, Copy actions, event actions and retained factories can instead
own their actual remaining amount or unfinished event state. No inspected supported consumer
requires two independent work owners of the same active invocation or completion after its
lexical host returns. This is a source-supported candidate, not a compiler-verified design.

The [implementation plan](../plans/2026-11-16-host-local-work-admission-plan.md) requires all four
sites to migrate before deleting the global protocol. It preserves forecasts, real pre-effect
admission, completed prefixes, policy tightening, unmatched-event rejection, unwind ownership,
first cause, final control and transactional edits. An outer parser Result alone cannot preserve
ignored service failures. Physical storage remains independently attributed to actual backing
and its last alias. No second ledger, trusted format, no-budget mode or stable-policy shortcut
is proposed.

For the original uncolored STL1 geometry slice, the static source count is six measurement
actions, 27 ordinary retention actions and four numerical factory actions: 37 in this slice,
not a complete Import total. Two bounded source callbacks read nine Position and three Face-Normal
scalars, each checked finite once before final append. Final geometry has seven nonempty Vec
backings and three shared owner headers. The action/frame path allocates no heap per action;
deleting the producer protocol therefore has no claimed per-action allocation saving.

Assimp 6.0.6 uses an actual partially owned `aiScene` and exception handling around its format
call; binary STL writes final fields directly without a separately publishable work producer.
This supports using the real synchronous owner as the completion boundary. It does not supply
Baozi's budgets, precise typed rejection, cancellation, source facts or failed-edit atomicity.
Assimp also copies input, repeats face normals per vertex and writes explicit indices; those
particular intermediates are already absent from current Baozi.

The independent GLB reader finds no new complete representation deletion. GLB32 produces 768 F32
attribute scalars and 96 U32 indices through 128 bounded source reads. Assimp retains a DOM, typed
Asset and remapping before per-primitive final allocation. Baozi's remaining normalized-to-authoring
descriptor bridge covers 32 primitives and 96 attributes. A subsequent
[single-interval observation](2026-11-16-gltf-descriptor-bridge-cost.md) measures 7.667/7.729 us
inside complete diagnostic GLB32 Imports of 277.5835/289.6875 us. All 92 calls and two ordinary
controls preserve original outputs. This interval does not explain their principal cost, and
its values cannot be subtracted from ordinary-binary results. No descriptor rewrite is selected.

Both readers inspected current dirty source over `36f0557`, including compact Import observations,
and local Assimp commit `a79ff6bbce54d3e01186a918dc6374ed55317426`. They ran no builds, tests or
measurements and changed only their machine-local reports. All principal source hashes were
rechecked. Both agents completed and were closed before ordinary collection. The full reports
are `.git/baozi-review/format-depth-execution/direct-execution-protocol-root-20261116-followup.md`
and `gltf-assimp-representation-root-20261116-followup.md` in that same directory.

Neither audit establishes that this protocol explains the remaining small-model latency, that
Rust is slower than C++, or that parallelism would improve a one-triangle import. The current
compact-result module finishes qualification and same-method comparison at `850527be`, with no
repeated paired gain or regression. The host-local producer migration remains the next structural
unit, without a principal speed prediction. The parent goal remains active.
