# `baozi-model`

Headless pure-Rust procedural 3D modeling kernel and canonical `Recipe` v1 compiler for Baozi.

`baozi-model` compiles bounded, deterministic hard-surface geometry graphs (2D profiles with holes and corner bevels, arena half-edge `PolyMesh` solids, named coordinate sockets, semantic selectors, optional manifold CSG with leaf provenance preservation, and Kitbash assembly references) directly into `baozi_core::Scene`.

## Feature Flags

- `default = []`: Pure-Rust polygonal modeling kernel, `Profile2D` with `earcut` hole triangulation, analytical primitives and `ChamferedBox`, named sockets, semantic selectors, canonical JSON `Recipe` v1, and `baozi_core::Scene` lowering with zero CSG dependencies.
- `csg`: Enables exact/robust manifold boolean operations via `manifold-rust` (`default-features = false`, zero Rayon, `#![forbid(unsafe_code)]` in `baozi-model`) with `MeshGL64` (`f64`) leaf provenance preservation.

## License

Dual-licensed under either `MIT` or `Apache-2.0` at your option. See `LICENSE-MIT` and `LICENSE-APACHE`.
