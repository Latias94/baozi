use baozi::{CancellationToken, ImportError, Importer, import::ImportErrorKind};

fn main() -> Result<(), ImportError> {
    let token = CancellationToken::new();
    let importer = Importer::default()
        .with_cancellation(token.clone())
        .with_progress(|event| eprintln!("{} {}", event.stage, event.path));
    let bytes = b"solid example\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n";
    let report = importer.read_bytes("mesh.stl", bytes)?;
    for diagnostic in report.diagnostics {
        eprintln!("{} {}", diagnostic.code, diagnostic.message);
    }
    token.cancel();
    match importer.read_bytes("mesh.stl", bytes) {
        Err(error) if matches!(error.kind(), ImportErrorKind::Cancelled) => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(ImportError::invalid_data("expected cancellation")),
    }
}
