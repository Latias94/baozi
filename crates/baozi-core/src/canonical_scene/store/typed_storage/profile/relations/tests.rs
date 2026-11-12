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

fn domain(lineage: &LineageSegment) -> ProfileSegmentAddressDomain {
    ProfileSegmentAddressDomain::new(0, lineage.nonce, 0, lineage.provenance.len() as u32)
}

fn text(pool: &mut String, value: &str) -> TextRange {
    let range = TextRange(TableRange::new(pool.len(), value.len()));
    pool.push_str(value);
    range
}

fn lineage() -> LineageSegment {
    let mut pool = String::new();
    let resources = vec![StoredResource {
        identity: text(&mut pool, "fixtures/profile"),
        stability: StoredResourceStability::SessionOpaque(SessionOpaqueReason::CallerLabel),
    }];
    let sources = (0..2)
        .map(|index| StoredSource {
            resource: 0,
            format: text(&mut pool, "org.baozi.fixture"),
            locator: StoredSourceLocator::Indexed {
                kind: SourceObjectKind::Document,
                index,
            },
            display_name: None,
            content_digest: None,
        })
        .collect();
    let mut lineage = LineageSegment {
        nonce: ProfileSegmentNonce::from_stored(41).unwrap(),
        resources,
        sources,
        provenance: vec![
            StoredProvenance {
                kind: StoredProvenanceKind::Source(0),
                depth: 1,
                parents: TableRange::new(0, 0),
            },
            StoredProvenance {
                kind: StoredProvenanceKind::Source(1),
                depth: 2,
                parents: TableRange::new(0, 1),
            },
            StoredProvenance {
                kind: StoredProvenanceKind::Operation(0),
                depth: 3,
                parents: TableRange::new(1, 2),
            },
        ],
        operations: vec![StoredOperation {
            kind: StoredOperationKind::Generated,
            options: OptionsDigest::sha256([0; crate::provenance::DIGEST_LEN]),
            evidence: TableRange::new(0, 0),
        }],
        evidence: vec![],
        parents: vec![],
        text: pool,
        wide_value_count: 2,
        digest_byte_count: crate::provenance::DIGEST_LEN,
    };
    let domain = domain(&lineage);
    lineage.parents = vec![
        domain.reference(0).unwrap(),
        domain.reference(0).unwrap(),
        domain.reference(1).unwrap(),
    ];
    lineage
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
        attributes: 0,
        mesh_instances: 0,
        skins: 0,
        morph_definitions: 0,
        morph_deltas: 0,
        animation_clips: 0,
        animation_channels: 0,
    })
    .unwrap()
}

