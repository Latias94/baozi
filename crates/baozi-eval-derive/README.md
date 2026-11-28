# baozi-eval-derive

This proc macro implements `#[derive(VertexLayout)]`. Enable `baozi-eval/derive` or the
facade's `eval-derive` feature to use it. The derived layout checks the byte offsets and
stride of a named `#[repr(C)]` record at compile time.

[Layout and field encodings](https://docs.rs/baozi-eval/latest/baozi_eval/derive.VertexLayout.html)

Licensed under MIT or Apache-2.0.
