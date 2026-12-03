use std::io::{self, Write};

use baozi::export::GltfCompression;
use baozi::{ExportReport, Exporter};

use crate::error::Failure;
use crate::options::ExportOptions;
use crate::scene::{SceneState, allocation};

pub(crate) fn export(
    state: &SceneState,
    name: &str,
    options: ExportOptions,
) -> Result<(Vec<u8>, ExportReport), Failure> {
    let limit = options.output_limit(state.limits.max_total_bytes)?;
    if let Some((_, extension)) = name.rsplit_once('.') {
        let flattens_placements = ["stl", "obj", "ply"]
            .iter()
            .any(|format| extension.eq_ignore_ascii_case(format));
        if flattens_placements || extension.eq_ignore_ascii_case("3mf") {
            // 3MF uses components to share meshes across placements.
            state
                .check_placement_work(flattens_placements)
                .map_err(Failure::for_export)?;
        }
    }
    let mut output = CappedBytes {
        bytes: Vec::new(),
        limit,
        failure: None,
    };
    let exporter = Exporter::default()
        .with_mode(options.mode.into())
        .with_max_diagnostics(state.limits.max_diagnostics)
        .with_option(GltfCompression::from(options.compression));
    let result =
        options
            .on_progress
            .exporter(exporter)
            .export_to_writer(name, &state.scene, &mut output);
    if let Some(error) = output.failure {
        return Err(error);
    }
    Ok((output.bytes, result?))
}

struct CappedBytes {
    bytes: Vec<u8>,
    limit: usize,
    failure: Option<Failure>,
}

impl Write for CappedBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(error) = &self.failure {
            return Err(io::Error::other(error.message().to_owned()));
        }
        let len = self.bytes.len();
        let next = len.saturating_add(bytes.len());
        if next > self.limit {
            let error = Failure::limit_exceeded(self.limit, next);
            let message = error.message().to_owned();
            self.failure = Some(error);
            return Err(io::Error::other(message));
        }
        if next > self.bytes.capacity() {
            let capacity = self
                .bytes
                .capacity()
                .saturating_mul(2)
                .max(next)
                .min(self.limit);
            if self.bytes.try_reserve_exact(capacity - len).is_err() {
                self.failure = Some(allocation("export bytes", capacity));
                return Err(io::Error::other("could not allocate export bytes"));
            }
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_writer_accepts_the_exact_limit_and_rejects_growth_past_it() {
        let mut output = CappedBytes {
            bytes: Vec::new(),
            limit: 7,
            failure: None,
        };
        output.write_all(b"1234").unwrap();
        output.write_all(b"567").unwrap();
        assert!(output.write_all(b"89").is_err());
        assert_eq!(output.bytes, b"1234567");
        assert!(output.bytes.capacity() <= 7);
        assert!(output.failure.is_some());
    }
}
