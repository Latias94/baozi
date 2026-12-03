//! Bounded stream I/O after the import context admits and charges an asset's length.
//!
//! A stream exposes the admitted extent even if its backing data grows. Chunked reads
//! bound the work between cancellation checks and let buffering grow with bytes read.

use std::io::{self, Read, Seek, SeekFrom};

use crate::control::check_cancelled;
use crate::util::alloc::try_reserve_exact;
use crate::{AssetPath, AssetStream, CancellationToken, ImportError};

pub(super) const READ_CHUNK: usize = 64 * 1024;

pub(super) fn seek_asset(
    stream: &mut dyn AssetStream,
    offset: u64,
    path: &AssetPath,
    cancellation: &CancellationToken,
) -> Result<(), ImportError> {
    let position = stream.seek(SeekFrom::Start(offset));
    // Cancellation observed during I/O takes precedence over the backend's result.
    check_cancelled(cancellation)?;
    if position.map_err(|error| ImportError::asset(path, error))? != offset {
        return Err(ImportError::asset(
            path,
            io::Error::other("asset stream did not seek to the requested offset"),
        ));
    }
    Ok(())
}

pub(super) fn read_exact(
    stream: &mut dyn AssetStream,
    buffer: &mut [u8],
    path: &AssetPath,
    cancellation: &CancellationToken,
) -> Result<(), ImportError> {
    let result = stream.read_exact(buffer);
    check_cancelled(cancellation)?;
    result.map_err(|error| ImportError::asset(path, error))
}

pub(super) fn buffer_stream(
    stream: &mut dyn AssetStream,
    length: usize,
    path: &AssetPath,
    cancellation: &CancellationToken,
    mut on_chunk: impl FnMut(usize) -> Result<(), ImportError>,
) -> Result<Vec<u8>, ImportError> {
    let mut bytes = Vec::new();
    while bytes.len() < length {
        check_cancelled(cancellation)?;
        let start = bytes.len();
        let end = start.saturating_add(READ_CHUNK).min(length);
        if bytes.capacity() < end {
            // Grow geometrically to amortize allocations, capped at the admitted length.
            let capacity = end.max(bytes.capacity().saturating_mul(2)).min(length);
            try_reserve_exact(&mut bytes, capacity - start, "asset bytes")?;
        }
        bytes.resize(end, 0);
        read_exact(stream, &mut bytes[start..end], path, cancellation)?;
        on_chunk(end)?;
    }
    Ok(bytes)
}

pub(super) struct BoundedStream {
    stream: Box<dyn AssetStream>,
    length: u64,
    offset: u64,
    cancellation: CancellationToken,
}

impl BoundedStream {
    pub(super) fn new(
        stream: Box<dyn AssetStream>,
        length: u64,
        cancellation: CancellationToken,
    ) -> Self {
        Self {
            stream,
            length,
            offset: 0,
            cancellation,
        }
    }

    fn check_cancelled(&self) -> io::Result<()> {
        if self.cancellation.is_cancelled() {
            Err(io::Error::other("import cancelled"))
        } else {
            Ok(())
        }
    }
}

impl Read for BoundedStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.check_cancelled()?;
        let allowed = self
            .length
            .saturating_sub(self.offset)
            .min(buffer.len() as u64)
            .min(READ_CHUNK as u64) as usize;
        if allowed == 0 {
            return Ok(0);
        }
        let count = self.stream.read(&mut buffer[..allowed]);
        self.check_cancelled()?;
        let count = count?;
        // A custom stream's byte count must fit the offered slice before updating the offset.
        if count > allowed {
            return Err(io::Error::other(
                "asset stream returned an invalid byte count",
            ));
        }
        self.offset += count as u64;
        Ok(count)
    }
}

impl Seek for BoundedStream {
    fn seek(&mut self, at: SeekFrom) -> io::Result<u64> {
        self.check_cancelled()?;
        // End-relative seeks use the admitted length. Positions past it read as EOF.
        let absolute = match at {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.length.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.offset.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid asset seek offset"))?;
        let position = self.stream.seek(SeekFrom::Start(absolute));
        self.check_cancelled()?;
        self.offset = position?;
        if self.offset != absolute {
            return Err(io::Error::other(
                "asset stream did not seek to the requested offset",
            ));
        }
        Ok(self.offset)
    }
}

impl AssetStream for BoundedStream {
    fn len_hint(&self) -> Option<u64> {
        Some(self.length)
    }
}
