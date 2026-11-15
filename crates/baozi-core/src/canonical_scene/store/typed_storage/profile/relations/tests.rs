use super::*;
use crate::canonical_scene::store::production::ProfileOwnerCounts;
#[derive(Default)]
struct Control {
    completed: usize,
    reject_before: Option<usize>,
    stop_before: Option<usize>,
}

impl TypedStorageValidationControl for Control {
    type Error = usize;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        if self.reject_before == Some(self.completed) {
            return Err(self.completed);
        }
        if self.stop_before == Some(self.completed) {
            return Ok(None);
        }
        let result = action();
        self.completed += 1;
        Ok(Some(result))
    }
}

fn owner_layout() -> ProfileOwnerLayout {
    ProfileOwnerLayout::try_new(ProfileOwnerCounts {
        nodes: 1,
        cameras: 0,
        lights: 0,
        images: 0,
        samplers: 0,
        textures: 0,
        texture_bindings: 0,
        materials: 0,
        logical_meshes: 0,
        primitives: 0,

        mesh_instances: 0,
        skins: 0,
        morph_definitions: 0,
        morph_deltas: 0,
        animation_clips: 0,
        animation_channels: 0,
    })
    .unwrap()
}

fn entry(owner: CanonicalMetadataOwner) -> StoredMetadataEntry {
    StoredMetadataEntry {
        owner,
        key: TextRange(TableRange::new(0, 0)),
        value: StoredMetadataValue::U64(TableRange::new(0, 1)),
    }
}

#[test]
fn source_metadata_has_its_own_membership_domain() {
    let mut entries = [
        entry(CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene)),
        entry(CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(
            1,
        ))),
        entry(CanonicalMetadataOwner::SourceObject(1)),
    ];
    assert_eq!(
        validate_metadata_owners(
            &mut Control::default(),
            &entries,
            owner_layout(),
            2,
            |_, _| false
        ),
        Ok(Ok(true)),
    );
    for source in [2, u32::MAX] {
        entries[2].owner = CanonicalMetadataOwner::SourceObject(source);
        assert_eq!(
            validate_metadata_owners(
                &mut Control::default(),
                &entries,
                owner_layout(),
                2,
                |_, _| false
            ),
            Ok(Err(ProfileRelationError::Invariant)),
        );
    }
}

#[test]
fn metadata_entity_membership_rejects_synthetic_node_zero_and_absent_domains() {
    for owner in [
        CanonicalProfileOwner::Node(0),
        CanonicalProfileOwner::Node(2),
        CanonicalProfileOwner::Camera(0),
    ] {
        assert_eq!(
            validate_metadata_owners(
                &mut Control::default(),
                &[entry(CanonicalMetadataOwner::Entity(owner))],
                owner_layout(),
                2,
                |_, _| false,
            ),
            Ok(Err(ProfileRelationError::Invariant)),
        );
    }
}

#[test]
fn metadata_membership_observes_control_for_each_actual_entry() {
    let entries = [
        entry(CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene)),
        entry(CanonicalMetadataOwner::SourceObject(0)),
    ];
    for position in 0..entries.len() {
        let mut reject = Control {
            reject_before: Some(position),
            ..Control::default()
        };
        assert_eq!(
            validate_metadata_owners(&mut reject, &entries, owner_layout(), 1, |_, _| false),
            Err(position),
        );
        let mut stop = Control {
            stop_before: Some(position),
            ..Control::default()
        };
        assert_eq!(
            validate_metadata_owners(&mut stop, &entries, owner_layout(), 1, |_, _| false),
            Ok(Ok(false)),
        );
        assert_eq!(reject.completed, position);
        assert_eq!(stop.completed, position);
    }
}
