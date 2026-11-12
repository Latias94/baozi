# Remove duplicated private OBJ token offsets

Base is `c924804`. A private Token already holds its borrowed source string and a checked
one-based byte column. Its start is column minus one, and its end is that start plus the string
length. The private scanner obtains all three from the same original range. Keeping independent
start/end fields adds no source fact or product capability.

Delete those two fields and derive the range only for the two textual-name/recovery consumers.
Numeric records retain the same original byte-column field. The scanner's checked u32 conversion,
source slices, comments, grammar, record-shape selection, sixty-four-token batches, work admissions,
cancellation and lifetime remain. No unsafe conversion, extra validity check, token backend,
compatibility interface or public API is added. On this 64-bit target the private descriptor
shrinks from forty to twenty-four bytes. This is a representation reduction, not a speed result.

All 195 OBJ tests, strict all-target/all-feature OBJ Clippy and workspace formatting pass. Existing
wide/Unicode/name/comment/recovery/source-coordinate tests execute the actual importer. The
candidate binary SHA-256 is
`badf6e4fe028064fb7e8d16de369e4525131fcd1409fb284532e017fe85e2acb`; reference is
`bfc62d0c80c7fd7f841d025f429b3064cdfab22025f960ec2c5d702637ff25be`.

The same absolute source path, release/ThinLTO/codegen-one/System/unwind flags, complete original
clocks/output/precision and two twenty-fresh-child affected55 comparisons remain. All semantic
checks pass. There are zero repeated separated gains and zero repeated separated losses.
Candidate paths above1.2x are32/55 and36/55; these thresholds do not qualify an improvement.
The [110-row export](2026-11-12-obj-token-coordinates-lanes.csv) preserves medians, IQRs and deltas.

Retain this smaller single representation because it removes two copies of derivable state and
reduces token backing requirements without adding another execution path. No elapsed-time gain,
full110 result or RSS result is claimed for this cleanup. The latest complete qualification is
still the preceding document-scan-batch source; the next integrated architecture cut must obtain
its own full qualification. Local receipts use `obj-token-coordinates-*` under the existing
`target/review/format-depth-execution/` directory. The overall1.2x goal remains active.
