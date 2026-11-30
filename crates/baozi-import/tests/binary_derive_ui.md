Derives a reader for a named struct. Fields are read in declaration order.

The default byte order is little-endian. A struct or field can override it with
`endian = "be"` or `endian = "le"`. Nested records inherit the current byte order
unless they choose their own. `magic = b"..."` checks an exact byte prefix.

`count = field, max = expression` reads a `Vec<T>` of the declared length, bounded
by the supplied maximum and the reader's shared byte budget. `fixed_str` reads a
NUL-terminated string from a field of the specified width, consuming its padding.
The encoding defaults to UTF-8. `gbk` and `shift_jis` are also supported. Malformed
text is rejected. `skip` consumes reserved bytes and supplies the field's default
value. `assert` checks an expression after reading the field, and may reference
it or any previous field. Lengths, counts, and maxima must fit `usize`.

The derive finds `baozi-import` or the `baozi` facade, including renamed
dependencies. `#[baozi(crate = some::path)]` overrides discovery with the path
to the import crate. Configure the reader with the import context's byte budget
and cancellation token when running a format plugin.

```
use baozi_import::util::{BinaryRead, binary::BinaryReader};

#[derive(BinaryRead)]
#[baozi(magic = b"EX", endian = "be")]
struct Example {
    #[baozi(assert = count != 0)]
    count: u8,
    #[baozi(count = count, max = 8)]
    positions: Vec<[i16; 3]>,
}

let record = Example::read_from(&mut BinaryReader::new(b"EX\x01\0\x02\0\x03\0\x04"))?;
assert_eq!(record.count, 1);
assert_eq!(record.positions, [[2, 3, 4]]);
# Ok::<(), baozi_import::ImportError>(())
```

Tuple structs do not have named fields.

```compile_fail
use baozi_import::util::BinaryRead;
#[derive(BinaryRead)]
struct Bad(u32);
```

An array count must name a previously read field.

```compile_fail
use baozi_import::util::BinaryRead;
#[derive(BinaryRead)]
struct Bad {
    #[baozi(count = count, max = 4)]
    values: Vec<u16>,
    count: u8,
}
```

A counted array always requires a maximum.

```compile_fail
use baozi_import::util::BinaryRead;
#[derive(BinaryRead)]
struct Bad {
    count: u8,
    #[baozi(count = count)]
    values: Vec<u16>,
}
```

An array maximum without a count has no effect and is rejected.

```compile_fail
use baozi_import::util::BinaryRead;
#[derive(BinaryRead)]
struct Bad {
    #[baozi(max = 4)]
    value: u16,
}
```

Each field can use only one read strategy.

```compile_fail
use baozi_import::util::BinaryRead;
#[derive(BinaryRead)]
struct Bad {
    #[baozi(fixed_str = 8, skip = 4)]
    value: String,
}
```

Settings are not silently overwritten.

```compile_fail
use baozi_import::util::BinaryRead;
#[derive(BinaryRead)]
#[baozi(endian = "little")]
struct Bad {
    value: u16,
}
```

```compile_fail
use baozi_import::util::BinaryRead;
#[derive(BinaryRead)]
struct Bad {
    #[baozi(endian = "be", endian = "le")]
    value: u16,
}
```

An encoding is valid only on a fixed-width string.

```compile_fail
use baozi_import::util::BinaryRead;
#[derive(BinaryRead)]
struct Bad {
    #[baozi(encoding = "gbk")]
    value: u16,
}
```

```compile_fail
use baozi_import::util::BinaryRead;
#[derive(BinaryRead)]
struct Bad {
    #[baozi(fixed_str = 8, encoding = "utf16")]
    value: String,
}
```
