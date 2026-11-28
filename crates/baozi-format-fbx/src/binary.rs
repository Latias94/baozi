use std::borrow::Cow;

use baozi_import::{ImportContext, ImportError, try_reserve_exact};
use flate2::{Decompress, FlushDecompress, Status};

use crate::invalid;
use crate::tree::{
    Array, ArrayEncoding, FbxNode, FbxProperty, Parsed, check_depth, check_version, push,
};

pub(crate) const MAGIC: &[u8] = b"Kaydara FBX Binary  \0\x1A\0";
const ENDIAN_OFFSET: usize = MAGIC.len() - 1;
const INFLATED_BYTES: &str = "FBX inflated array bytes";

pub(crate) fn has_magic(source: &[u8]) -> bool {
    source.starts_with(&MAGIC[..ENDIAN_OFFSET]) && matches!(source.get(ENDIAN_OFFSET), Some(0 | 1))
}

pub(crate) fn parse<'a>(
    source: &'a [u8],
    context: &ImportContext<'_>,
) -> Result<Parsed<'a>, ImportError> {
    parse_tree(source, context, true)
}

/// Validates record and property spans without inflating compressed arrays.
pub(crate) fn parse_metadata<'a>(
    source: &'a [u8],
    context: &ImportContext<'_>,
) -> Result<Parsed<'a>, ImportError> {
    parse_tree(source, context, false)
}

fn parse_tree<'a>(
    source: &'a [u8],
    context: &ImportContext<'_>,
    inflate_arrays: bool,
) -> Result<Parsed<'a>, ImportError> {
    context.check_cancelled()?;
    if !has_magic(source) {
        return Err(invalid("invalid FBX binary signature"));
    }
    let mut reader = Reader {
        remaining: &source[MAGIC.len()..],
        offset: MAGIC.len(),
        wide: false,
        big_endian: source[ENDIAN_OFFSET] == 1,
        inflate_arrays,
    };
    let version = reader.u32()?;
    check_version(version)?;
    reader.wide = version >= 7500;
    // The root terminator separates the node tree from the exporter-specific footer.
    let nodes = reader.nodes(1, context)?;
    Ok(Parsed { version, nodes })
}

struct Reader<'a> {
    remaining: &'a [u8],
    offset: usize,
    wide: bool,
    big_endian: bool,
    inflate_arrays: bool,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], ImportError> {
        let (bytes, rest) = self
            .remaining
            .split_at_checked(length)
            .ok_or_else(|| invalid(format_args!("truncated FBX record at byte {}", self.offset)))?;
        self.remaining = rest;
        self.offset += length;
        Ok(bytes)
    }

    fn scope(&mut self, length: u64) -> Result<Self, ImportError> {
        let offset = self.offset;
        let remaining = self.take(size(length)?)?;
        Ok(Self {
            offset,
            remaining,
            ..*self
        })
    }

    fn byte(&mut self) -> Result<u8, ImportError> {
        Ok(self.take(1)?[0])
    }

    fn word<const N: usize>(&mut self) -> Result<[u8; N], ImportError> {
        let mut bytes = [0; N];
        bytes.copy_from_slice(self.take(N)?);
        if self.big_endian {
            bytes.reverse();
        }
        Ok(bytes)
    }

    fn u32(&mut self) -> Result<u32, ImportError> {
        Ok(u32::from_le_bytes(self.word()?))
    }

    fn record_word(&mut self) -> Result<u64, ImportError> {
        if self.wide {
            Ok(u64::from_le_bytes(self.word()?))
        } else {
            Ok(u64::from(self.u32()?))
        }
    }

    fn length_prefixed_bytes(&mut self) -> Result<&'a [u8], ImportError> {
        let length = size(u64::from(self.u32()?))?;
        self.take(length)
    }

    fn nodes(
        &mut self,
        depth: usize,
        context: &ImportContext<'_>,
    ) -> Result<Vec<FbxNode<'a>>, ImportError> {
        let mut nodes = Vec::new();
        loop {
            context.check_cancelled()?;
            let end = self.record_word()?;
            let count = self.record_word()?;
            let property_length = self.record_word()?;
            let name_length = usize::from(self.byte()?);
            if end == 0 {
                if count != 0 || property_length != 0 || name_length != 0 {
                    return Err(invalid("nonzero field in FBX null record"));
                }
                return Ok(nodes);
            }
            check_depth(depth, context)?;
            let body_length = end
                .checked_sub(self.offset as u64)
                .ok_or_else(|| invalid("FBX node end precedes its body"))?;
            let mut body = self.scope(body_length)?;
            let name = str::from_utf8(body.take(name_length)?)
                .map_err(|_| invalid("FBX node name is not UTF-8"))?;
            let properties = body.scope(property_length)?.properties(count, context)?;
            let children = if body.remaining.is_empty() {
                Vec::new()
            } else {
                let children = body.nodes(depth + 1, context)?;
                if !body.remaining.is_empty() {
                    return Err(invalid("FBX child list terminates before the node end"));
                }
                children
            };
            push(
                &mut nodes,
                FbxNode {
                    name,
                    properties,
                    children,
                },
                context,
            )?;
        }
    }

    fn properties(
        &mut self,
        count: u64,
        context: &ImportContext<'_>,
    ) -> Result<Vec<FbxProperty<'a>>, ImportError> {
        // Each property has a type byte and at least one value byte.
        if count > self.remaining.len() as u64 / 2 {
            return Err(invalid("FBX property count exceeds its declared span"));
        }
        let mut properties = Vec::new();
        for _ in 0..count {
            context.check_cancelled()?;
            let property = self.property(context)?;
            push(&mut properties, property, context)?;
        }
        if !self.remaining.is_empty() {
            return Err(invalid("FBX properties do not consume their declared span"));
        }
        Ok(properties)
    }

    fn property(&mut self, context: &ImportContext<'_>) -> Result<FbxProperty<'a>, ImportError> {
        use FbxProperty::{Array, Bool, Integer, Raw, Real, Text};

        Ok(match self.byte()? {
            b'C' => match self.byte()? {
                0 => Bool(false),
                1 => Bool(true),
                // Some writers use this tag for literal characters, such as curve extrapolation modes.
                value => Integer(i64::from(value)),
            },
            b'B' | b'Z' => Integer(i64::from(self.byte()?)),
            b'Y' => Integer(i64::from(i16::from_le_bytes(self.word()?))),
            b'I' => Integer(i64::from(i32::from_le_bytes(self.word()?))),
            b'L' => Integer(i64::from_le_bytes(self.word()?)),
            b'F' => Real(f64::from(f32::from_le_bytes(self.word()?))),
            b'D' => Real(f64::from_le_bytes(self.word()?)),
            b'R' => Raw(self.length_prefixed_bytes()?),
            b'S' => Text(Cow::Borrowed(
                str::from_utf8(self.length_prefixed_bytes()?)
                    .map_err(|_| invalid("FBX string property is not UTF-8"))?,
            )),
            b'b' => Array(self.array(ArrayEncoding::Bool, context)?),
            b'c' => Array(self.array(ArrayEncoding::U8, context)?),
            b'i' => Array(self.array(ArrayEncoding::I32, context)?),
            b'l' => Array(self.array(ArrayEncoding::I64, context)?),
            b'f' => Array(self.array(ArrayEncoding::F32, context)?),
            b'd' => Array(self.array(ArrayEncoding::F64, context)?),
            kind => {
                return Err(invalid(format_args!(
                    "unknown FBX property type 0x{kind:02x}"
                )));
            }
        })
    }

    fn array(
        &mut self,
        encoding: ArrayEncoding,
        context: &ImportContext<'_>,
    ) -> Result<Array<'a>, ImportError> {
        let declared_count = u64::from(self.u32()?);
        let decoded_length = declared_count * encoding.width() as u64;
        let count = size(declared_count)?;
        let storage = self.u32()?;
        let bytes = self.length_prefixed_bytes()?;
        let big_endian = self.big_endian;
        let bytes = match storage {
            0 if bytes.len() as u64 == decoded_length => Cow::Borrowed(bytes),
            0 => {
                return Err(invalid(
                    "FBX stored array length does not match its element count",
                ));
            }
            1 if !self.inflate_arrays => return Ok(Array::Compressed { count }),
            1 => Cow::Owned(inflate(bytes, decoded_length, context)?),
            _ => return Err(invalid("unsupported FBX array encoding")),
        };
        Ok(Array::Binary {
            encoding,
            count,
            bytes,
            big_endian,
        })
    }
}

