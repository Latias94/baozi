use std::cell::RefCell;
use std::io::{self, Write};
use std::rc::Rc;

use baozi::{
    ExportErrorKind, ExportedAssets,
    export::{ExportSink, StagedExportAsset},
};

#[derive(Default)]
struct Output {
    primary: Vec<u8>,
    sidecars: Vec<(String, Vec<u8>)>,
    sidecar_bytes: usize,
}

pub(super) struct BoundedSink {
    file_limit: usize,
    total_limit: usize,
    output: Rc<RefCell<Output>>,
}

impl BoundedSink {
    pub(super) fn new(file_limit: usize, total_limit: usize) -> Self {
        Self {
            file_limit,
            total_limit,
            output: Rc::default(),
        }
    }

    pub(super) fn into_assets(self, name: &str) -> ExportedAssets {
        let output = self.output.take();
        ExportedAssets::new(name, output.primary, output.sidecars)
    }

    fn store(&self, name: String, size: usize, bytes: impl FnOnce() -> Vec<u8>) -> io::Result<()> {
        let mut output = self.output.borrow_mut();
        let used = output.sidecar_bytes + output.primary.len();
        check_room(self.file_limit.min(self.total_limit - used), size)?;
        let primary_capacity_limit = self.total_limit - output.sidecar_bytes - size;
        if output.primary.capacity() > primary_capacity_limit {
            output.primary.shrink_to_fit();
            check_room(primary_capacity_limit, output.primary.capacity())?;
        }
        let bytes = bytes().into_boxed_slice().into_vec();
        output.sidecar_bytes += size;
        output.sidecars.push((name, bytes));
        Ok(())
    }
}

impl ExportSink for &BoundedSink {
    fn open_asset(&mut self, _name: &str) -> io::Result<Option<Box<dyn StagedExportAsset>>> {
        Ok(Some(Box::new(Primary {
            output: Rc::clone(&self.output),
            file_limit: self.file_limit,
            total_limit: self.total_limit,
            committed: false,
        })))
    }

    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.store(name.into(), bytes.len(), || bytes.to_vec())
    }

    fn write_owned_asset(&mut self, name: String, bytes: Vec<u8>) -> io::Result<()> {
        self.store(name, bytes.len(), || bytes)
    }
}

struct Primary {
    output: Rc<RefCell<Output>>,
    file_limit: usize,
    total_limit: usize,
    committed: bool,
}

impl Write for Primary {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut output = self.output.borrow_mut();
        let primary_limit = self.file_limit.min(self.total_limit - output.sidecar_bytes);
        let buffer = &mut output.primary;
        check_room(primary_limit - buffer.len(), bytes.len())?;
        let desired = buffer.len() + bytes.len();
        if desired > buffer.capacity() {
            let capacity = desired
                .max(buffer.capacity().saturating_mul(2))
                .min(primary_limit);
            buffer
                .try_reserve_exact(capacity - buffer.len())
                .map_err(io::Error::other)?;
            if buffer.capacity() > primary_limit {
                *buffer = Vec::new();
                return Err(io::ErrorKind::FileTooLarge.into());
            }
        }
        buffer.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl StagedExportAsset for Primary {
    fn commit(mut self: Box<Self>) -> io::Result<()> {
        self.committed = true;
        Ok(())
    }
}

impl Drop for Primary {
    fn drop(&mut self) {
        if !self.committed {
            self.output.borrow_mut().primary = Vec::new();
        }
    }
}

fn check_room(remaining: usize, additional: usize) -> io::Result<()> {
    if additional > remaining {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(())
}

pub(super) fn limit_exceeded(error: &ExportErrorKind) -> bool {
    match error {
        ExportErrorKind::Asset { source, .. } | ExportErrorKind::Io(source) => {
            source.kind() == io::ErrorKind::FileTooLarge
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_the_sum_of_primary_and_companion_writes() {
        let sink = BoundedSink::new(5, 5);
        let mut destination = &sink;
        let mut primary = destination.open_asset("model.gltf").unwrap().unwrap();
        primary.write_all(b"AB").unwrap();
        destination
            .write_owned_asset("model.bin".into(), b"CDE".to_vec())
            .unwrap();
        assert_eq!(
            primary.write(b"!").unwrap_err().kind(),
            io::ErrorKind::FileTooLarge
        );
        assert_eq!(
            destination
                .write_asset("extra.bin", b"!")
                .unwrap_err()
                .kind(),
            io::ErrorKind::FileTooLarge
        );
        primary.commit().unwrap();
        let assets = sink.into_assets("model.gltf");
        assert_eq!(assets.primary, b"AB");
        assert_eq!(assets.sidecars, [("model.bin".into(), b"CDE".to_vec())]);
    }

    #[test]
    fn rejects_oversized_assets_even_when_the_total_has_room() {
        let sink = BoundedSink::new(3, 8);
        let mut destination = &sink;
        let mut primary = destination.open_asset("model.gltf").unwrap().unwrap();
        primary.write_all(b"AB").unwrap();
        assert_eq!(
            primary.write(b"CD").unwrap_err().kind(),
            io::ErrorKind::FileTooLarge
        );
        assert_eq!(
            destination
                .write_asset("borrowed.bin", b"1234")
                .unwrap_err()
                .kind(),
            io::ErrorKind::FileTooLarge
        );
        assert_eq!(
            destination
                .write_owned_asset("owned.bin".into(), b"1234".to_vec())
                .unwrap_err()
                .kind(),
            io::ErrorKind::FileTooLarge
        );
        primary.write_all(b"C").unwrap();
        destination.write_asset("model.bin", b"123").unwrap();
        primary.commit().unwrap();
        let assets = sink.into_assets("model.gltf");
        assert_eq!(assets.primary, b"ABC");
        assert_eq!(assets.sidecars, [("model.bin".into(), b"123".to_vec())]);
    }

    #[test]
    fn reclaims_spare_payload_capacity_when_a_bundle_fills_the_budget() {
        let sink = BoundedSink::new(12, 16);
        let mut destination = &sink;
        let mut primary = destination.open_asset("model.gltf").unwrap().unwrap();
        primary.write_all(b"abcdef").unwrap();
        primary.write_all(b"gh").unwrap();
        assert!(sink.output.borrow().primary.capacity() > 8);

        let mut sidecar = Vec::with_capacity(32);
        sidecar.extend_from_slice(b"12345678");
        destination
            .write_owned_asset("model.bin".into(), sidecar)
            .unwrap();
        {
            let output = sink.output.borrow();
            assert_eq!(
                output.primary.capacity() + output.sidecars[0].1.capacity(),
                16
            );
        }

        primary.commit().unwrap();
        let assets = sink.into_assets("model.gltf");
        assert_eq!(assets.primary, b"abcdefgh");
        assert_eq!(
            assets.sidecars,
            [("model.bin".into(), b"12345678".to_vec())]
        );
    }
}
