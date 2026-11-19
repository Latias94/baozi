# baozi-import

Baozi's experimental importer extension layer: format traits and descriptors,
registration and detection, typed requests and options, import sessions, dependency
resolution, Scene authoring, and bounded diagnostic, loss, and resource evidence.

Applications should use the [baozi facade](https://github.com/Latias94/baozi/blob/main/crates/baozi/README.md) for normal imports.
Format implementers use this crate's parser scopes and authoring contracts;
registry, storage, and proof mechanisms retain their internal/backend status.
Dependencies require origin-qualified resolver authority. Registering a format
does not establish Baozi maturity or authorize filesystem or network access.

Scene submission exclusively borrows attribute rows. Completed F32 scalar or
triple buffers move directly through `geometry_f32`/`geometry_f32x3` into
session-bound attribute rows with their original allocation and capacity charge.
There is no intermediate unbranded storage owner. Ordinary slices and `GeometryValueSource` readers retain
their checked borrowed paths. Reached owned fields are consumed; unvisited
fields remain in the caller's rows on error and must drop with parser scratch
before the format returns. Construct a fresh exclusive batch to reuse borrowed
rows. Final Scenes retain no input or session borrow.

Asset reads retain the actual backend, frozen authority and acquired snapshot.
`read_bytes` borrows the caller's immutable slice and source label without creating
an AssetIo or backend domain. Both lend one coherent primary view to the same
detection, parsing and Scene submission path. Borrowed acquisition counts against
primary/total byte limits without claiming an import-owned byte-buffer allocation.

Borrowed primary input grants no external dependency authority. Requests still pass
through session/role/reference admission and path normalization before policy denial.
Optional omission requires the declared Optional role and explicit loss permission.
`DependencyFailureContext::origin()` returns `DependencySourceIdentity`: Asset retains
the declaring resource's real identity; Borrowed retains its caller label and has no
authority. Actual authorized targets and acquired snapshots keep backend-qualified
identities. A borrowed label does not establish persistent byte identity.

Default reads try a strong preferred match, then declared-extension candidates, before content
fallback. `Likely` or `Certain` confirms the hinted format; `Maybe` still permits other formats'
content detection. Shared extensions retain deterministic ambiguity. Every scheduled detector runs
at most once, and a selected parser failure is terminal. Failure detection evidence contains only
actual completed calls in invocation order; success retains the actual selected outcome.
`ReadHint::from_source` borrows an `AssetPath` for the synchronous detector call.

`max_work_units` bounds combined attempted and host-observed work across detection,
parser-declared decoding/traversal, dependency-cache and resource-graph traversal, acquisition
and delegated Core work. These activities use one original work row; the former independent
work-category limits and variants are removed. Semantic quantity limits, such as attribute cells
or dependency acquisition counts, remain independent and are not summed as execution work.
Parser `charge` and `charge_batch` admit attempted work only; host-owned IO and Core actions record
completion at their own boundaries. Counts depend on actual admissions, including randomized cache
probes; they are observations of an invocation rather than stable per-file costs.
Linear parsing is admitted at actual source/record windows, without independently adjustable
total token/record quotas or a duplicate per-word byte debit. Individual line/token length
guards remain. `max_metadata_entries` bounds retained metadata and selected extras before
dependency IO; `max_lights` bounds selected light definitions. These output limits do not
count source lines or JSON containers.
Scalar callback hosts do not expose an escaping work permit. `max_live_bytes` bounds simultaneously
live import-owned input, scratch, Scene output and evidence during one invocation. Actual capacity
is admitted before allocation and checked against that envelope. Unused reservations roll back
once after their storage is destroyed. Shared storage keeps its invocation attribution until the
final owner releases its backing. Expected overflow and capacity rejections remain typed;
private counter invariant failures use native Rust panic and mutex semantics.

Each execution of an `ImportPlan` applies its own limits. Published Scenes and evidence retain
their immutable storage without retaining an operation, control observer or persistent quota
account. A plan has no retained-result count limit. Multiple completed results can together
exceed any one invocation's storage budget; aggregate application retention is outside this
contract. `resource_usage()` retains the invocation/scratch peaks, attempted and host-observed
completed work, and the original terminal cause. Parser admissions do not claim that an
arbitrary parser body completed. No full numerical report is allocated or retained; actual
dimension/value/limit details remain in typed budget failures.

`ImportRunError::Finalization` retains the original `StoreCompletionError<ImportDimension>`:
`Ledger(LedgerCause<ImportDimension>)`. The complete typed Ledger cause remains available through
the error source chain when terminal evidence could not be produced. Core generation failure and
local Ledger completion failures reject the current output while independent Scenes remain usable.

Conformed text borrows unchanged source bytes. Only actual UTF-8 replacements acquire decoded
storage; the logical decoded and line limits apply to both. `ConformedTextInput::lines()` returns
a fallible cursor advanced by `next(context)?`, with line views borrowed from the input. It owns
no complete line directory and exposes no whole-text string. Source and session lifetimes are
independent, including for dependency snapshots. Record scans poll in4096-byte blocks; safe UTF-8
conversion of each returned line has before/after checkpoints and the configured line-length bound.
Diagnostic sources preserve the real asset domain or the borrowed source's existing
session issuer through text cursors and recovery. Reusing a caller label and slice
across sessions does not make borrowed diagnostic capabilities interchangeable.
Text locations borrow that existing issuer as well. Only the issuing parse context
can consume them; equality and hashing distinguish sessions with identical coordinates.

See [format onboarding](https://github.com/Latias94/baozi/blob/main/docs/contributing/format-onboarding.md), the
[API tiers](https://github.com/Latias94/baozi/blob/main/docs/adr/0006-public-api-versioning-and-crate-stability-policy.md),
[format support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi-import/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi-import/LICENSE-APACHE), at your option.
