# baozi-session

Transactional authoring for Baozi Recipe v1. Apply typed edits with an expected
head, inspect revisions, manage checkpoints, or build and read content-addressed
artifacts through one synchronous API.

`MemoryStore` works without a filesystem, including on `wasm32-unknown-unknown`.
Enable `fs` for the native `FsStore`. Format plugins and image codecs are supplied
by a `SessionHost`. The `baozi` facade provides `BaoziSessionHost` with its `session`
feature, using the format and codec features enabled by the consumer.

```rust
use baozi_session::{MemoryStore, Session, SessionControl};

let session = Session::new(MemoryStore::new());
let head = session.head(&SessionControl::default())?;
assert_eq!(head.commit_seq, 0);
# Ok::<(), baozi_session::SessionError>(())
```

Mutations require a request ID. Retry an interrupted request with the same ID
and intent to recover its receipt. Pass the returned head to subsequent edits
for compare-and-swap concurrency. External output delivery has its own status
and can be retried separately after a commit.

When restoring or cloning a session backup, use `recover` with recreation to
assign a new store instance ID before using the copy. Clients must then refresh
their expected heads and artifact references.
