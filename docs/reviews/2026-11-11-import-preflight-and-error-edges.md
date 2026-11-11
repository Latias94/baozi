# Bounded import preflight and error-edge follow-up

Two independent read-only reviews of KTD29 do not justify another runtime experiment at
these seams. No production code, tests or compiler settings change as a result. The current
accepted runtime is `ae389ea`; the active timing target is still incomplete.

## Sparse source preflight

Source `validate_sparse_attribute` and central retained-table validation both check sparse
index bounds and strict order. The source scan establishes detailed source-coordinate errors
before retained admission and writes; the central loop checks actual stored indices, tuple
shape and pool coverage. Moving the source scan into each retained writer changes failure
order. A later attribute's invalid index presently wins over an earlier attribute's NaN that
would fail during float writing. It also moves the budget/cancellation boundary past planning
and admission. Keeping an equivalent pre-write scan would leave the algorithm in place.

More decisively for this task, none of the four production importers submits sparse canonical
geometry attributes. glTF decodes those streams into dense authoring values. The external
consumer has a positive sparse example, but this is not an affected performance lane.
Do not instrument or rewrite that loop to explain current U9 timings. If a real affected
import later reaches it, first measure one enclosing source-loop span and its actual index count.

The small constructor-owned appearance predicates are a separate possible simplification,
not a removed value loop or a priced response to the gap. No additional proof/staging model
is introduced here.

## Private error conversion

The second review verifies the final source hashes and ordinary binary
`b5c358b19aea1163bc46493ad78617e098620e2dc2329924ff6b4e86f3920e3d`, then inspects bounded
linked ranges rather than counting repeated source wrappers.

| Actual linked site | Finding |
| --- | --- |
| `poll_boundary` at `0x100358bc8` | Its host-error variants converge on one 100-byte conversion tail; successful execution skips it. Most of the enclosing 1,596-byte span is real invocation/checkpoint/guard work. |
| `parse_selected` at `0x10035b240` | The missing-selected-entry error leaf is 36 bytes. Other failures partially share tails, and success bypasses their construction. The conspicuous 352/352/496-byte copies belong to limits handling, not error assembly. |

These leaves share existing 16 KiB code pages with mandatory successful code. Neither inspected
point establishes a substantial duplicate success-executed error body or an extra required
error-only page. Helper symbols disappearing under ThinLTO alone would not prove complete
sharing; the decision depends on actual branches and their addresses.

Do not start another private cold-helper experiment from these findings. Reopening this narrow
question needs an address-bounded witness of substantial equivalent blocks and their successful
execution or additional required page coverage, excluding limits, guards and destruction.
Even a future static reduction would still need ordinary latency qualification. The earlier
public mapped-error and postprocess debt-checkpoint experiments remain rejected.

The complete source/linked reports are machine-local under
`.git/baozi-review/format-depth-execution/import-{preflight,error-edge}-followup.md`.
Both reviewers are closed. They ran no Cargo, tests, native sampling or benchmark.
