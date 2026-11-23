//! Fresh metadata writes into the retained pools and their typed descriptors.

use std::cmp::Ordering;

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, append, append_bytes,
    backing_bytes, capacity, finish, push,
};
use crate::canonical_scene::store::typed_storage::finite::FiniteScalar;
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::extension::{ExtensionArrayRef, ExtensionValueRef};

use super::super::{
    MetadataPayloads, ProfileAuthoringSemanticError, ProfileOwnerCatalog, StoredMetadataEntry,
    StoredMetadataValue, StoredSource, TableRange, TextRange,
};
use super::{
    ProfileBuildResult, allocate_text, ensure_room, finish_text, semantic_unit, sort_rows, text,
};

type BuiltMetadataStorage = (MetadataPayloads, Vec<StoredMetadataEntry>);

#[derive(Debug)]
pub(in crate::canonical_scene::store) struct MetadataStoragePlan {
    capacities: [CapacityPlan; 8],
}

impl MetadataStoragePlan {
    pub(in crate::canonical_scene::store) fn new(
        lengths: [u64; 7],
        entries: u64,
    ) -> Result<Self, StorePlanError> {
        Ok(Self {
            capacities: [
                capacity::<u8>(lengths[0])?,
                capacity::<u8>(lengths[1])?,
                capacity::<u8>(lengths[2])?,
                capacity::<i64>(lengths[3])?,
                capacity::<u64>(lengths[4])?,
                capacity::<f64>(lengths[5])?,
                capacity::<f32>(lengths[6])?,
                capacity::<StoredMetadataEntry>(entries)?,
            ],
        })
    }

    pub(in crate::canonical_scene::store) const fn capacities(&self) -> [CapacityPlan; 8] {
        self.capacities
    }

    pub(in crate::canonical_scene::store) const fn text_bytes(&self) -> usize {
        self.capacities[0].desired_capacity()
    }
}

