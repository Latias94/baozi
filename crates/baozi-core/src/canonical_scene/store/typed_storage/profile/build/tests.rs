use std::convert::Infallible;

use super::super::owner::{ProfileOwnerCounts, ProfileOwnerLayout};
use super::*;
use crate::canonical_scene::store::production::{
    CanonicalAuthoringControl, MetadataAuthoringBatch, MetadataAuthoringEntry,
    ProfileAuthoringBatch, ProfileOwner,
};
use crate::extension::{ExtensionArrayRef, ExtensionValueRef};
use crate::namespaced::NamespacedName;
use crate::{SceneValidationLimits, SceneValidationWork};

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
    let input = ProfileAuthoringBatch::new(&[], &[], MetadataAuthoringBatch::new(&entries));
    let construction = ProfileConstruction::measure(
        input,
        catalog(),
        SceneValidationLimits::default(),
        &mut Measure,
    )
    .unwrap();
    let plan = construction.metadata_plan();
    let mut control = Control::default();
    let (payloads, _, _) = plan.build(&construction, &mut control).unwrap();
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
fn finite_metadata_checks_complete_the_attempt_and_denial_preserves_the_control_cause() {
    let key = NamespacedName::new("test:a").unwrap();
    let values = [1.0_f64, f64::INFINITY, 3.0];
    let entries = [MetadataAuthoringEntry::new(
        ProfileOwner::Scene,
        &key,
        ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&values)),
    )];
    let input = ProfileAuthoringBatch::new(&[], &[], MetadataAuthoringBatch::new(&entries));
    let construction = ProfileConstruction::measure(
        input,
        catalog(),
        SceneValidationLimits::default(),
        &mut Measure,
    )
    .unwrap();
    let plan = construction.metadata_plan();
    let mut control = Control::default();
    assert!(matches!(
        plan.build(&construction, &mut control),
        Err(ProfileStorageBuildError::Semantic(
            ProfileAuthoringSemanticError::MetadataNonFinite { entry: 0 }
        ))
    ));
    assert_eq!(control.completed, 1 + 6 + 2);
    let mut control = Control {
        deny_before: Some(1 + 6 + 1),
        ..Control::default()
    };
    assert!(matches!(
        plan.build(&construction, &mut control),
        Err(ProfileStorageBuildError::Storage(
            TypedStorageBuildError::Control(8)
        ))
    ));
    assert_eq!(control.completed, 8);
}
