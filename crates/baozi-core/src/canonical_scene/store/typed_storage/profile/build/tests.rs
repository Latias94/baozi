use std::convert::Infallible;

use super::super::owner::{ProfileOwnerCounts, ProfileOwnerLayout};
use super::*;
use crate::canonical_scene::store::production::{
    CanonicalAuthoringControl, LineageAuthoringBatch, MetadataAuthoringBatch,
    MetadataAuthoringEntry, ObservedResourceAuthoring, OwnerProvenanceAuthoring,
    ProfileAuthoringBatch, ProfileOwner, ProvenanceLocalId, ProvenanceOperationAuthoring,
    ResourceIdentityLocalId, SessionOpaqueReason, SourceIdentityAuthoring, SourceIdentityLocalId,
};
use crate::extension::{ExtensionArrayRef, ExtensionValueRef};
use crate::namespaced::NamespacedName;
use crate::provenance::{OptionsDigest, ResourceIdentity, SourceObjectKind};
use crate::{FormatId, SceneValidationLimits, SceneValidationWork};

#[derive(Default)]
struct Measure;

impl CanonicalAuthoringControl for Measure {
    type Error = Infallible;
    type Reservation = ();

    fn poll(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
    fn run_unit<R>(
        &mut self,
        _: SceneValidationWork,
        mut action: impl FnMut() -> R,
    ) -> Result<R, Infallible> {
        Ok(action())
    }
    fn reserve_scratch(&mut self, _: u64) -> Result<(), Infallible> {
        panic!("measurement must not allocate scratch")
    }
    fn validate_scratch(&mut self, _: &()) -> Result<(), Infallible> {
        panic!("measurement has no scratch")
    }
    fn resize_scratch(&mut self, _: &mut (), _: u64) -> Result<(), Infallible> {
        panic!("measurement has no scratch")
    }
}

#[derive(Default)]
struct Control {
    completed: u64,
    strings: u64,
    deny_before: Option<u64>,
}

impl TypedStorageBuildControl for Control {
    type Error = u64;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        if self.deny_before == Some(self.completed) {
            return Err(self.completed);
        }
        let value = action();
        self.completed += 1;
        Ok(value)
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        let value = self.run_unit(action)?;
        self.strings += 1;
        Ok(value)
    }
}

fn catalog() -> ProfileOwnerCatalog<'static> {
    ProfileOwnerCatalog::new(
        &[],
        ProfileOwnerLayout::try_new(ProfileOwnerCounts {
            nodes: 0,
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
        .unwrap(),
    )
}

#[test]
fn metadata_payloads_follow_producer_order_and_descriptors_only_compute_ranges() {
    let key_a = NamespacedName::new("test:a").unwrap();
    let key_b = NamespacedName::new("test:b").unwrap();
    let entries = [
        MetadataAuthoringEntry::new(
            ProfileOwner::SyntheticRoot,
            &key_a,
            ExtensionValueRef::F64(-0.0),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &key_a,
            ExtensionValueRef::F64(f64::from_bits(1)),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::SyntheticRoot,
            &key_b,
            ExtensionValueRef::U64(u64::MAX),
        ),
    ];
    let input = ProfileAuthoringBatch::new(
        LineageAuthoringBatch::new(&[], &[], &[], &[]),
        MetadataAuthoringBatch::new(&entries),
    );
    let construction = ProfileConstruction::measure(
        input,
        catalog(),
        SceneValidationLimits::default(),
        &mut Measure,
    )
    .unwrap();
    let mut buckets = vec![
        super::super::construction::MetadataOwnerBucket::default();
        construction.bucket_plan().desired_capacity()
    ];
    let plan = construction.metadata_plan();
    let mut control = Control::default();
    let (payloads, _, _) = plan
        .build(&construction, &mut buckets, &mut control)
        .unwrap();
    assert_eq!(
        payloads
            .f64s
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        [(-0.0_f64).to_bits(), 1]
    );
    assert_eq!(payloads.u64s, [u64::MAX]);
    assert_eq!(control.completed, plan.work().unwrap());
    assert_eq!(control.strings, plan.text_bytes() as u64);
    assert_eq!(
        buckets
            .iter()
            .map(|bucket| bucket.count)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    let mut cursor = MetadataDescriptorCursor::default();
    let first = cursor
        .entry(
            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::SyntheticRoot),
            key_a.as_str(),
            entries[0].value(),
        )
        .unwrap();
    let second = cursor
        .entry(
            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
            key_a.as_str(),
            entries[1].value(),
        )
        .unwrap();
    let third = cursor
        .entry(
            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::SyntheticRoot),
            key_b.as_str(),
            entries[2].value(),
        )
        .unwrap();
    assert!(cursor.matches(&payloads));
    let StoredMetadataValue::F64(first) = first.value else {
        panic!("f64 tag changed")
    };
    let StoredMetadataValue::F64(second) = second.value else {
        panic!("f64 tag changed")
    };
    let StoredMetadataValue::U64(third) = third.value else {
        panic!("u64 tag changed")
    };
    assert_eq!(first.start(), 0);
    assert_eq!(second.start(), 1);
    assert_eq!(third.get(&payloads.u64s), Some(&[u64::MAX][..]));
}

