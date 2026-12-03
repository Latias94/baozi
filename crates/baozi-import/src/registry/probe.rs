use std::cmp::Reverse;

use super::{FormatRegistry, Importer, PROBE_BYTES, memory_path, open_asset};
use crate::control::check_cancelled;
use crate::{
    AssetIo, AssetPath, FormatInfo, ImportContext, ImportError, ProbeConfidence, ProgressEvent,
};

/// Result of probing a primary asset against the registered format plugins.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FormatProbe {
    /// The format with the strongest match.
    pub format: FormatInfo,
    /// Confidence reported by the selected plugin.
    pub confidence: ProbeConfidence,
    /// All matching formats, including the winner, in descending confidence order.
    /// Matches of equal confidence retain their registration order.
    pub candidates: Vec<(FormatInfo, ProbeConfidence)>,
}

impl FormatRegistry {
    fn probe(&self, path: &AssetPath, header: &[u8], len: u64) -> Result<FormatProbe, ImportError> {
        let mut candidates = Vec::new();
        let (format, confidence) = self.select(path, header, len, |format, score| {
            candidates.push((format.info(), score));
        })?;
        candidates.sort_by_key(|&(_, confidence)| Reverse(confidence));
        Ok(FormatProbe {
            format: format.info(),
            confidence,
            candidates,
        })
    }
}

impl Importer {
    /// Probes the supplied bytes without copying the payload or parsing the asset.
    /// Uses the default limits and cancellation token. Probing always uses automatic format
    /// detection and returns the same unknown or ambiguous format errors as automatic import.
    pub fn probe_bytes(&self, name: &str, bytes: &[u8]) -> Result<FormatProbe, ImportError> {
        let len = bytes.len() as u64;
        let path = memory_path(&self.options, name, len)?;
        if let Some(callback) = self.options.progress() {
            callback(ProgressEvent::new("probe", Some(0.0), &path));
            check_cancelled(self.cancellation())?;
        }
        let probe = self
            .registry
            .probe(&path, &bytes[..bytes.len().min(PROBE_BYTES)], len);
        check_cancelled(self.cancellation())?;
        probe
    }

    /// Probes an asset through its backend, using only its header and admitted byte length.
    /// Uses the default limits and cancellation token and always detects the format automatically.
    pub fn probe_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<FormatProbe, ImportError> {
        let handle = open_asset(&self.options, io, path)?;
        let mut context = ImportContext::new(&self.options, Some(io), path, handle)?;
        let result = (|| {
            context.report_progress("probe", Some(0.0))?;
            let len = context.primary_len();
            let mut buffer = [0; PROBE_BYTES];
            let probe = self.registry.probe(path, context.header(&mut buffer)?, len);
            context.check_cancelled()?;
            probe
        })();
        result.map_err(|error| context.into_error(error, None))
    }

    /// Returns whether a registered plugin advertises `ext`, ignoring ASCII case.
    /// The extension may include a leading dot.
    pub fn supports_extension(&self, ext: &str) -> bool {
        let ext = ext.strip_prefix('.').unwrap_or(ext);
        !ext.is_empty()
            && self.registry.formats().any(|format| {
                format
                    .extensions
                    .iter()
                    .any(|supported| supported.eq_ignore_ascii_case(ext))
            })
    }
}