#[test]
fn parent_address_closure_needs_no_depth_scratch_or_allocation() {
    let lineage = lineage();
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(
            validate_parent_relations(&mut control, &[], 0, &lineage, 0),
            Ok(Ok(true)),
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(control.completed, 6);
    assert_eq!(lineage.provenance[2].depth, 3);
}

#[test]
fn parent_addresses_observe_control_without_mutating_source_lineage() {
    let lineage = lineage();
    let original = lineage.parents.clone();
    let mut complete = Control::default();
    assert_eq!(
        validate_parent_relations(&mut complete, &[], 0, &lineage, 0),
        Ok(Ok(true)),
    );
    for position in 0..complete.completed {
        let mut reject = Control {
            reject_before: Some(position),
            ..Control::default()
        };
        assert_eq!(
            validate_parent_relations(&mut reject, &[], 0, &lineage, 0),
            Err(position),
        );
        let mut stop = Control {
            stop_before: Some(position),
            ..Control::default()
        };
        assert_eq!(
            validate_parent_relations(&mut stop, &[], 0, &lineage, 0),
            Ok(Ok(false)),
        );
        assert_eq!(reject.completed, position);
        assert_eq!(stop.completed, position);
        assert_eq!(lineage.parents, original);
    }
}

#[test]
fn parent_address_rejects_another_segment_and_an_out_of_range_local() {
    let mut lineage = lineage();
    let foreign_segment = ProfileSegmentAddressDomain::new(1, lineage.nonce, 0, 3);
    lineage.parents[0] = foreign_segment.reference(0).unwrap();
    assert_eq!(
        validate_parent_relations(&mut Control::default(), &[], 0, &lineage, 0),
        Ok(Err(ProfileRelationError::Invariant)),
    );
    let oversized_local_domain = ProfileSegmentAddressDomain::new(0, lineage.nonce, 0, 4);
    lineage.parents[0] = oversized_local_domain.reference(3).unwrap();
    assert_eq!(
        validate_parent_relations(&mut Control::default(), &[], 0, &lineage, 0),
        Ok(Err(ProfileRelationError::Invariant)),
    );
}

#[test]
fn sibling_segment_nonce_cannot_resolve_in_the_current_branch() {
    let mut lineage = lineage();
    let sibling =
        ProfileSegmentAddressDomain::new(0, ProfileSegmentNonce::from_stored(42).unwrap(), 0, 3);
    lineage.parents[0] = sibling.reference(0).unwrap();
    assert_eq!(
        validate_parent_relations(&mut Control::default(), &[], 0, &lineage, 0),
        Ok(Err(ProfileRelationError::Invariant)),
    );
    assert!(ProfileRelationError::Invariant.into_authoring().is_none());
}

#[test]
fn parent_address_must_precede_its_child_and_follow_the_previous_parent() {
    let mut lineage = lineage();
    lineage.parents[2] = domain(&lineage).reference(2).unwrap();
    assert_eq!(
        validate_parent_relations(&mut Control::default(), &[], 0, &lineage, 0),
        Ok(Err(ProfileRelationError::Invariant)),
    );
    lineage.parents[2] = lineage.parents[1];
    assert_eq!(
        validate_parent_relations(&mut Control::default(), &[], 0, &lineage, 0),
        Ok(Err(ProfileRelationError::Invariant)),
    );
    lineage.parents[1] = domain(&lineage).reference(1).unwrap();
    assert_eq!(
        validate_parent_relations(&mut Control::default(), &[], 0, &lineage, 0),
        Ok(Err(ProfileRelationError::Invariant)),
    );
}

#[test]
fn source_parents_reject_operations_and_depths_must_follow_actual_parent_rows() {
    let mut lineage = lineage();
    lineage.provenance[0].kind = StoredProvenanceKind::Operation(0);
    assert_eq!(
        validate_parent_relations(&mut Control::default(), &[], 0, &lineage, 0),
        Ok(Err(ProfileRelationError::Invariant)),
    );
    lineage.provenance[0].kind = StoredProvenanceKind::Source(0);
    for (node, depth) in [(0, 0), (0, 2), (1, 1), (1, 3), (2, 2), (2, 4)] {
        let original = lineage.provenance[node].depth;
        lineage.provenance[node].depth = depth;
        assert_eq!(
            validate_parent_relations(&mut Control::default(), &[], 0, &lineage, 0),
            Ok(Err(ProfileRelationError::Invariant)),
        );
        lineage.provenance[node].depth = original;
    }
}

#[test]
fn owner_coverage_uses_actual_ranges_without_requiring_physical_owner_order() {
    let lineage = lineage();
    let domain = domain(&lineage);
    let attachments = [
        domain.reference(0).unwrap(),
        domain.reference(1).unwrap(),
        domain.reference(2).unwrap(),
    ];
    let owners = [
        StoredProfileOwner {
            owner: CanonicalProfileOwner::Scene,
            attachments: TableRange::new(1, 1),
            maximum_depth: 2,
        },
        StoredProfileOwner {
            owner: CanonicalProfileOwner::SyntheticRoot,
            attachments: TableRange::new(0, 1),
            maximum_depth: 1,
        },
        StoredProfileOwner {
            owner: CanonicalProfileOwner::Node(1),
            attachments: TableRange::new(2, 1),
            maximum_depth: 3,
        },
    ];
    assert_eq!(
        owner_attachments(&owners, &attachments, owner_layout(), 0),
        Ok(&attachments[1..2]),
    );
    assert_eq!(
        owner_attachments(&owners, &attachments, owner_layout(), 1),
        Ok(&attachments[..1]),
    );
}

#[test]
fn missing_owner_preserves_its_canonical_typed_detail() {
    let result = owner_attachments(&[], &[], owner_layout(), 2);
    assert_eq!(
        result,
        Err(ProfileRelationError::MissingOwner {
            owner: CanonicalProfileOwner::Node(1),
        }),
    );
    assert!(matches!(
        result.unwrap_err().into_authoring(),
        Some(ProfileAuthoringSemanticError::MissingOwnerProvenance {
            owner: CanonicalProfileOwner::Node(1),
        }),
    ));
    let missing_slot = [StoredProfileOwner {
        owner: CanonicalProfileOwner::Scene,
        attachments: TableRange::new(0, 0),
        maximum_depth: 0,
    }];
    assert_eq!(
        owner_attachments(&missing_slot, &[], owner_layout(), 0),
        Err(ProfileRelationError::MissingOwner {
            owner: CanonicalProfileOwner::Scene,
        }),
    );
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
        validate_metadata_owners(&mut Control::default(), &entries, owner_layout(), 2),
        Ok(Ok(true)),
    );
    for source in [2, u32::MAX] {
        entries[2].owner = CanonicalMetadataOwner::SourceObject(source);
        assert_eq!(
            validate_metadata_owners(&mut Control::default(), &entries, owner_layout(), 2),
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
            validate_metadata_owners(&mut reject, &entries, owner_layout(), 1),
            Err(position),
        );
        let mut stop = Control {
            stop_before: Some(position),
            ..Control::default()
        };
        assert_eq!(
            validate_metadata_owners(&mut stop, &entries, owner_layout(), 1),
            Ok(Ok(false)),
        );
        assert_eq!(reject.completed, position);
        assert_eq!(stop.completed, position);
    }
}
