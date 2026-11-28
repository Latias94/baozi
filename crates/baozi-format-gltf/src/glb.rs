use std::ops::Range;

use baozi_import::{
    Diagnostic, ImportContext, ImportError, ImportMode, SourceLocation, util::binary::BinaryReader,
};

pub(crate) const MAGIC: &[u8; 4] = b"glTF";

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
    let Layout { json, bin } = layout(bytes.len(), ctx, |ctx, offset, frame| {
        ctx.check_cancelled()?;
        frame.copy_from_slice(&bytes[offset..offset + frame.len()]);
        Ok(())
    })?;
    Ok((&bytes[json], bin.map(|range| &bytes[range])))
}

pub(crate) fn read_json(ctx: &mut ImportContext<'_>) -> Result<Vec<u8>, ImportError> {
    let length = usize::try_from(ctx.primary_len())
        .map_err(|_| ImportError::invalid_data("asset is too large to buffer on this target"))?;
    let mut magic = [0; MAGIC.len()];
    if length >= magic.len() {
        ctx.read_primary_exact_at(0, &mut magic)?;
    }
    let range = if &magic == MAGIC {
        layout(length, ctx, |ctx, offset, frame| {
            ctx.read_primary_exact_at(offset as u64, frame)
        })?
        .json
    } else {
        0..length
    };
    ctx.read_primary_range(range.start as u64, range.len())
}

fn layout(
    length: usize,
    ctx: &mut ImportContext<'_>,
    mut read_frame: impl FnMut(&mut ImportContext<'_>, usize, &mut [u8]) -> Result<(), ImportError>,
) -> Result<Layout, ImportError> {
    let mut frame = |ctx: &mut ImportContext<'_>, offset| {
        let mut bytes = [0; 8];
        checked_range(offset, bytes.len(), length)?;
        read_frame(ctx, offset, &mut bytes)?;
        Ok::<_, ImportError>(bytes)
    };
    let header = frame(ctx, 4)?;
    let mut header = BinaryReader::new(&header);
    if header.read_u32_le()? != 2 || header.read_u32_le()? as usize != length {
        return Err(ImportError::invalid_data(
            "invalid GLB version or declared length",
        ));
    }
    let (kind, json) = chunk(&frame(ctx, 12)?, 12, length)?;
    if &kind != b"JSON" || json.is_empty() {
        return Err(ImportError::invalid_data(
            "GLB must start with a JSON chunk",
        ));
    }
    let mut bin = None;
    let mut offset = json.end;
    while offset < length {
        let (kind, data) = chunk(&frame(ctx, offset)?, offset, length)?;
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
    header: &[u8; 8],
    offset: usize,
    length: usize,
) -> Result<([u8; 4], Range<usize>), ImportError> {
    let mut header = BinaryReader::new(header);
    let size = header.read_u32_le()? as usize;
    if !size.is_multiple_of(4) {
        return Err(ImportError::invalid_data(
            "GLB chunk must be four-byte aligned",
        ));
    }
    let kind = header.read_array()?;
    Ok((kind, checked_range(offset + 8, size, length)?))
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
