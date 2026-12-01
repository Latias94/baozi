use std::collections::{BTreeMap, HashMap};
use std::io;

use baozi_core::SharedBytes;

/// A fully encoded primary asset and its companion files, owned by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExportedAssets {
    /// Filename of the primary asset.
    pub primary_name: String,
    /// Bytes of the primary asset.
    pub primary: Vec<u8>,
    /// Companion filenames and bytes, in staging order.
    pub sidecars: Vec<(String, Vec<u8>)>,
}

impl ExportedAssets {
    /// Moves out the primary name, its payload, and its ordered sidecars.
    #[allow(
        clippy::type_complexity,
        reason = "mirrors the independently owned bundle fields"
    )]
    pub fn into_parts(self) -> (String, Vec<u8>, Vec<(String, Vec<u8>)>) {
        (self.primary_name, self.primary, self.sidecars)
    }

    /// Creates a bundle from a named primary asset and ordered companion assets.
    pub fn new(
        primary_name: impl Into<String>,
        primary: Vec<u8>,
        sidecars: Vec<(String, Vec<u8>)>,
    ) -> Self {
        Self {
            primary_name: primary_name.into(),
            primary,
            sidecars,
        }
    }
}

/// Receives the named assets produced by a multi-file export.
///
/// The exporter passes sibling filenames, publishes sidecars first, and stops on
/// the first I/O error. A sink controls replacement and cleanup of its outputs.
pub trait ExportSink {
    /// Optionally opens a staged writer for the primary asset without publishing it.
    ///
    /// Return `Ok(None)` to accept the primary as owned bytes instead. The writer
    /// cannot borrow the sink because sidecars still go through the sink before
    /// the writer commits.
    fn open_asset(&mut self, _name: &str) -> io::Result<Option<Box<dyn StagedExportAsset>>> {
        Ok(None)
    }

    /// Writes a named asset from borrowed bytes.
    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;

    /// Writes a named asset, letting the sink take ownership of the allocation.
    /// Override [`Self::write_shared_asset`] as well to take ownership of shared sidecars.
    fn write_owned_asset(&mut self, name: String, bytes: Vec<u8>) -> io::Result<()> {
        self.write_asset(&name, &bytes)
    }

    /// Writes a shared asset, letting the sink retain or borrow the allocation directly.
    /// The default borrows the bytes through [`Self::write_asset`].
    /// An implementation that stores `Vec<u8>` can forward `bytes.into_vec()` to
    /// [`Self::write_owned_asset`].
    fn write_shared_asset(&mut self, name: String, bytes: SharedBytes) -> io::Result<()> {
        self.write_asset(&name, &bytes)
    }
}

/// An owned writer for a staged asset.
///
/// Writes and flushes must not publish the asset. Dropping the writer without
/// committing must discard its staged data and leave any existing asset unchanged.
pub trait StagedExportAsset: io::Write {
    /// Publishes the staged asset and consumes the writer.
    ///
    /// On error, the implementation must discard the staged data and leave any
    /// existing asset unchanged.
    fn commit(self: Box<Self>) -> io::Result<()>;
}

impl<F> ExportSink for F
where
    F: FnMut(&str, &[u8]) -> io::Result<()>,
{
    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self(name, bytes)
    }
}

impl ExportSink for BTreeMap<String, Vec<u8>> {
    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.write_owned_asset(name.to_owned(), bytes.to_vec())
    }

    fn write_owned_asset(&mut self, name: String, bytes: Vec<u8>) -> io::Result<()> {
        self.insert(name, bytes);
        Ok(())
    }

    fn write_shared_asset(&mut self, name: String, bytes: SharedBytes) -> io::Result<()> {
        self.write_owned_asset(name, bytes.into_vec())
    }
}

impl ExportSink for &mut BTreeMap<String, Vec<u8>> {
    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        (**self).write_asset(name, bytes)
    }

    fn write_owned_asset(&mut self, name: String, bytes: Vec<u8>) -> io::Result<()> {
        (**self).write_owned_asset(name, bytes)
    }

    fn write_shared_asset(&mut self, name: String, bytes: SharedBytes) -> io::Result<()> {
        (**self).write_shared_asset(name, bytes)
    }
}

impl ExportSink for HashMap<String, Vec<u8>> {
    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.write_owned_asset(name.to_owned(), bytes.to_vec())
    }

    fn write_owned_asset(&mut self, name: String, bytes: Vec<u8>) -> io::Result<()> {
        self.insert(name, bytes);
        Ok(())
    }

    fn write_shared_asset(&mut self, name: String, bytes: SharedBytes) -> io::Result<()> {
        self.write_owned_asset(name, bytes.into_vec())
    }
}

impl ExportSink for &mut HashMap<String, Vec<u8>> {
    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        (**self).write_asset(name, bytes)
    }

    fn write_owned_asset(&mut self, name: String, bytes: Vec<u8>) -> io::Result<()> {
        (**self).write_owned_asset(name, bytes)
    }

    fn write_shared_asset(&mut self, name: String, bytes: SharedBytes) -> io::Result<()> {
        (**self).write_shared_asset(name, bytes)
    }
}
