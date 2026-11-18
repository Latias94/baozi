# Keep consuming candidate completion

Disassembly of the ordinary `58f54aa9` OBJ1 Prepare identifies three actual
stack copies. The 608-byte copy carries the built geometry result, the
592-byte copy carries pending geometry and its selection evidence into
settlement, and the 584-byte copy carries the finished candidate across
scratch cleanup. These copies concern owners and descriptors.

The trial kept the candidate at the Core callsite, passed its slot to the
same consuming Operation finish and returned the accepted generation.
Rejection cleared the slot at the original failure points. Unwinding
cleared it before the operation released its state. The focused validation
passed 231 Operation, 745 Core library, 70 Import and 36 PostProcess tests.
Four existing Core skips remain. Strict affected library Clippy and
formatting passed. The first Operation build exposed old no-output field
assertions. They were migrated before the passing run.

The two reversed 32-path runs passed all semantic checks and found one
repeated regression. Values are ordinary microsecond medians.

| Memory endpoint | Reference R1 / R2 | Trial R1 / R2 |
| --- | ---: | ---: |
| OBJ1 Prepare | 25.8745 / 28.8960 | 28.2085 / 30.7290 |
| GLB32 Extract | 5.9580 / 5.5830 | 7.0835 / 7.1040 |

The GLB32 increases exceed both IQRs and one microsecond in each round.
The original diagnostic OBJ1 Prepare executes 28,471 instructions and the
trial executes 27,695. Verified `memcpy` instructions fall from 3,273 to
2,577. Both images trigger 19 code-page faults. Each trace passes the
original analytic checks with zero endpoint gaps.

The trial is withdrawn. All 22 changed paths match the accepted source,
including the 602 ordinary build inputs and 1,069 qualification inputs.
Machine-local `borrowed-completion-candidate-20261118-*` retains the owned
patch, benchmark rows, build receipts, traces and verified restoration.
