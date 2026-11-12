use super::public_metadata_read::build_metadata_scene;
use super::{test_account, test_factory};
use crate::{SourceOriginLookupError, ValidatedScene};

#[test]
fn direct_origins_are_sparse_borrowed_and_use_canonical_node_mapping() {
    let factory = test_factory();
    let parts = build_metadata_scene(test_account(&factory, 2048));
    let scene = ValidatedScene::from_node_scene(parts.scene);
    let allocations = allocation_counter::measure(|| {
        assert_eq!(scene.source_origin(scene.metadata_owner()), Ok(None));
        let first = scene.nodes().next().unwrap();
        assert_eq!(scene.source_origin(first.metadata_owner()), Ok(None));
        let declared = scene.nodes().nth(1).unwrap();
        let source = scene
            .source_origin(declared.metadata_owner())
            .unwrap()
            .unwrap();
        assert_eq!(source.index(), 1);
        assert_eq!(source.resource().identity(), "models/buffer.bin");
        assert_eq!(source, scene.source_identities().nth(1).unwrap());
        assert_eq!(source.metadata_entries().count(), 1);
    });
    assert_eq!(allocations.count_total, 0);
    drop((scene, parts.report));
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn origin_lookup_rejects_tokens_from_another_generation_even_when_no_origin_exists() {
    let factory = test_factory();
    let first = build_metadata_scene(test_account(&factory, 2048));
    let second = build_metadata_scene(test_account(&factory, 2048));
    let first_scene = ValidatedScene::from_node_scene(first.scene);
    let second_scene = ValidatedScene::from_node_scene(second.scene);
    assert_eq!(
        second_scene.source_origin(first_scene.metadata_owner()),
        Err(SourceOriginLookupError::GenerationMismatch {
            expected: second_scene.generation(),
            actual: first_scene.generation(),
        })
    );
    assert!(matches!(
        second_scene.source_origin(first_scene.nodes().nth(1).unwrap().metadata_owner()),
        Err(SourceOriginLookupError::GenerationMismatch { .. })
    ));
    drop((first_scene, second_scene, first.report, second.report));
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
