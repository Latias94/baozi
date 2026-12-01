//! OpenUSD walks local ZIP records rather than using the central directory to find member data.
//! Convert rawzip's streaming descriptor layout to sized local headers without buffering payloads.

use std::io::{self, Write};
use std::iter::{self, Peekable};

use rawzip::{
    CompressionMethod, Crc32, DataDescriptorOutput, Header, ZipArchiveWriter,
    extra_fields::ExtraFieldId,
};

use baozi_export::{CancellationToken, ExportContext, ExportError};

const ROOT_NAME: &str = "scene.usdc";
const ALIGNMENT: u64 = 64;
const LOCAL_HEADER: u64 = 30;
const CENTRAL_HEADER: u64 = 46;
const DESCRIPTOR: usize = 16;
const DIRECTORY_END: u64 = 22;
const EXTRA_HEADER: usize = 4;
const ZIP32_LIMIT: u64 = u32::MAX as u64;
const CHUNK_SIZE: usize = 64 * 1024;

#[cfg(test)]
mod tests;

pub(super) fn write(
    root: &[u8],
    files: &[(&str, &[u8])],
    ctx: &ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    ctx.check_cancelled()?;
    let files = ordered_files(files, ctx)?;
    let mut layout = Layout::default();
    let mut members = iter::once((ROOT_NAME, root))
        .chain(files)
        .map(|(name, payload)| {
            ctx.check_cancelled()?;
            Ok(Member {
                name,
                payload,
                placement: layout.place(name.len(), payload.len() as u64)?,
                crc: 0,
            })
        })
        .collect::<Result<Vec<_>, ExportError>>()?;
    for member in &mut members {
        let mut crc = Crc32::new();
        for chunk in member.payload.chunks(CHUNK_SIZE) {
            ctx.check_cancelled()?;
            crc.update(chunk);
        }
        member.crc = crc.checksum();
    }

    let raw_directory = layout.local_bytes + layout.descriptor_bytes;
    let footer = raw_directory + layout.central_bytes;
    let edits = members
        .iter()
        .flat_map(Member::local_edits)
        .chain(
            members
                .iter()
                .flat_map(|member| member.central_edits(raw_directory)),
        )
        .chain(iter::once(Edit::replace(
            footer + 16,
            (layout.local_bytes as u32).to_le_bytes(),
        )))
        .peekable();
    let mut zip = ZipArchiveWriter::new(SizedZipOutput {
        writer,
        cancellation: ctx.cancellation(),
        edits,
        offset: 0,
    });
    let error = |error| zip_error(error, ctx);
    for member in &members {
        let mut entry = zip
            .new_file(member.name)
            .compression_method(CompressionMethod::STORE);
        if member.placement.extra_len != 0 {
            let padding = [0; ALIGNMENT as usize];
            entry = entry
                .extra_field(
                    ExtraFieldId::new(0x1986),
                    &padding[..member.placement.extra_len - EXTRA_HEADER],
                    Header::LOCAL,
                )
                .map_err(error)?;
        }
        let (mut entry, _) = entry.start().map_err(error)?;
        for chunk in member.payload.chunks(CHUNK_SIZE) {
            entry
                .write_all(chunk)
                .map_err(|source| error(source.into()))?;
        }
        entry
            .finish(DataDescriptorOutput::new(
                member.crc,
                u64::from(member.placement.size),
            ))
            .map_err(error)?;
    }
    if zip.stream_offset() != raw_directory {
        return Err(unexpected_layout());
    }
    let mut output = zip.finish().map_err(error)?;
    if output.offset != footer + DIRECTORY_END || output.edits.peek().is_some() {
        return Err(unexpected_layout());
    }
    ctx.check_cancelled()
}

fn ordered_files<'a>(
    files: &[(&'a str, &'a [u8])],
    ctx: &ExportContext<'_>,
) -> Result<Vec<(&'a str, &'a [u8])>, ExportError> {
    if files.len() >= usize::from(u16::MAX) - 1 {
        return Err(ExportError::invalid_data(
            "USDZ member count requires ZIP64",
        ));
    }
    for &(name, _) in files {
        ctx.check_cancelled()?;
        if name.len() > usize::from(u16::MAX) {
            return Err(ExportError::invalid_data(
                "USDZ member name is too long for ZIP32",
            ));
        }
        let mut components = name.split('/');
        let first = components.next().unwrap_or_default();
        if first.eq_ignore_ascii_case(ROOT_NAME) {
            return Err(ExportError::invalid_data(format!(
                "reserved USDZ member name {name:?}"
            )));
        }
        if iter::once(first)
            .chain(components)
            .any(|part| matches!(part, "" | "." | ".."))
            || name
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '\\' | ':' | '[' | ']'))
        {
            return Err(ExportError::invalid_data(format!(
                "invalid USDZ member path {name:?}"
            )));
        }
    }
    let mut ordered = files.to_vec();
    ordered.sort_unstable_by_key(|&(name, _)| name);
    let mut prefix = String::new();
    for (index, &(name, _)) in ordered.iter().enumerate() {
        ctx.check_cancelled()?;
        if ordered
            .get(index + 1)
            .is_some_and(|&(next, _)| next == name)
        {
            return Err(ExportError::invalid_data(format!(
                "duplicate USDZ member {name:?}"
            )));
        }
        prefix.clear();
        prefix.push_str(name);
        prefix.push('/');
        let child = ordered.partition_point(|&(other, _)| other < prefix.as_str());
        if ordered
            .get(child)
            .is_some_and(|&(other, _)| other.starts_with(&prefix))
        {
            return Err(ExportError::invalid_data(format!(
                "USDZ member {name:?} is also a directory"
            )));
        }
    }
    Ok(ordered)
}

