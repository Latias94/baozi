use std::borrow::Cow;
use std::cell::RefCell;

use baozi_core::ProgressCounter;
use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{
    ByteReservation, CancellationToken, ImportContext, ImportError, SharedByteBudget,
};
use flate2::{Decompress, FlushDecompress, Status};
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
use rayon::prelude::*;

use crate::tree::{
    Array, ArrayEncoding, FbxNode, FbxProperty, PARSED_ROWS, Parsed, check_depth, check_version,
    reserve_row,
};
use crate::{check_cancelled, invalid};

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
    let budget = context.budget();
    context.report_progress("fbx-parse", Some(0.0))?;
    let progress = RefCell::new(ProgressCounter::new(source.len() as u64, 256 * 1024, 20));
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    if let Some(pool) = context
        .thread_pool()
        .filter(|pool| pool.current_num_threads() > 1)
    {
        match parse_parallel(source, context, pool, &budget, &progress) {
            Ok(parsed) => {
                context.report_progress("fbx-parse", Some(1.0))?;
                return Ok(parsed);
            }
            Err(error) if matches!(error.kind(), baozi_import::ImportErrorKind::Cancelled) => {
                return Err(error);
            }
            Err(_) => {}
        }
    }
    let parsed = parse_tree(source, context, &budget, ArrayRead::Eager, &progress)?;
    context.report_progress("fbx-parse", Some(1.0))?;
    Ok(parsed.commit())
}

/// Validates record and property spans without inflating compressed arrays.
pub(crate) fn parse_metadata<'a>(
    source: &'a [u8],
    context: &ImportContext<'_>,
) -> Result<Parsed<'a>, ImportError> {
    context.report_progress("fbx-parse", Some(0.0))?;
    let progress = RefCell::new(ProgressCounter::new(source.len() as u64, 256 * 1024, 20));
    let parsed = parse_tree(
        source,
        context,
        &context.budget(),
        ArrayRead::Metadata,
        &progress,
    )?;
    context.report_progress("fbx-parse", Some(1.0))?;
    Ok(parsed.commit())
}

#[derive(Clone, Copy)]
enum ArrayRead {
    Eager,
    Metadata,
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    Deferred,
}

struct AdmittedTree<'a> {
    parsed: Parsed<'a>,
    reservation: ByteReservation,
}

impl<'a> AdmittedTree<'a> {
    fn commit(self) -> Parsed<'a> {
        self.reservation.commit();
        self.parsed
    }
}

fn parse_tree<'a>(
    source: &'a [u8],
    context: &ImportContext<'_>,
    budget: &SharedByteBudget,
    arrays: ArrayRead,
    progress: &RefCell<ProgressCounter>,
) -> Result<AdmittedTree<'a>, ImportError> {
    context.check_cancelled()?;
    if !has_magic(source) {
        return Err(invalid("invalid FBX binary signature"));
    }
    let admission = RefCell::new(budget.reserve(PARSED_ROWS, 0)?);
    let mut reader = Reader {
        remaining: &source[MAGIC.len()..],
        offset: MAGIC.len(),
        wide: false,
        big_endian: source[ENDIAN_OFFSET] == 1,
        arrays,
        admission: &admission,
        progress,
    };
    let version = reader.u32()?;
    check_version(version)?;
    reader.wide = version >= 7500;
    // The root terminator separates the node tree from the exporter-specific footer.
    let nodes = reader.nodes(1, context)?;
    Ok(AdmittedTree {
        parsed: Parsed { version, nodes },
        reservation: admission.into_inner(),
    })
}

struct Reader<'a, 'b> {
    remaining: &'a [u8],
    offset: usize,
    wide: bool,
    big_endian: bool,
    arrays: ArrayRead,
    admission: &'b RefCell<ByteReservation>,
    progress: &'b RefCell<ProgressCounter>,
}