#[test]
fn fresh_dag_depths_come_from_prior_actual_rows_and_work_is_exact() {
    let identity = ResourceIdentity::new("fixtures/profile/writer.glb").unwrap();
    let format = FormatId::new("org.baozi.gltf").unwrap();
    let locators = [
        SourceObjectLocator::indexed(SourceObjectKind::Buffer, u64::MAX),
        SourceObjectLocator::indexed(SourceObjectKind::BufferView, 4),
        SourceObjectLocator::indexed(SourceObjectKind::Accessor, 7),
    ];
    let resources = [ObservedResourceAuthoring::session_opaque(
        &identity,
        SessionOpaqueReason::CallerLabel,
    )];
    let sources = locators.each_ref().map(|locator| {
        SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, locator)
    });
    let parents_1 = [ProvenanceLocalId::new(0)];
    let parents_2 = [ProvenanceLocalId::new(0), ProvenanceLocalId::new(1)];
    let parents_3 = [ProvenanceLocalId::new(2)];
    let parents_4 = [ProvenanceLocalId::new(0), ProvenanceLocalId::new(3)];
    let kind = OperationKind::Transform;
    let nodes = [
        ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(0)),
        ProvenanceNodeAuthoring::source_with_dependencies(
            SourceIdentityLocalId::new(1),
            &parents_1,
        ),
        ProvenanceNodeAuthoring::source_with_dependencies(
            SourceIdentityLocalId::new(2),
            &parents_2,
        ),
        ProvenanceNodeAuthoring::Operation(ProvenanceOperationAuthoring::new(
            &kind,
            OptionsDigest::sha256([1; 32]),
            &parents_3,
            &[],
        )),
        ProvenanceNodeAuthoring::Operation(ProvenanceOperationAuthoring::new(
            &kind,
            OptionsDigest::sha256([2; 32]),
            &parents_4,
            &[],
        )),
    ];
    let attach = [ProvenanceLocalId::new(4)];
    let owners = [
        OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &attach),
        OwnerProvenanceAuthoring::new(ProfileOwner::SyntheticRoot, &attach),
    ];
    let input = ProfileAuthoringBatch::new(
        LineageAuthoringBatch::new(&resources, &sources, &nodes, &owners),
        MetadataAuthoringBatch::empty(),
    );
    let construction = ProfileConstruction::measure(
        input,
        catalog(),
        SceneValidationLimits::default(),
        &mut Measure,
    )
    .unwrap();
    let plan = construction.lineage_plan();
    let nonce =
        crate::canonical_scene::store::profile_provenance::issue_profile_segment_nonce().unwrap();
    let mut control = Control::default();
    let (lineage, depth, _, _) = plan.build(&construction, nonce, &mut control).unwrap();
    assert_eq!(
        lineage
            .provenance
            .iter()
            .map(|row| row.depth)
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    assert_eq!(depth, 5);
    assert_eq!(lineage.operations.len(), 2);
    for (index, row) in lineage.provenance[..3].iter().enumerate() {
        assert!(matches!(row.kind, StoredProvenanceKind::Source(source) if source == index as u32));
    }
    assert_eq!(
        lineage
            .parents
            .iter()
            .map(|reference| reference.local())
            .collect::<Vec<_>>(),
        [0, 0, 1, 2, 0, 3]
    );
    assert_eq!(control.completed, plan.work().unwrap());
    assert_eq!(control.strings, plan.text_bytes() as u64);
}

#[test]
fn finite_metadata_checks_complete_the_attempt_and_denial_preserves_the_control_cause() {
    let key = NamespacedName::new("test:a").unwrap();
    let values = [1.0_f64, f64::INFINITY, 3.0];
    let entries = [MetadataAuthoringEntry::new(
        ProfileOwner::Scene,
        &key,
        ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&values)),
    )];
    let input = ProfileAuthoringBatch::new(
        LineageAuthoringBatch::new(&[], &[], &[], &[]),
        MetadataAuthoringBatch::new(&entries),
    );
    let construction = ProfileConstruction::measure(
        input,
        catalog(),
        SceneValidationLimits::default(),
        &mut Measure,
    )
    .unwrap();
    let plan = construction.metadata_plan();
    let mut buckets = vec![
        super::super::construction::MetadataOwnerBucket::default();
        construction.bucket_plan().desired_capacity()
    ];
    let mut control = Control::default();
    assert!(matches!(
        plan.build(&construction, &mut buckets, &mut control),
        Err(ProfileStorageBuildError::Semantic(
            ProfileAuthoringSemanticError::MetadataNonFinite { entry: 0 }
        ))
    ));
    assert_eq!(control.completed, 1 + 6 + 2);
    let mut buckets = vec![
        super::super::construction::MetadataOwnerBucket::default();
        construction.bucket_plan().desired_capacity()
    ];
    let mut control = Control {
        deny_before: Some(1 + 6 + 1),
        ..Control::default()
    };
    assert!(matches!(
        plan.build(&construction, &mut buckets, &mut control),
        Err(ProfileStorageBuildError::Storage(
            TypedStorageBuildError::Control(8)
        ))
    ));
    assert_eq!(control.completed, 8);
}
