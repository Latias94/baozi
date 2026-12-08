//! Checks that disk observation and the primer registry survive source edits.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::collections::BTreeSet;

use baozi_model::recipe::metadata;
use baozi_session::{MemoryStore, Session, SessionControl, registry};
use serde_json::json;

#[test]
fn describe_index_and_model_metadata_are_bijective() {
    let description = registry::describe(None).unwrap();
    let ops = description["node_ops"].as_array().unwrap();
    let described: BTreeSet<_> = ops
        .iter()
        .map(|operation| operation["name"].as_str().unwrap())
        .collect();
    let metadata = metadata::node_ops();
    let modeled: BTreeSet<_> = metadata.iter().map(|operation| operation.name).collect();
    assert_eq!(modeled.len(), metadata.len(), "duplicate model descriptor");
    assert_eq!(described.len(), ops.len(), "duplicate registry description");
    assert_eq!(described, modeled);
    for op in [
        "loft",
        "subdivide",
        "deform",
        "collision_proxy",
        "project_decal",
    ] {
        assert!(described.contains(op), "missing {op}");
    }
    assert!(
        description["topics"]
            .as_array()
            .unwrap()
            .contains(&json!("primer"))
    );
}

#[test]
fn describe_primer_uses_the_same_text_without_a_recipe() {
    let session = Session::new(MemoryStore::default());
    let receipt = session
        .execute_json(
            r#"{"tool":"query","action":"describe","op":"primer"}"#,
            &SessionControl::default(),
        )
        .unwrap();
    assert_eq!(receipt.head.commit_seq, 0);
    assert_eq!(receipt.data, registry::describe(Some("primer")).unwrap());
    let primer = receipt.data["primer"].as_str().unwrap();
    assert!(!primer.trim().is_empty() && primer.len() <= 8_000);
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod disk {
    use std::fs;

    use baozi_session::{
        DiskRecipeBinding, DiskRecipeObservation, DiskRecipeSnapshot, SessionBudget,
    };

    use super::*;

    #[test]
    fn a_broken_entry_fingerprints_both_previously_loaded_and_new_imports() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let entry = dir.join("main.bzi");
        let rotor = dir.join("rotor.bzi");
        fs::write(
            &rotor,
            "bzi 1\npart make() -> shape { box(1cm, 1cm, 1cm) }\n",
        )
        .unwrap();
        fs::write(
            &entry,
            "bzi 1\nuse \"./rotor.bzi\" as rotor\nbody = rotor.make()\nnode { source: body }\n",
        )
        .unwrap();
        let budget = SessionBudget::default();
        let control = SessionControl::default();
        let binding = DiskRecipeSnapshot::load(&entry, &[], &budget, &control)
            .unwrap()
            .binding;
        assert_eq!(binding.module_paths, ["rotor.bzi"]);
        let mut legacy = serde_json::to_value(&binding).unwrap();
        legacy.as_object_mut().unwrap().remove("module_paths");
        let legacy: DiskRecipeBinding = serde_json::from_value(legacy).unwrap();
        assert!(legacy.module_paths.is_empty());
        assert!(matches!(
            DiskRecipeSnapshot::observe(&entry, Some(&legacy), &budget, &control).unwrap(),
            DiskRecipeObservation::Unchanged
        ));

        fs::create_dir(dir.join("nested")).unwrap();
        let wrapper = dir.join("nested/wrapper.bzi");
        let leaf = dir.join("leaf.bzi");
        let ignored = dir.join("ignored.bzi");
        fs::write(&leaf, b"bzi 1\n\xff").unwrap();
        fs::write(&wrapper, "bzi 1\nuse \"../leaf.bzi\" as leaf\n").unwrap();
        fs::write(
            &entry,
            concat!(
                "bzi 1\n@\n",
                "use \"./nested/wrapper.bzi\" as wrapper; # use \"./ignored.bzi\" as ignored\n",
                "let comment = \";use \\\"./ignored.bzi\\\"\"\n",
            ),
        )
        .unwrap();
        let observe = || {
            let DiskRecipeObservation::Invalid {
                fingerprint,
                diagnostic,
            } = DiskRecipeSnapshot::observe(&entry, Some(&binding), &budget, &control).unwrap()
            else {
                panic!("expected a broken entry");
            };
            assert_eq!(diagnostic.file, "main.bzi");
            assert_eq!((diagnostic.line, diagnostic.column), (Some(2), Some(1)));
            assert_eq!(diagnostic.message, "unexpected text character");
            fingerprint
        };
        let first = observe();
        assert_ne!(first, binding.fingerprint);
        fs::write(&ignored, "bzi 1\n").unwrap();
        assert_eq!(first, observe());
        fs::write(&rotor, "bzi 1\n@").unwrap();
        let second = observe();
        assert_ne!(first, second);
        fs::write(&leaf, b"bzi 1\n\xfe").unwrap();
        assert_ne!(second, observe());
    }

    #[cfg(unix)]
    #[test]
    fn the_fallback_ignores_symlinks_and_imports_outside_the_entry_directory() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let dir = parent.join("workspace");
        fs::create_dir(&dir).unwrap();
        let entry = dir.join("main.bzi");
        let outside = parent.join("outside.bzi");
        fs::write(&outside, "bzi 1\n").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("alias.bzi")).unwrap();
        fs::write(
            &entry,
            concat!(
                "bzi 1\n@\n",
                "use \"./alias.bzi\" as alias\n",
                "use \"../outside.bzi\" as outside\n"
            ),
        )
        .unwrap();
        let observe = || {
            let DiskRecipeObservation::Invalid { fingerprint, .. } = DiskRecipeSnapshot::observe(
                &entry,
                None,
                &SessionBudget::default(),
                &SessionControl::default(),
            )
            .unwrap() else {
                panic!("expected a broken entry");
            };
            fingerprint
        };
        let first = observe();
        fs::write(&outside, "bzi 1\n@\n").unwrap();
        assert_eq!(first, observe());
    }
}
