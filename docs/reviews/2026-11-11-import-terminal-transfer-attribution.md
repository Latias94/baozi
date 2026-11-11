# Price the current import terminal receiver transfer

KTD49 does not start a runtime replacement. Bounded linked inspection finds a
real 7,608-byte transfer into the consuming `ImportSessionData::finish` receiver,
but a current-source diagnostic places its enclosing caller residual at only
0.293–0.375 us. Most terminal time belongs to the actual `finish_scene` operation.
This evidence does not justify a receiver/owner migration as a response to the
remaining import gap. Accepted runtime remains `ec1ab0e`; U9 remains open.

## Ownership premise

Independent review verifies the accepted ordinary worker's SHA-256
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`
and its relevant current-source inputs. Actual linked vtables and copies give
`ImportSessionData` 7,608 bytes, `ImportReport` 4,824 bytes and `ImportFailure`
2,752 bytes. The success report already exceeds the failure object; moving only
failure ownership cannot remove the public result's success-sized capacity.

The current `run_import_session` and `finish` frames are 56,880 and 35,280 bytes,
including register saves. They coexist at the finish call. These are layout facts,
not the complete stack high-water mark or a removable-byte budget. The ordinary
caller copies 7,608 bytes immediately before that call. Keeping session state in
its existing outer lexical owner and borrowing it during terminal assembly is
possible, taking only the selected terminal fields. It needs no boxed root,
mapped public error, new backing, changed failure priority or second runtime.

The numerical root is already owned outside its loans. Moving it into the
current admitted state cell would introduce self-borrow/address-identity and
terminal-release problems. That is not the proposed narrow receiver change.
The full read-only assessment remains machine-local at
`.git/baozi-review/format-depth-execution/import-frame-owner-feasibility.md`;
its agent is closed.

## Current-source locating measurement

One isolated session file adds fixed diagnostic spans around existing work:
`stage` through `into_finish`, the entire caller `data.finish(...)` expression
starting before receiver/argument evaluation, and its nested `finish_scene` and
report-assembly branches. The complete first public import remains active. Only
diagnostic clocks and fixed thread-local storage are primed; no library operation
or Scene is reused or prewarmed. The diagnostic emits once after the named spans.

STL1 and GLB1 memory imports each run three discarded fresh warmups and 20 retained
fresh children. All 46 children pass the existing semantic, precision and source
checks. No Cargo, test, profiler or other timing runs concurrently. The clock
floor median is zero at the approximately 42 ns clock resolution; this does not
make individual timers free.

Values are median microseconds, with IQR in parentheses:

| Existing envelope | STL1 | GLB1 |
| --- | ---: | ---: |
| Stage through `into_finish` | 1.417 (0.219) | 1.459 (0.344) |
| Complete caller `data.finish(...)` | 13.438 (2.990) | 13.208 (6.595) |
| Nested real `finish_scene` | 12.500 (2.615) | 12.250 (6.522) |
| Report assembly | 0.667 (0.250) | 0.583 (0.188) |
| Per-child caller residual | 0.293 (0.083) | 0.375 (0.094) |

The residual is computed within each child by subtracting the two nested spans
from its complete finish expression. It includes aggregate moves, entry/exit,
destruction, setup and timer overhead; it is not a standalone `memcpy` price.
Medians of children need not add to the median parent. The actual terminal
ownership/control/publication work is not removable receiver overhead.

Instrumentation changes code layout. These spans do not bound a future
compiler's changed prologue or establish a stack/fault improvement from borrowing.
They also do not qualify an ordinary endpoint gain. On the priced transfer alone,
the opportunity is too narrow to start the proposed migration. A different
current-source causal witness would be required to reopen it.

## Identity and cleanup

The diagnostic uses the same absolute isolated source directory, Rust 1.95, O3,
ThinLTO, one codegen unit, System and unwind behavior. Its frozen worker SHA-256 is
`ae402ae15d8ebc7ed82f9ed645f2bc38d37a84f7c6e36310692026ab981383f6`.
Exact source delta, build manifest, all raw child outputs, summary and decision
use `target/review/format-depth-execution/import-terminal-attribution-*`.

The single owned diagnostic file is restored and all 1,666 accepted input hashes
match. Main runtime is untouched. No candidate, new behavior tests, package/RSS
campaign or complete timing matrix is built for this rejected opportunity. The
accepted complete checkpoint still has the same 41 repeated timing breaches and
five passing selected RSS observations.
