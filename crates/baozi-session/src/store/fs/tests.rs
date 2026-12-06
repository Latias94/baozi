use std::io;
use std::sync::Arc;

use super::{FaultPoint, FsStore};
use crate::SessionControl;

#[test]
fn initialization_reports_sync_failure_after_visible_head() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("store");
    let store = FsStore::init_inner(
        &path,
        None,
        Some(Arc::new(|point| {
            if point == FaultPoint::AfterInitHeadRenameBeforeDirSync {
                return Err(io::Error::other("directory sync interrupted"));
            }
            Ok(())
        })),
    )
    .unwrap();
    let warning = store.durability_warning().unwrap();
    assert!(warning.contains("initial HEAD was published"));
    assert!(warning.contains("directory sync interrupted"));
    let control = SessionControl::default();
    let reopened = FsStore::open(&path).unwrap();
    assert_eq!(
        store.head(&control).unwrap(),
        reopened.head(&control).unwrap()
    );
    assert_eq!(reopened.durability_warning(), None);
}
