use std::collections::BTreeSet;

use crate::history::ReceiptIndex;
use crate::{ArtifactRole, Session, SessionArtifactRef, SessionErrorKind};

use super::{
    Maintenance, MemoryStore, ObjectKind, SessionControl, Store, object_id, sha256_hex, valid_id,
};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod fs;

#[test]
fn object_addresses_match_the_wire_format() {
    let expected = "6868c25e7a2bd6449ba6ee8e76c8fed732ee0e491477b21668a6a0e9a270f7d7";
    assert_eq!(object_id(ObjectKind::Asset, b"a\0b"), expected);
    let kinds = [
        ObjectKind::RecipeRev,
        ObjectKind::Commit,
        ObjectKind::Asset,
        ObjectKind::Artifact,
        ObjectKind::Receipt,
        ObjectKind::ReceiptIndex,
        ObjectKind::InputProtection,
    ];
    assert_eq!(
        kinds
            .map(|kind| object_id(kind, b"a\0b"))
            .into_iter()
            .collect::<BTreeSet<_>>()
            .len(),
        7
    );
    for invalid in [
        "",
        "../HEAD",
        &"A".repeat(64),
        &"é".repeat(32),
        &"a".repeat(63),
        &"a".repeat(65),
    ] {
        assert!(!valid_id(invalid));
    }
}

#[test]
fn memory_handles_share_storage_and_generate_distinct_ids() {
    let control = SessionControl::default();
    let memory = MemoryStore::new();
    let another = MemoryStore::new();
    let original = memory.head(&control).unwrap();
    assert_eq!(original.commit_seq, 0);
    assert!(valid_id(&original.store_instance_id));
    assert_ne!(
        original.store_instance_id,
        another.head(&control).unwrap().store_instance_id
    );
    assert_eq!(memory.clone().head(&control).unwrap(), original);
    assert_eq!(
        MemoryStore::with_instance_id("bad").unwrap_err().kind,
        SessionErrorKind::InvalidRequest
    );

    let store = Store::from(memory);
    let maint = store.maint(false, &control).unwrap();
    let id = maint.put_object(ObjectKind::Asset, b"shared").unwrap();
    assert_eq!(maint.put_object(ObjectKind::Asset, b"shared").unwrap(), id);
    assert!(
        maint
            .get_object(ObjectKind::Asset, &id)
            .unwrap()
            .ptr_eq(&maint.get_object(ObjectKind::Asset, &id).unwrap())
    );
    assert_eq!(
        maint
            .get_object(ObjectKind::Artifact, &id)
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );
    assert_eq!(
        maint
            .get_object(ObjectKind::Asset, "../../HEAD")
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );
}

#[test]
fn memory_writes_require_writable_control_and_an_exclusive_commit_for_head() {
    let control = SessionControl::default();
    let read_only = SessionControl {
        read_only: true,
        ..control.clone()
    };
    let store = Store::from(MemoryStore::with_instance_id("1".repeat(64)).unwrap());
    let maint = store.maint(false, &read_only).unwrap();
    assert_eq!(
        maint
            .put_object(ObjectKind::Asset, b"denied")
            .unwrap_err()
            .kind,
        SessionErrorKind::ReadOnly
    );
    assert_eq!(
        maint.commit(true, &control).err().unwrap().kind,
        SessionErrorKind::ReadOnly
    );
    let commit = maint.commit(false, &read_only).unwrap();
    let before = commit.read_head().unwrap();
    assert_eq!(
        commit.write_head(&before).unwrap_err().kind,
        SessionErrorKind::ReadOnly
    );
    drop(commit);
    drop(maint);

    let maint = store.maint(false, &control).unwrap();
    let commit = maint.commit(true, &control).unwrap();
    let mut next = commit.read_head().unwrap();
    next.public.store_instance_id = "2".repeat(64);
    assert_eq!(commit.write_head(&next).unwrap(), None);
    drop(commit);
    drop(maint);
    assert_eq!(store.head(&control).unwrap(), next.public);
}

#[test]
fn memory_caps_pins_and_preserves_pinned_objects_during_sweep() {
    let control = SessionControl::default();
    let generation = "3".repeat(64);
    let store = Store::from(MemoryStore::with_instance_id(generation.clone()).unwrap());
    let maint = store.maint(true, &control).unwrap();
    let _commit = maint.commit(true, &control).unwrap();
    let old = artifact(&maint, &generation, b"old");
    let live = artifact(&maint, &generation, b"live");
    maint
        .pin(&generation, &[old.clone(), live.clone()], 1)
        .unwrap();
    assert_eq!(
        maint.pins(&generation).unwrap().as_slice(),
        std::slice::from_ref(&live)
    );
    let first = maint
        .sweep(&generation, &BTreeSet::new(), false, &control)
        .unwrap();
    assert_eq!(first.removed_objects, 1);
    assert_eq!(first.removed_pins, 0);
    assert_eq!(
        maint
            .artifact_chunk(&live.object_id, live.byte_len, &live.sha256, 1, 3)
            .unwrap(),
        b"ive"
    );
    assert!(
        maint
            .get_object(ObjectKind::Artifact, &old.object_id)
            .is_err()
    );

    let cleared = maint
        .sweep(&generation, &BTreeSet::new(), true, &control)
        .unwrap();
    assert_eq!(cleared.removed_objects, 1);
    assert_eq!(cleared.removed_pins, 1);
    assert!(maint.pins(&generation).unwrap().is_empty());
}

#[test]
fn recreate_at_genesis_binds_an_empty_index_in_a_distinct_generation() {
    let control = SessionControl::default();
    let explicit = "a".repeat(64);
    let store = Store::from(MemoryStore::with_instance_id(explicit.clone()).unwrap());
    let recovered = Session::new(store.clone()).recover(true, &control).unwrap();
    assert!(recovered.recreated);
    assert_eq!(recovered.head.commit_seq, 0);
    assert_ne!(recovered.head.store_instance_id, explicit);
    let maint = store.maint(false, &control).unwrap();
    let head = maint.commit(false, &control).unwrap().read_head().unwrap();
    assert!(head.receipt_index_object.is_some());
    assert!(
        ReceiptIndex::load(&maint, &head)
            .unwrap()
            .entries
            .is_empty()
    );
}

fn artifact(maint: &Maintenance<'_>, instance_id: &str, payload: &[u8]) -> SessionArtifactRef {
    let mut artifact = SessionArtifactRef {
        store_instance_id: String::new(),
        artifact_id: String::new(),
        object_id: maint.put_object(ObjectKind::Artifact, payload).unwrap(),
        role: ArtifactRole::Export,
        filename: "output.bin".into(),
        byte_len: payload.len() as u64,
        sha256: sha256_hex(payload),
        source_revisions: Vec::new(),
        input_protection: None,
    };
    artifact.rotate(instance_id);
    artifact
}
