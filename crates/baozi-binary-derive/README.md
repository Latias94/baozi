# baozi-binary-derive

Derives ordered, endian-aware, bounded binary readers for named Rust structs.
Enable `binary-derive` on `baozi-import` or `baozi` and import `BinaryRead` from
the import crate's `util` module. Projects normally do not need a direct
dependency on this proc-macro crate.

The generated reader checks magic bytes and assertions, decodes fixed-width
strings, and applies both a format-specific count cap and the reader's shared
byte budget before reading a variable-length array.

Licensed under either Apache-2.0 or MIT, at your option.
