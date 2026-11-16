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
    bounded_costs: Vec<u16>,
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

    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        if bytes == 0 {
            return Ok(action());
        }
        for _ in 1..bytes {
            self.run_unit(|| ())?;
            self.strings += 1;
        }
        let value = self.run_unit(action)?;
        self.strings += 1;
        Ok(value)
    }

    fn run_bounded_unit<R>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        self.bounded_costs.push(max_cost);
        self.run_unit(action)
    }
}

fn catalog(
    geometry: &crate::canonical_scene::store::typed_storage::GeometryStorage,
) -> ProfileOwnerCatalog<'_> {
    ProfileOwnerCatalog::new(
        &[],
        geometry,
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
fn text_copy_preserves_utf8_across_the_chunk_boundary_and_charges_bytes() {
    let value = format!("{}🙂tail", "a".repeat(255));
    let plan = capacity::<u8>(value.len() as u64).unwrap();
    let mut pool = allocate_text::<u64>(plan).unwrap();
    let mut control = Control::default();

    let range = text(&mut pool, plan, &value, &mut control).unwrap();

    assert_eq!(std::str::from_utf8(pool.as_bytes()).unwrap(), value);
    assert_eq!(range.get(pool.as_bytes()), Some(value.as_str()));
    assert_eq!(control.completed, 263);
    assert_eq!(control.strings, 263);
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
    let geometry =
        crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtures::new()
            .finish(
            crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtureData {
                logical_meshes: Vec::new(),
                primitives: Vec::new(),
                mesh_instances: Vec::new(),
                names: Vec::new(),
            },
        );
    let construction = ProfileConstruction::measure(
        input,
        catalog(&geometry),
        SceneValidationLimits::default(),
        &mut Measure,
    )
    .unwrap();
    let plan = construction.metadata_plan();
    let mut control = Control::default();
    let (payloads, _) = plan.build(&construction, &mut control).unwrap();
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
    let geometry =
        crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtures::new()
            .finish(
            crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtureData {
                logical_meshes: Vec::new(),
                primitives: Vec::new(),
                mesh_instances: Vec::new(),
                names: Vec::new(),
            },
        );
    let construction = ProfileConstruction::measure(
        input,
        catalog(&geometry),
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

#[test]
fn bounded_heap_repairs_sort_descriptors_with_exact_action_counts() {
    for (length, actions) in [
        (0_usize, 0_u64),
        (1, 0),
        (2, 2),
        (3, 3),
        (4, 5),
        (5, 6),
        (7, 9),
        (8, 11),
        (9, 12),
        (15, 21),
        (16, 23),
        (17, 24),
        (31, 45),
        (32, 47),
        (33, 48),
    ] {
        let ascending: Vec<_> = (0..length).collect();
        let inputs = [
            ascending.clone(),
            ascending.into_iter().rev().collect(),
            (0..length)
                .step_by(2)
                .chain((1..length).step_by(2))
                .collect(),
            (0..length).map(|index| index % 3).collect(),
            vec![0; length],
        ];
        let maximum_cost = length
            .checked_ilog2()
            .map_or(0, |height| 3 * height as u16 + 1);
        for input in inputs {
            let mut origins: Vec<_> = input
                .iter()
                .copied()
                .enumerate()
                .map(|(source, value)| StoredSourceOrigin {
                    owner: match value {
                        0 => CanonicalProfileOwner::Scene,
                        1 => CanonicalProfileOwner::SyntheticRoot,
                        _ => CanonicalProfileOwner::Node(value as u32 - 1),
                    },
                    source: source as u32,
                })
                .collect();
            let mut expected: Vec<_> = origins.iter().map(|row| (row.owner, row.source)).collect();
            expected.sort_unstable();
            let mut control = Control::default();
            sort_rows(&mut origins, |row| row.owner, &mut control).unwrap();
            assert!(
                origins
                    .windows(2)
                    .all(|pair| pair[0].owner <= pair[1].owner)
            );
            let mut actual: Vec<_> = origins.iter().map(|row| (row.owner, row.source)).collect();
            actual.sort_unstable();
            assert_eq!(actual, expected);
            assert_eq!(control.completed, actions);
            assert_eq!(control.bounded_costs.len() as u64, actions);
            assert!(
                control
                    .bounded_costs
                    .iter()
                    .all(|&cost| cost > 0 && cost <= maximum_cost)
            );

            let mut entries: Vec<_> = input
                .iter()
                .copied()
                .enumerate()
                .map(|(index, value)| StoredMetadataEntry {
                    owner: match value / 4 {
                        0 => CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                        1 => CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(1)),
                        source => CanonicalMetadataOwner::SourceObject(source as u32 - 2),
                    },
                    key: TextRange(TableRange::new((value % 4) * 3, 3)),
                    value: StoredMetadataValue::U64(TableRange::new(index, index % 3 + 1)),
                })
                .collect();
            let identity = |row: &StoredMetadataEntry| {
                let StoredMetadataValue::U64(value) = row.value else {
                    panic!("metadata descriptor tag changed")
                };
                (
                    row.owner,
                    row.key.0.start(),
                    row.key.0.len(),
                    value.start(),
                    value.len(),
                )
            };
            let mut expected: Vec<_> = entries.iter().map(identity).collect();
            expected.sort_unstable();
            let mut control = Control::default();
            sort_rows(
                &mut entries,
                |row| (row.owner, row.key.0.start()),
                &mut control,
            )
            .unwrap();
            assert!(entries.windows(2).all(|pair| {
                (pair[0].owner, pair[0].key.0.start()) <= (pair[1].owner, pair[1].key.0.start())
            }));
            let mut actual: Vec<_> = entries.iter().map(identity).collect();
            actual.sort_unstable();
            assert_eq!(actual, expected);
            assert_eq!(control.completed, actions);
            assert_eq!(control.bounded_costs.len() as u64, actions);
            assert!(
                control
                    .bounded_costs
                    .iter()
                    .all(|&cost| cost > 0 && cost <= maximum_cost)
            );
        }
    }
}

#[test]
fn denied_heap_repairs_preserve_the_literal_completed_descriptor_prefix() {
    for (completed, expected) in [
        (0_u64, [1, 2, 3, 4, 5, 6, 7]),
        (3, [7, 5, 6, 4, 2, 1, 3]),
        (4, [6, 5, 3, 4, 2, 1, 7]),
    ] {
        let mut origins: Vec<_> = (1..=7)
            .map(|value| StoredSourceOrigin {
                owner: CanonicalProfileOwner::Node(value),
                source: 100 + value,
            })
            .collect();
        let mut control = Control {
            deny_before: Some(completed),
            ..Control::default()
        };
        assert!(matches!(
            sort_rows(&mut origins, |row| row.owner, &mut control),
            Err(TypedStorageBuildError::Control(prefix)) if prefix == completed
        ));
        assert_eq!(control.completed, completed);
        assert_eq!(control.bounded_costs, vec![7; completed as usize + 1]);
        assert_eq!(
            origins
                .iter()
                .map(|row| (row.owner, row.source))
                .collect::<Vec<_>>(),
            expected.map(|value| (CanonicalProfileOwner::Node(value), 100 + value))
        );

        let owner = CanonicalMetadataOwner::SourceObject(0);
        let mut entries: Vec<_> = (1..=7)
            .map(|value| StoredMetadataEntry {
                owner,
                key: TextRange(TableRange::new(value as usize, 1)),
                value: StoredMetadataValue::U64(TableRange::new(100 + value as usize, 2)),
            })
            .collect();
        let mut control = Control {
            deny_before: Some(completed),
            ..Control::default()
        };
        assert!(matches!(
            sort_rows(&mut entries, |row| (row.owner, row.key.0.start()), &mut control),
            Err(TypedStorageBuildError::Control(prefix)) if prefix == completed
        ));
        assert_eq!(control.completed, completed);
        assert_eq!(control.bounded_costs, vec![7; completed as usize + 1]);
        let actual: Vec<_> = entries
            .iter()
            .map(|row| {
                let StoredMetadataValue::U64(value) = row.value else {
                    panic!("metadata descriptor tag changed")
                };
                (
                    row.owner,
                    row.key.0.start(),
                    row.key.0.len(),
                    value.start(),
                    value.len(),
                )
            })
            .collect();
        assert_eq!(
            actual,
            expected.map(|value| (owner, value as usize, 1, 100 + value as usize, 2))
        );
    }
}
