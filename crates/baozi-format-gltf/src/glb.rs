use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::ops::Range;

use baozi_import::{
    AssetStream, Diagnostic, ImportContext, ImportError, ImportErrorKind, ImportMode,
    SourceLocation, util::binary::BinaryReader,
};

pub(crate) const MAGIC: &[u8; 4] = b"glTF";
const READ_CHUNK: usize = 64 * 1024;

type Chunks<'a> = (&'a [u8], Option<&'a [u8]>);

struct Layout {
    json: Range<usize>,
    bin: Option<Range<usize>>,
}

pub(crate) fn split<'a>(
    bytes: &'a [u8],
    ctx: &mut ImportContext<'_>,
) -> Result<Chunks<'a>, ImportError> {
    if !bytes.starts_with(MAGIC) {
        return Ok((bytes, None));
    }
    let Layout { json, bin } = layout(&mut Cursor::new(bytes), bytes.len(), ctx)?;
    Ok((&bytes[json], bin.map(|range| &bytes[range])))
}

pub(crate) fn read_json(
    stream: &mut dyn AssetStream,
    ctx: &mut ImportContext<'_>,
) -> Result<Vec<u8>, ImportError> {
    let length = usize::try_from(stream.len_hint().expect("admitted stream has a length"))
        .map_err(|_| ImportError::invalid_data("asset is too large to buffer on this target"))?;
    let mut magic = [0; MAGIC.len()];
    if length >= magic.len() {
        read_at(stream, 0, &mut magic, ctx)?;
    }
    let range = if &magic == MAGIC {
        layout(stream, length, ctx)?.json
    } else {
        0..length
    };
    ctx.check_cancelled()?;
    check_io(stream.seek(SeekFrom::Start(range.start as u64)), ctx)?;
    let length = range.len();
    let mut json = Vec::new();
    while json.len() < length {
        ctx.check_cancelled()?;
        let start = json.len();
        let end = start.saturating_add(READ_CHUNK).min(length);
        if json.capacity() < end {
            let capacity = end.max(json.capacity().saturating_mul(2)).min(length);
            let additional = capacity - start;
            json.try_reserve_exact(additional)
                .map_err(|_| ImportErrorKind::Allocation {
                    resource: "glTF JSON bytes",
                    additional,
                })?;
        }
        json.resize(end, 0);
        check_io(stream.read_exact(&mut json[start..end]), ctx)?;
    }
    Ok(json)
}

fn layout(
    reader: &mut (impl Read + Seek + ?Sized),
    length: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<Layout, ImportError> {
    let header = frame(reader, 4, length, ctx)?;
    let mut header = BinaryReader::new(&header);
    if header.read_u32_le()? != 2 || header.read_u32_le()? as usize != length {
        return Err(ImportError::invalid_data(
            "invalid GLB version or declared length",
        ));
    }
    let (kind, json) = chunk(reader, 12, length, ctx)?;
    if &kind != b"JSON" || json.is_empty() {
        return Err(ImportError::invalid_data(
            "GLB must start with a JSON chunk",
        ));
    }
    let mut bin = None;
    let mut offset = json.end;
    while offset < length {
        let (kind, data) = chunk(reader, offset, length, ctx)?;
        let next = data.end;
        match &kind {
            b"BIN\0" if bin.is_none() => {
                if offset != json.end {
                    let message = "GLB BIN must be the second chunk";
                    if ctx.mode() == ImportMode::Strict {
                        return Err(ImportError::invalid_data(message));
                    }
                    ctx.warn(Diagnostic::warning("gltf-bin-order", message));
                }
                bin = Some(data);
            }
            b"BIN\0" | b"JSON" => return Err(ImportError::invalid_data("duplicate GLB chunk")),
            _ => {}
        }
        offset = next;
    }
    Ok(Layout { json, bin })
}

fn chunk(
    reader: &mut (impl Read + Seek + ?Sized),
    offset: usize,
    length: usize,
    ctx: &ImportContext<'_>,
) -> Result<([u8; 4], Range<usize>), ImportError> {
    let header = frame(reader, offset, length, ctx)?;
    let mut header = BinaryReader::new(&header);
    let size = header.read_u32_le()? as usize;
    if !size.is_multiple_of(4) {
        return Err(ImportError::invalid_data(
            "GLB chunk must be four-byte aligned",
        ));
    }
    let kind = header.read_array()?;
    Ok((kind, checked_range(offset + 8, size, length)?))
}

fn frame(
    reader: &mut (impl Read + Seek + ?Sized),
    offset: usize,
    length: usize,
    ctx: &ImportContext<'_>,
) -> Result<[u8; 8], ImportError> {
    let mut header = [0; 8];
    checked_range(offset, header.len(), length)?;
    read_at(reader, offset, &mut header, ctx)?;
    Ok(header)
}

fn checked_range(offset: usize, size: usize, length: usize) -> Result<Range<usize>, ImportError> {
    let remaining = length.saturating_sub(offset);
    if offset > length || size > remaining {
        return Err(ImportError::invalid_at(
            format!("cannot read {size} bytes at offset {offset} ({remaining} bytes remaining)"),
            SourceLocation {
                byte_span: Some(offset..offset.saturating_add(size)),
                ..Default::default()
            },
        ));
    }
    Ok(offset..offset + size)
}

fn read_at(
    reader: &mut (impl Read + Seek + ?Sized),
    offset: usize,
    buffer: &mut [u8],
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    ctx.check_cancelled()?;
    let read = reader
        .seek(SeekFrom::Start(offset as u64))
        .and_then(|_| reader.read_exact(buffer));
    check_io(read, ctx)
}

fn check_io<T>(result: io::Result<T>, ctx: &ImportContext<'_>) -> Result<T, ImportError> {
    ctx.check_cancelled()?;
    result.map_err(|source| {
        ImportErrorKind::Asset {
            path: ctx.source_path().clone(),
            source: source.into(),
        }
        .into()
    })
}