fn size(length: u64) -> Result<usize, ImportError> {
    usize::try_from(length).map_err(|_| invalid("FBX record length exceeds the address space"))
}

fn inflate(
    input: &[u8],
    decoded_length: u64,
    context: &ImportContext<'_>,
) -> Result<Vec<u8>, ImportError> {
    const CHUNK: usize = 8 * 1024;

    let reservation = context.reserve_bytes(INFLATED_BYTES, decoded_length)?;
    let expected = size(decoded_length)?;
    let mut decoder = Decompress::new(true);
    let mut output = Vec::new();
    let mut block = [0; CHUNK];

    loop {
        context.check_cancelled()?;
        let start = decoder.total_in() as usize;
        let end = start.saturating_add(CHUNK).min(input.len());
        let remaining = expected - output.len();
        // One extra byte detects output beyond the declaration, including for empty arrays.
        let block_len = remaining.saturating_add(1).min(CHUNK);
        let status = decoder
            .decompress(
                &input[start..end],
                &mut block[..block_len],
                FlushDecompress::None,
            )
            .map_err(|err| invalid(format_args!("invalid FBX zlib array: {err}")))?;
        let written = (decoder.total_out() - output.len() as u64) as usize;
        if written > remaining {
            return Err(invalid("FBX zlib array exceeds its declared length"));
        }
        if status == Status::StreamEnd {
            if written != remaining {
                return Err(invalid(
                    "FBX zlib array is shorter than its declared length",
                ));
            }
            if decoder.total_in() != input.len() as u64 {
                return Err(invalid("trailing bytes in FBX zlib array"));
            }
        } else if written == 0 && decoder.total_in() as usize == start {
            return Err(invalid("incomplete FBX zlib stream"));
        }

        let new_len = output.len() + written;
        if new_len > output.capacity() {
            let capacity = output
                .capacity()
                .saturating_mul(2)
                .max(new_len)
                .min(expected);
            let additional = capacity - output.len();
            try_reserve_exact(&mut output, additional, INFLATED_BYTES)?;
        }
        output.extend_from_slice(&block[..written]);
        if status == Status::StreamEnd {
            context.check_cancelled()?;
            reservation.commit();
            return Ok(output);
        }
    }
}
