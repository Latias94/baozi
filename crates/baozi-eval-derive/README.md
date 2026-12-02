# baozi-eval-derive

This proc macro implements `#[derive(VertexLayout)]`. Enable `baozi-eval/derive` or the
facade's `eval-derive` feature to use it. The derived layout checks the byte offsets and
stride of a named `#[repr(C)]` record at compile time.

Automatic discovery looks for `baozi-eval` and `baozi` in normal dependencies before
checking development dependencies. Within each kind, unconditional dependencies
take priority over matching target tables. At the same priority, `baozi-eval` wins
over `baozi`. Discovery uses the consumer's alias for renamed dependencies,
including workspace-inherited ones.

Optional dependencies require the corresponding `CARGO_FEATURE_*` variable
for the alias. Target predicates are matched against `CARGO_CFG_*` and named
targets against `TARGET`. If the relevant build environment is unavailable,
use an explicit crate path.

Use `#[baozi(crate = baozi::eval)]` to select the facade explicitly.

```rust
#[repr(C)]
#[derive(baozi::eval::VertexLayout)]
#[baozi(crate = baozi::eval)]
struct Vertex {
    #[baozi(position)]
    position: [f32; 3],
}
```

When using another re-export, selecting a target-specific alias, or building without
Cargo, supply the path to the module that exposes Baozi's `pack` API.

[Layout and field encodings](https://docs.rs/baozi-eval/latest/baozi_eval/derive.VertexLayout.html)

Licensed under MIT or Apache-2.0.
