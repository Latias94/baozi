#![cfg(all(feature = "obj", feature = "ply"))]

use std::sync::{Arc, Mutex};

use baozi_format_mesh::{ObjImporter, PlyImporter};
use baozi_import::{CancellationToken, ImportErrorKind, Importer};

#[test]
fn reports_throttled_obj_and_ply_progress_and_honors_callback_cancellation() {
    let obj = format!(
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n{}",
        "# padded OBJ line\n".repeat(60_000)
    );
    let ply = format!(
        "ply\nformat ascii 1.0\nelement vertex 16384\nproperty float x\nproperty float y\nproperty float z\nend_header\n{}",
        "0 0 0\n".repeat(16_384)
    );

    for (name, bytes, stage) in [
        ("progress.obj", obj.as_bytes(), "obj-parse"),
        ("progress.ply", ply.as_bytes(), "ply-body"),
    ] {
        for cancel in [false, true] {
            let fractions = Arc::new(Mutex::new(Vec::new()));
            let observed = fractions.clone();
            let token = CancellationToken::new();
            let import = Importer::default()
                .with_format(ObjImporter)
                .with_format(PlyImporter)
                .with_cancellation(token.clone())
                .with_progress(move |event| {
                    if event.stage == stage {
                        let fraction = event.fraction.unwrap();
                        observed.lock().unwrap().push(fraction);
                        if cancel && fraction > 0.0 && fraction < 1.0 {
                            token.cancel();
                        }
                    }
                });
            let result = import.read_bytes(name, bytes);
            let fractions = fractions.lock().unwrap();
            assert_eq!(fractions.first(), Some(&0.0));
            assert!(fractions.windows(2).all(|pair| pair[0] < pair[1]));
            if cancel {
                assert!(matches!(
                    result.unwrap_err().kind(),
                    ImportErrorKind::Cancelled
                ));
                assert_eq!(fractions.len(), 2);
            } else {
                result.unwrap();
                assert!((4..=21).contains(&fractions.len()));
                assert_eq!(fractions.last(), Some(&1.0));
                if stage == "ply-body" {
                    assert_eq!(*fractions, [0.0, 0.25, 0.5, 0.75, 1.0]);
                }
            }
        }
    }
}
