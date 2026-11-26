# Parser Dependencies

Choose parsing and codec dependencies for the formats they already implement. Evaluate supported
input profiles, maintenance, licensing, MSRV, and WASM portability. The runtime library graph is
checked with `cargo deny` and the workspace's native and WASM gates.

A format adapter owns schema and dialect handling. The adapter reads admitted input through
`ImportContext`, checks source-derived counts before reserve, and returns an owned `Scene`.
Document any extension or data loss and exercise malformed input and resource limits with tests.
[Format onboarding](../contributing/format-onboarding.md) · [Parser boundaries](../security/parser-threat-model.md)