impl ProfileConstruction<'_, '_> {
    pub(in crate::canonical_scene::store) fn build_metadata<C: TypedStorageBuildControl>(
        &self,
        sources: &[StoredSource],
        control: &mut C,
    ) -> ProfileBuildResult<(BuiltMetadataStorage, u64), C::Error> {
        let plan = self
            .metadata_plan()
            .ok_or(TypedStorageBuildError::Invariant)?;
        let p = &plan.capacities;
        let source_count =
            u32::try_from(sources.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
        let mut entries = allocate::<StoredMetadataEntry, _>(p[7])?;
        let mut pools = MetadataPayloads {
            text: allocate_text(p[0])?,
            bytes: allocate(p[1])?,
            bools: allocate(p[2])?,
            i64s: allocate(p[3])?,
            u64s: allocate(p[4])?,
            f64s: allocate(p[5])?,
            f32s: allocate(p[6])?,
        };
        let mut canonical_order = true;
        for (index, entry) in self.input.metadata().entries().iter().copied().enumerate() {
            let key = text(&mut pools.text, p[0], entry.key().as_str(), control)?;
            let value = write_value(&mut pools, p, entry.value(), index, control)?;
            ensure_room(&entries, p[7])?;
            semantic_unit(control, || {
                let owner = self
                    .owners
                    .normalize_metadata(entry.owner(), source_count, index)?;
                canonical_order = canonical_order
                    && entries
                        .last()
                        .is_none_or(|previous| previous.owner <= owner);
                entries.push(StoredMetadataEntry { owner, key, value });
                Ok(())
            })?;
        }
        // Pool offsets preserve author order within each owner without an all-owner directory.
        if !canonical_order {
            sort_rows(&mut entries, |row| (row.owner, row.key.0.start()), control)?;
        }
        validate_key_order(&entries, &pools.text, self.owners, canonical_order, control)?;
        let bytes = backing_bytes([
            finish_text(&pools.text, p[0])?,
            finish(&pools.bytes, p[1])?,
            finish(&pools.bools, p[2])?,
            finish(&pools.i64s, p[3])?,
            finish(&pools.u64s, p[4])?,
            finish(&pools.f64s, p[5])?,
            finish(&pools.f32s, p[6])?,
            finish(&entries, p[7])?,
        ])?;
        Ok(((pools, entries), bytes))
    }
}

fn write_value<C: TypedStorageBuildControl>(
    pools: &mut MetadataPayloads,
    p: &[CapacityPlan; 8],
    value: ExtensionValueRef<'_>,
    entry: usize,
    control: &mut C,
) -> ProfileBuildResult<StoredMetadataValue, C::Error> {
    Ok(match value {
        ExtensionValueRef::Bool(value) => {
            StoredMetadataValue::Bool(append(&mut pools.bools, p[2], &[u8::from(value)], control)?)
        }
        ExtensionValueRef::I64(value) => {
            StoredMetadataValue::I64(append(&mut pools.i64s, p[3], &[value], control)?)
        }
        ExtensionValueRef::U64(value) => {
            StoredMetadataValue::U64(append(&mut pools.u64s, p[4], &[value], control)?)
        }
        ExtensionValueRef::F64(value) => StoredMetadataValue::F64(finite_values(
            &mut pools.f64s,
            p[5],
            [value],
            entry,
            control,
        )?),
        ExtensionValueRef::String(value) => {
            StoredMetadataValue::String(text(&mut pools.text, p[0], value, control)?)
        }
        ExtensionValueRef::Bytes {
            media_type,
            payload,
        } => StoredMetadataValue::Bytes {
            media_type: text(&mut pools.text, p[0], media_type.as_str(), control)?,
            payload: append_bytes(&mut pools.bytes, p[1], payload, control)?,
        },
        ExtensionValueRef::Vec2(v) => StoredMetadataValue::Vec2(finite_values(
            &mut pools.f32s,
            p[6],
            [v.x, v.y],
            entry,
            control,
        )?),
        ExtensionValueRef::Vec3(v) => StoredMetadataValue::Vec3(finite_values(
            &mut pools.f32s,
            p[6],
            [v.x, v.y, v.z],
            entry,
            control,
        )?),
        ExtensionValueRef::Vec4(v) => StoredMetadataValue::Vec4(finite_values(
            &mut pools.f32s,
            p[6],
            [v.x, v.y, v.z, v.w],
            entry,
            control,
        )?),
        ExtensionValueRef::Color(v) => StoredMetadataValue::Color(finite_values(
            &mut pools.f32s,
            p[6],
            [v.r, v.g, v.b, v.a],
            entry,
            control,
        )?),
        ExtensionValueRef::Mat4(v) => StoredMetadataValue::Mat4(finite_values(
            &mut pools.f32s,
            p[6],
            v.cols.into_iter().flatten(),
            entry,
            control,
        )?),
        ExtensionValueRef::DenseArray(array) => match array {
            ExtensionArrayRef::Bool(values) => {
                let start = pools.bools.len();
                for &value in values {
                    push(&mut pools.bools, p[2], u8::from(value), control)?;
                }
                StoredMetadataValue::BoolArray(TableRange::new(start, pools.bools.len() - start))
            }
            ExtensionArrayRef::I64(values) => {
                StoredMetadataValue::I64Array(append(&mut pools.i64s, p[3], values, control)?)
            }
            ExtensionArrayRef::U64(values) => {
                StoredMetadataValue::U64Array(append(&mut pools.u64s, p[4], values, control)?)
            }
            ExtensionArrayRef::F64(values) => StoredMetadataValue::F64Array(finite_values(
                &mut pools.f64s,
                p[5],
                values.iter().copied(),
                entry,
                control,
            )?),
            ExtensionArrayRef::Vec2(values) => StoredMetadataValue::Vec2Array(finite_values(
                &mut pools.f32s,
                p[6],
                values.iter().flat_map(|v| [v.x, v.y]),
                entry,
                control,
            )?),
            ExtensionArrayRef::Vec3(values) => StoredMetadataValue::Vec3Array(finite_values(
                &mut pools.f32s,
                p[6],
                values.iter().flat_map(|v| [v.x, v.y, v.z]),
                entry,
                control,
            )?),
            ExtensionArrayRef::Vec4(values) => StoredMetadataValue::Vec4Array(finite_values(
                &mut pools.f32s,
                p[6],
                values.iter().flat_map(|v| [v.x, v.y, v.z, v.w]),
                entry,
                control,
            )?),
            ExtensionArrayRef::Color(values) => StoredMetadataValue::ColorArray(finite_values(
                &mut pools.f32s,
                p[6],
                values.iter().flat_map(|v| [v.r, v.g, v.b, v.a]),
                entry,
                control,
            )?),
            ExtensionArrayRef::Mat4(values) => StoredMetadataValue::Mat4Array(finite_values(
                &mut pools.f32s,
                p[6],
                values.iter().flat_map(|v| v.cols.into_iter().flatten()),
                entry,
                control,
            )?),
        },
    })
}

fn finite_values<T: FiniteScalar, C: TypedStorageBuildControl>(
    pool: &mut Vec<T>,
    plan: CapacityPlan,
    values: impl IntoIterator<Item = T>,
    entry: usize,
    control: &mut C,
) -> ProfileBuildResult<TableRange<T>, C::Error> {
    let start = pool.len();
    for value in values {
        ensure_room(pool, plan)?;
        semantic_unit(control, || {
            if !value.is_finite() {
                return Err(ProfileAuthoringSemanticError::MetadataNonFinite { entry });
            }
            pool.push(value);
            Ok(())
        })?;
    }
    Ok(TableRange::new(start, pool.len() - start))
}

fn validate_key_order<C: TypedStorageBuildControl>(
    entries: &[StoredMetadataEntry],
    text: &str,
    owners: ProfileOwnerCatalog<'_>,
    canonical_order: bool,
    control: &mut C,
) -> ProfileBuildResult<(), C::Error> {
    for (index, pair) in entries.windows(2).enumerate() {
        let previous = pair[0];
        let entry = pair[1];
        let order = control
            .run_unit(|| {
                if previous.owner != entry.owner {
                    return Some(Ordering::Less);
                }
                Some(previous.key.get_str(text)?.cmp(entry.key.get_str(text)?))
            })
            .map_err(TypedStorageBuildError::Control)?
            .ok_or(TypedStorageBuildError::Invariant)?;
        if order != Ordering::Less {
            let (first, duplicate) = if canonical_order {
                (index, index + 1)
            } else {
                input_ordinals(entries, previous.key, entry.key, control)?
            };
            return Err(match order {
                Ordering::Equal => {
                    ProfileAuthoringSemanticError::DuplicateMetadataKey { first, duplicate }
                }
                _ => ProfileAuthoringSemanticError::MetadataKeyOrder {
                    previous: first,
                    entry: duplicate,
                    owner: owners
                        .canonical_metadata_owner(entry.owner)
                        .ok_or(TypedStorageBuildError::Invariant)?,
                },
            }
            .into());
        }
    }
    Ok(())
}

fn input_ordinals<C: TypedStorageBuildControl>(
    entries: &[StoredMetadataEntry],
    previous: TextRange,
    entry: TextRange,
    control: &mut C,
) -> BuildResult<(usize, usize), C::Error> {
    // NamespacedName keys are nonempty, so their offsets strictly increase in input order.
    let previous = previous.0.start();
    let entry = entry.0.start();
    let (mut first, mut duplicate) = (0, 0);
    for row in entries {
        control
            .run_unit(|| {
                let offset = row.key.0.start();
                first += usize::from(offset < previous);
                duplicate += usize::from(offset < entry);
            })
            .map_err(TypedStorageBuildError::Control)?;
    }
    Ok((first, duplicate))
}
