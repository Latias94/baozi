A layout requires `repr(C)`.

```compile_fail
#[derive(baozi_eval::VertexLayout)]
struct Vertex { #[baozi(position)] xyz: [f32; 3] }
```

Additional representation modifiers are unsupported, even when they leave the size unchanged.

```compile_fail
#[repr(C, align(4))]
#[derive(baozi_eval::VertexLayout)]
struct Vertex { #[baozi(position)] xyz: [f32; 3] }
```

Tuple structs have no named fields.

```compile_fail
#[repr(C)]
#[derive(baozi_eval::VertexLayout)]
struct Vertex(#[baozi(position)] [f32; 3]);
```

Generic structs are unsupported even when the type parameter does not affect the field layout.

```compile_fail
trait Array { type Position; }
#[repr(C)]
#[derive(baozi_eval::VertexLayout)]
struct Vertex<T: Array<Position = [f32; 3]>> { #[baozi(position)] xyz: T::Position }
```

A layout must contain at least one field.

```compile_fail
#[repr(C)]
#[derive(baozi_eval::VertexLayout)]
struct Vertex {}
```

Every field requires a semantic.

```compile_fail
#[repr(C)]
#[derive(baozi_eval::VertexLayout)]
struct Vertex { xyz: [f32; 3] }
```

A field type must match an encoding exactly, even when another type has the same byte size.

```compile_fail,E0599
#[repr(C)]
#[derive(baozi_eval::VertexLayout)]
struct Vertex { #[baozi(position)] xyz: [u32; 3] }
```

Unknown semantics are rejected.

```compile_fail
#[repr(C)]
#[derive(baozi_eval::VertexLayout)]
struct Vertex { #[baozi(positions)] xyz: [f32; 3] }
```

Each semantic and set pair may appear only once, regardless of encoding.

```compile_fail
#[repr(C)]
#[derive(baozi_eval::VertexLayout)]
struct Vertex {
    #[baozi(color)] rgba: [f32; 4],
    #[baozi(color(0))] rgba8: [u8; 4],
}
```

Singleton semantics do not accept set indices.

```compile_fail
#[repr(C)]
#[derive(baozi_eval::VertexLayout)]
struct Vertex { #[baozi(position(0))] xyz: [f32; 3] }
```

Channel indices must fit in `u32`.

```compile_fail
#[repr(C)]
#[derive(baozi_eval::VertexLayout)]
struct Vertex { #[baozi(uv(4294967296))] uv: [f32; 2] }
```
