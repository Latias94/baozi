# Parser and Asset IO Boundaries

Assets may contain malformed counts, out-of-range indices, cyclic node graphs, invalid numbers,
unsupported extensions or unwanted external references. Baozi checks structural limits and scene
invariants across both import modes. Built-in importers check their source byte ranges and use
fallible reservations for file-controlled arrays. Default limits bound resource bytes, file counts,
geometry and scene depth. Set `ImportLimits` to fit the caller's assets.
Formats also use the configured total-byte ceiling to bound selected expansions independently
of input bytes. Examples include glTF decoded geometry, PLY strip attributes, and OBJ group names
copied across draw batches. glTF copied and inline image payloads also count toward the total
resource budget.

`AssetIo` supplies the primary asset and resolves sidecars. `FsAssetIo` defaults to `SameRoot`.
It checks lexical paths and canonical targets on a stable directory tree. `Deny` disables sidecars.
`Unrestricted` permits host paths. The filesystem implementation uses separate canonicalization,
metadata and open calls. Concurrent directory or link replacement can race those checks. For
untrusted directory trees that can be changed during import, use application-controlled memory or
a custom backend with the required confinement guarantees.

`ZipAssetIo` exposes a separate namespace and never extracts files onto the host. It bounds the
number of directory records, rejects invalid and duplicate normalized paths, and checks decoded
length and CRC before caching file bytes. The aggregate limit covers the archive backing and its
cached output. A seekable backing must remain stable while the adapter is in use.

Cancellation is cooperative. A blocking IO backend controls when a read or seek returns. A plugin
executes as Rust code in the calling process and is trusted by the application. Supply only
trusted plugins, or isolate code in a process with the bounds required by the application.

Fuzzing, differential tests and real-asset rendering exercise the public paths.
[CI](../contributing/ci.md) · [Fuzzing](../contributing/fuzzing.md)