#[derive(Default)]
struct Layout {
    local_bytes: u64,
    central_bytes: u64,
    descriptor_bytes: u64,
}

struct Placement {
    local: u32,
    raw_local: u64,
    central: u64,
    descriptor: u64,
    extra_len: usize,
    size: u32,
}

impl Layout {
    fn place(&mut self, name_len: usize, size: u64) -> Result<Placement, ExportError> {
        if size >= ZIP32_LIMIT {
            return Err(ExportError::invalid_data("USDZ member size requires ZIP64"));
        }
        let data_unaligned = self.local_bytes + LOCAL_HEADER + name_len as u64;
        let needed = (ALIGNMENT - data_unaligned % ALIGNMENT) % ALIGNMENT;
        let extra_len = if (1..EXTRA_HEADER as u64).contains(&needed) {
            needed + ALIGNMENT
        } else {
            needed
        };
        let local_end = data_unaligned + extra_len + size;
        let central_end = self.central_bytes + CENTRAL_HEADER + name_len as u64;
        if local_end + central_end + DIRECTORY_END > ZIP32_LIMIT {
            return Err(ExportError::invalid_data(
                "USDZ package size requires ZIP64",
            ));
        }
        let placement = Placement {
            local: self.local_bytes as u32,
            raw_local: self.local_bytes + self.descriptor_bytes,
            central: self.central_bytes,
            descriptor: local_end + self.descriptor_bytes,
            extra_len: extra_len as usize,
            size: size as u32,
        };
        self.local_bytes = local_end;
        self.central_bytes = central_end;
        self.descriptor_bytes += DESCRIPTOR as u64;
        Ok(placement)
    }
}

struct Member<'a> {
    name: &'a str,
    payload: &'a [u8],
    placement: Placement,
    crc: u32,
}

impl Member<'_> {
    fn local_edits(&self) -> [Edit; 3] {
        let mut fields = [0; 12];
        fields[..4].copy_from_slice(&self.crc.to_le_bytes());
        let size = self.placement.size.to_le_bytes();
        fields[4..8].copy_from_slice(&size);
        fields[8..].copy_from_slice(&size);
        [
            Edit::replace(self.placement.raw_local + 6, [0]),
            Edit::replace(self.placement.raw_local + 14, fields),
            Edit {
                offset: self.placement.descriptor,
                len: DESCRIPTOR,
                bytes: None,
            },
        ]
    }

    fn central_edits(&self, raw_directory: u64) -> [Edit; 2] {
        let header = raw_directory + self.placement.central;
        [
            Edit::replace(header + 8, [0]),
            Edit::replace(header + 42, self.placement.local.to_le_bytes()),
        ]
    }
}

struct Edit {
    offset: u64,
    len: usize,
    bytes: Option<[u8; 12]>,
}

impl Edit {
    fn replace<const LEN: usize>(offset: u64, replacement: [u8; LEN]) -> Self {
        let mut bytes = [0; 12];
        bytes[..LEN].copy_from_slice(&replacement);
        Self {
            offset,
            len: LEN,
            bytes: Some(bytes),
        }
    }
}

struct SizedZipOutput<'a, I: Iterator<Item = Edit>> {
    writer: &'a mut dyn Write,
    cancellation: &'a CancellationToken,
    edits: Peekable<I>,
    offset: u64,
}

impl<I: Iterator<Item = Edit>> SizedZipOutput<'_, I> {
    fn check_cancelled(&self) -> io::Result<()> {
        if self.cancellation.is_cancelled() {
            return Err(io::Error::other("USDZ export cancelled"));
        }
        Ok(())
    }
}

impl<I: Iterator<Item = Edit>> Write for SizedZipOutput<'_, I> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.check_cancelled()?;
        let written = match self.edits.peek() {
            Some(edit) if self.offset >= edit.offset => {
                let start = (self.offset - edit.offset) as usize;
                let count = input.len().min(edit.len - start);
                let written = match &edit.bytes {
                    Some(bytes) => self.writer.write(&bytes[start..start + count])?,
                    None => count,
                };
                if start + written == edit.len {
                    self.edits.next();
                }
                written
            }
            Some(edit) => {
                let count = (input.len() as u64).min(edit.offset - self.offset) as usize;
                self.writer.write(&input[..count])?
            }
            None => self.writer.write(input)?,
        };
        self.offset += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.check_cancelled()?;
        self.writer.flush()
    }
}

fn unexpected_layout() -> ExportError {
    ExportError::invalid_data("rawzip produced an unexpected USDZ record layout")
}

fn zip_error(error: rawzip::Error, ctx: &ExportContext<'_>) -> ExportError {
    if let Err(cancelled) = ctx.check_cancelled() {
        return cancelled;
    }
    match error.into_kind() {
        rawzip::ErrorKind::IO(error) => error.into(),
        other => ExportError::invalid_data(format!("could not encode USDZ: {other}")),
    }
}
