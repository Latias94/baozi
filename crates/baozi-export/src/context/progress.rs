use std::io::{self, IoSlice, Write};

#[cfg(any(feature = "format-obj", feature = "format-ply", feature = "format-stl"))]
use baozi_core::ProgressCounter;

use super::ExportContext;
use crate::{ExportError, ExportOptions};

const PROGRESS_BYTES: usize = 256 * 1024;

#[cfg(any(feature = "format-obj", feature = "format-ply", feature = "format-stl"))]
pub(crate) struct EncodeProgress<'a, 'run> {
    context: &'a ExportContext<'run>,
    progress: Option<ProgressCounter>,
    completed: u64,
}

#[cfg(any(feature = "format-obj", feature = "format-ply", feature = "format-stl"))]
impl<'a, 'run> EncodeProgress<'a, 'run> {
    pub(crate) fn new(context: &'a ExportContext<'run>, total: u64) -> Self {
        Self {
            context,
            progress: context
                .options
                .has_progress()
                .then(|| ProgressCounter::new(total, 4096, 20)),
            completed: 0,
        }
    }

    pub(crate) fn advance(&mut self, units: u64) -> Result<(), ExportError> {
        if let Some(progress) = &mut self.progress {
            self.completed = self.completed.saturating_add(units);
            if let Some(fraction) = progress
                .advance(self.completed)
                .filter(|&value| value < 1.0)
            {
                self.context.report_progress("encode", Some(fraction))?;
            }
        }
        Ok(())
    }
}

struct ProgressWriter<'writer, 'run> {
    writer: &'writer mut dyn Write,
    name: &'run str,
    options: &'run ExportOptions,
    bytes: u64,
    next_update: u64,
}

impl<'run> ExportContext<'run> {
    pub(crate) fn with_progress_writer(
        &mut self,
        writer: &mut dyn Write,
        encode: impl FnOnce(&mut Self, &mut dyn Write) -> Result<(), ExportError>,
    ) -> Result<(), ExportError> {
        if !self.options.has_progress() {
            return encode(self, writer);
        }
        let mut writer = ProgressWriter {
            writer,
            name: self.name,
            options: self.options,
            bytes: 0,
            next_update: PROGRESS_BYTES as u64,
        };
        encode(self, &mut writer)
    }
}

impl ProgressWriter<'_, '_> {
    fn written(&mut self, count: usize) -> io::Result<()> {
        self.bytes = self.bytes.saturating_add(count as u64);
        if self.bytes >= self.next_update {
            self.next_update = self.bytes.saturating_mul(2);
            if !self.options.cancellation().is_cancelled() {
                self.options.report_progress(self.name, "encode", None);
            }
            if self.options.cancellation().is_cancelled() {
                return Err(io::Error::other("export cancelled"));
            }
        }
        Ok(())
    }
}

impl Write for ProgressWriter<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.writer.write(bytes)?;
        self.written(count)?;
        Ok(count)
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() <= PROGRESS_BYTES {
            self.writer.write_all(bytes)?;
            return self.written(bytes.len());
        }
        for block in bytes.chunks(PROGRESS_BYTES) {
            self.writer.write_all(block)?;
            self.written(block.len())?;
        }
        Ok(())
    }

    fn write_vectored(&mut self, buffers: &[IoSlice<'_>]) -> io::Result<usize> {
        let count = self.writer.write_vectored(buffers)?;
        self.written(count)?;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}
