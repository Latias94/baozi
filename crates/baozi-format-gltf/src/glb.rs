use baozi_import::{
    Diagnostic, ImportContext, ImportError, ImportMode, util::binary::BinaryReader,
};

type Chunks<'a> = (&'a [u8], Option<&'a [u8]>);

pub(crate) fn split<'a>(
    bytes: &'a [u8],
    ctx: &mut ImportContext<'_>,
) -> Result<Chunks<'a>, ImportError> {
    if !bytes.starts_with(b"glTF") {
        return Ok((bytes, None));
    }
    let mut reader = BinaryReader::new(bytes);
    reader.skip(4)?;
    if reader.read_u32_le()? != 2 || reader.read_u32_le()? as usize != bytes.len() {
        return Err(ImportError::invalid_data(
            "invalid GLB version or declared length",
        ));
    }
    let (kind, json) = chunk(&mut reader)?;
    if kind != b"JSON" || json.is_empty() {
        return Err(ImportError::invalid_data(
            "GLB must start with a JSON chunk",
        ));
    }
    let mut bin = None;
    let mut second = true;
    while reader.remaining() != 0 {
        let (kind, data) = chunk(&mut reader)?;
        match kind {
            b"BIN\0" if bin.is_none() => {
                if !second {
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
        second = false;
    }
    Ok((json, bin))
}

fn chunk<'a>(reader: &mut BinaryReader<'a>) -> Result<(&'a [u8], &'a [u8]), ImportError> {
    let length = reader.read_u32_le()? as usize;
    if !length.is_multiple_of(4) {
        return Err(ImportError::invalid_data(
            "GLB chunk must be four-byte aligned",
        ));
    }
    let kind = reader.read_slice(4)?;
    Ok((kind, reader.read_slice(length)?))
}
