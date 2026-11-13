# Count the current import transition work

This count-only audit checks whether the current import gap is caused by a
repeated transition protocol that can be deleted. It instruments an isolated
copy of the accepted source at `b0cad8c` and records actual calls during fresh
memory imports. It does not measure latency, replace the ordinary comparison,
or change production code.

The counters cover operation region entries, control polls, progress reports,
parser budget admissions, ordinary actions, retained-storage builder actions,
retained factories, ordinary reservations, semantic-byte charges, and the
arity of parser budget batches. The counter module and call sites exist only in
the diagnostic source copy. Every observation still passes the consumer's
existing semantic and precision checks, and each case has the same counts in
five fresh processes.

## Observed counts

The following counts are per one successful memory import. The full table is in
[the CSV](2026-11-14-transition-counts.csv).

| Case | Root regions | Service regions | Control polls | Progress reports | Parser charge batches | Singleton charges | Grouped charges | Operation actions | Builder actions | Retained factories | Ordinary reserves | Semantic-byte charges |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| STL1 | 26 | 15 | 147 | 6 | 9 | 2 | 7 | 106 | 73 | 12 | 20 | 13 |
| STL1024 | 26 | 19 | 207 | 6 | 14 | 2 | 12 | 106 | 266 | 12 | 24 | 13 |
| OBJ1 | 26 | 30 | 203 | 6 | 83 | 37 | 46 | 116 | 94 | 13 | 35 | 14 |
| OBJ16384 | 26 | 82 | 619 | 6 | 149,835 | 34,753 | 115,082 | 116 | 18,016 | 13 | 87 | 14 |
| Grid128 OBJ | 26 | 122 | 4,014 | 6 | 451,057 | 185,582 | 265,475 | 116 | 234,352 | 15 | 127 | 16 |
| GLB1 | 26 | 110 | 356 | 6 | 541 | 312 | 229 | 232 | 259 | 14 | 78 | 15 |
| GLB32 | 26 | 181 | 711 | 6 | 3,207 | 2,296 | 911 | 2,340 | 973 | 138 | 149 | 139 |
| PLY1 | 26 | 31 | 195 | 6 | 110 | 37 | 73 | 90 | 69 | 12 | 36 | 13 |
| PLY F64 | 26 | 31 | 195 | 6 | 110 | 37 | 73 | 90 | 72 | 12 | 36 | 13 |

`Root regions` are the existing root/service/exclusive invocation policy entries;
the three policy kinds are also exported in the raw diagnostic, and ordinary
imports have no exclusive entries. `Parser charge batches` counts calls to the
existing `ParseContext::charge_batch`; a singleton charge is a batch of one
dimension. A grouped charge may still carry only one semantic work class with
an amount greater than one, so arity is evidence about call shape, not a proof
that all grouped calls combine independent obligations.

## What the numbers establish

The small STL path has a real fixed transition envelope: 26 root entries, 147
control polls, 106 operation actions, 73 builder actions, 12 retained factories,
20 ordinary reservations and 13 semantic-byte charges. These counts remain
almost unchanged when the STL payload grows to 1,024 facets; only builder work
grows from 73 to 266. This matches the earlier accepted bounded geometry write:
the large STL cost is payload work, while the one-face gap includes distributed
construction, account, control and executable working-set cost. There is no
count evidence for a missing worker thread or an asynchronous queue.

The large OBJ and Grid128 cases have a different cause. Parser admissions reach
149,835 and 451,057 calls, with 34,753 and 185,582 singleton batches. Builder
actions reach 18,016 and 234,352. This is format work and destination work that
scale with the input. It is consistent with the existing native CPU evidence:
OBJ text conformance, line/token processing, index resolution and parser service
calls dominate the warmed format path. It does not justify deleting budgets or
cancellation at every item; those calls carry real work and resource limits.

The GLB cases show a third shape. GLB1 enters 110 service regions, performs 541
parser charge batches, 232 operation actions and 14 retained factories. GLB32
reaches 181 service regions, 3,207 parser charges, 2,340 operation actions and
138 retained factories. The cost grows with real primitives and retained output;
it is not explained by the fixed STL session envelope.

The counts also reject another broad cleanup. A lower count would be useful only
if the corresponding obligation could move to a real enclosing boundary without
losing first-failure ordering, cancellation, physical lifetime or budget precision.
The existing short selection-loan experiment already showed that merely extending
one borrow does not move the endpoint. The current evidence supports a format-local
batching question for high-frequency OBJ charge sites, while keeping the common
ledger and control authority intact.

## Decision and next experiment

Keep account binding, physical storage ownership, central validation and terminal
evidence while their actual obligations remain. Keep the current fixed session
protocol; its count is useful evidence but not a measured removable-time budget.

The next bounded source question is OBJ-specific: can a small set of existing
numeric record admissions use `charge_batch` at the record boundary while
preserving the exact resource accounting and rejection order? This must be
measured against the current OBJ import paths and must not be presented as a
common Rust optimization or a parser rewrite. The prior rejected direct-cursor
and inline experiments remain rejected; this audit does not reopen them.

Diagnostic identity:

- Source revision: `b0cad8c`.
- Diagnostic binary SHA-256: `f86207e48d60c2d0491be205e6186f46beb88d688485ebe868d38ddd7450d5c2`.
- Rust 1.95 release, ThinLTO, one codegen unit, System allocator and unwinding.
- Nine cases, five fresh processes per case, no timing qualification and no
  concurrent Cargo or sampler.

Raw manifests, overlay and observations are under
`target/review/format-depth-execution/current-transition-counts-*`.