impl<'a> Reader<'a, '_> {
    fn report(&self, context: &ImportContext<'_>, position: usize) -> Result<(), ImportError> {
        let fraction = self.progress.borrow_mut().advance(position as u64);
        if let Some(fraction) = fraction.filter(|&value| value < 1.0) {
            context.report_progress("fbx-parse", Some(fraction))?;
        }
        Ok(())
    }

    fn reserve(
        &self,
        resource: &'static str,
        bytes: u64,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        context.check_cancelled()?;
        self.admission.borrow_mut().reserve_more(resource, bytes)
    }

    fn reserve_row<T>(
        &self,
        rows: &mut Vec<T>,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        reserve_row(
            rows,
            |bytes| self.reserve(PARSED_ROWS, bytes, context),
            |()| {},
        )
    }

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
            self.report(context, self.offset)?;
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
            self.reserve_row(&mut nodes, context)?;
            nodes.push(FbxNode {
                name,
                properties,
                children,
            });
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
            self.report(context, self.offset)?;
            self.reserve_row(&mut properties, context)?;
            properties.push(property);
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
            1 => match self.arrays {
                ArrayRead::Metadata => return Ok(Array::Compressed { count }),
                ArrayRead::Eager => {
                    self.reserve(INFLATED_BYTES, decoded_length, context)?;
                    let start = self.offset - bytes.len();
                    Cow::Owned(inflate(
                        bytes,
                        decoded_length,
                        context.cancellation(),
                        |read| self.report(context, start + read),
                    )?)
                }
                #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
                ArrayRead::Deferred => {
                    self.reserve(INFLATED_BYTES, decoded_length, context)?;
                    return Ok(Array::Encoded {
                        encoding,
                        count,
                        bytes,
                        big_endian,
                    });
                }
            },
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

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
fn parse_parallel<'a>(
    source: &'a [u8],
    context: &ImportContext<'_>,
    pool: &rayon::ThreadPool,
    budget: &SharedByteBudget,
    progress: &RefCell<ProgressCounter>,
) -> Result<Parsed<'a>, ImportError> {
    let mut pending = parse_tree(source, context, budget, ArrayRead::Deferred, progress)?;
    let token = context.cancellation();
    pool.install(|| inflate_nodes(&mut pending.parsed.nodes, token))?;
    Ok(pending.commit())
}

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
fn inflate_nodes(nodes: &mut [FbxNode<'_>], token: &CancellationToken) -> Result<(), ImportError> {
    check_cancelled(token)?;
    let error = nodes.par_iter_mut().find_map_first(|node| {
        node.properties
            .par_iter_mut()
            .find_map_first(|property| {
                let FbxProperty::Array(array) = property else {
                    return None;
                };
                let Array::Encoded {
                    encoding,
                    count,
                    bytes,
                    big_endian,
                } = *array
                else {
                    return None;
                };
                match inflate(bytes, count as u64 * encoding.width() as u64, token, |_| {
                    Ok(())
                }) {
                    Ok(output) => {
                        *array = Array::Binary {
                            encoding,
                            count,
                            bytes: Cow::Owned(output),
                            big_endian,
                        };
                        None
                    }
                    Err(error) => Some(error),
                }
            })
            .or_else(|| inflate_nodes(&mut node.children, token).err())
    });
    error.map_or(Ok(()), Err)
}

fn inflate(
    input: &[u8],
    decoded_length: u64,
    token: &CancellationToken,
    mut on_chunk: impl FnMut(usize) -> Result<(), ImportError>,
) -> Result<Vec<u8>, ImportError> {
    const CHUNK: usize = 8 * 1024;

    let expected = size(decoded_length)?;
    let mut decoder = Decompress::new(true);
    let mut output = Vec::new();
    let mut block = [0; CHUNK];

    loop {
        check_cancelled(token)?;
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
        on_chunk(decoder.total_in() as usize)?;
        if status == Status::StreamEnd {
            check_cancelled(token)?;
            return Ok(output);
        }
    }
}
