#![cfg(all(feature = "fs", not(target_family = "wasm")))]

use std::{fmt, fs, io, io::Write};

use baozi_core::Scene;
use baozi_export::{
    ExportContext, ExportError, ExportErrorKind, ExportFormatInfo, ExportRegistry, Exporter,
    FormatExporter,
};

struct PrimaryEncoder<Encode>(Encode);

impl<Encode> FormatExporter for PrimaryEncoder<Encode>
where
    Encode: Fn(&mut dyn Write) -> Result<(), ExportError> + Send + Sync + 'static,
{
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("primary", "Test primary", &["model"])
    }

    fn export(
        &self,
        _scene: &Scene,
        _context: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        (self.0)(writer)
    }
}

fn exporter(
    encode: impl Fn(&mut dyn Write) -> Result<(), ExportError> + Send + Sync + 'static,
) -> Exporter {
    let mut exporter = Exporter::new(ExportRegistry::new());
    exporter.register(PrimaryEncoder(encode)).unwrap();
    exporter
}

#[test]
fn native_primary_does_not_retry_a_failed_open_if_the_directory_appears() {
    const PARENT: &str = "created_after_first_write";
    let folder = tempfile::tempdir().unwrap();
    let missing_parent = folder.path().join(PARENT);
    let path = missing_parent.join("asset.model");
    let expected = fs::File::create(&path).unwrap_err();
    let expected_kind = expected.kind();
    let exporter = exporter(move |writer| {
        assert_eq!(writer.write(b"first").unwrap_err().kind(), expected_kind);
        fs::create_dir(&missing_parent).unwrap();
        writer.write_all(b"second")?;
        Ok(())
    });
    let error = exporter.export_to_file(&path, &Scene::new()).unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::Asset { name, source }
            if name == "asset.model" && source.kind() == expected_kind
                && source.to_string().contains(&expected.to_string())
                && source.to_string().contains(PARENT)),
        "{error:?}"
    );
    assert_eq!(path.parent().unwrap().read_dir().unwrap().count(), 0);
}

#[test]
fn native_primary_does_not_relabel_an_encoder_error_after_a_failed_open() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("missing").join("asset.model");
    let exporter = exporter(|writer| {
        assert_eq!(
            writer.write(b"first").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        Err(io::Error::other(fmt::Error).into())
    });
    let error = exporter.export_to_file(&path, &Scene::new()).unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::Io(source)
            if source.get_ref().is_some_and(|source| source.is::<fmt::Error>())),
        "{error:?}"
    );
    assert!(!path.exists());
}
