//! Concrete metadata compaction when an explicitly authorized edit removes one owner.
//!
//! The Scene edit supplies owner mapping. Planning records descriptor changes while gathering
//! surviving actual ranges into compact pools. A plan that removes no entries shares the source
//! payload owner instead of calling `build_payloads` or remapping descriptor ranges.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::CanonicalMetadataOwner;
#[cfg(test)]
use crate::canonical_scene::store::production::CanonicalProfileOwner;
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, append,
    backing_totals, capacity, count_work, finish,
};

use super::build::{allocate_text, finish_text, text};
use super::{MetadataPayloads, ProfileStorage, StoredMetadataEntry, StoredMetadataValue};
use super::{TableRange, TextRange};

#[cfg(test)]
mod tests;

pub(in crate::canonical_scene::store) trait MetadataOwnerEdit:
    Copy
{
    fn output_owner(self, owner: CanonicalMetadataOwner) -> Option<CanonicalMetadataOwner>;
}
#[cfg(test)]
impl MetadataOwnerEdit for Option<CanonicalProfileOwner> {
    fn output_owner(self, owner: CanonicalMetadataOwner) -> Option<CanonicalMetadataOwner> {
        (self.map(CanonicalMetadataOwner::Entity) != Some(owner)).then_some(owner)
    }
}

#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct MetadataEditPlan<D> {
    owners: D,
    input_entries: u32,
    output_entries: u32,
    removed_entries: u32,
    changes_owners: bool,
    capacities: [CapacityPlan; 7],
}

impl<D: MetadataOwnerEdit> MetadataEditPlan<D> {
    /// Scans descriptors once, with no payload-sized allocation or payload traversal.
    /// The caller supplies the already validated source used later by `build_payloads`.
    pub(in crate::canonical_scene::store) fn try_new<C: TypedStorageBuildControl>(
        profile: &ProfileStorage,
        owners: D,
        control: &mut C,
    ) -> BuildResult<Self, C::Error> {
        Self::for_entries(
            &profile.state.as_ref().metadata_entries,
            profile.metadata.as_ref(),
            owners,
            control,
        )
    }

    fn for_entries<C: TypedStorageBuildControl>(
        entries: &[StoredMetadataEntry],
        payloads: &MetadataPayloads,
        owners: D,
        control: &mut C,
    ) -> BuildResult<Self, C::Error> {
        let input_entries =
            u32::try_from(entries.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
        let mut output = MetadataEditCursor::new();
        let mut output_entries = 0_u32;
        let mut removed_entries = 0_u32;
        let mut changes_owners = false;
        for entry in entries {
            control
                .run_unit(|| {
                    let entry = *entry;
                    validate_entry_ranges(entry, payloads)?;
                    let owner = owners.output_owner(entry.owner);
                    changes_owners |= owner != Some(entry.owner);
                    if owner.is_some() {
                        output.remap(entry)?;
                        output_entries = output_entries.checked_add(1)?;
                    } else {
                        removed_entries = removed_entries.checked_add(1)?;
                    }
                    Some(())
                })
                .map_err(TypedStorageBuildError::Control)?
                .ok_or(TypedStorageBuildError::Invariant)?;
        }
        let counts = output.counts;
        let capacities = [
            capacity::<u8>(u64::from(counts.text)),
            capacity::<u8>(u64::from(counts.bytes)),
            capacity::<u8>(u64::from(counts.bools)),
            capacity::<i64>(u64::from(counts.i64s)),
            capacity::<u64>(u64::from(counts.u64s)),
            capacity::<f64>(u64::from(counts.f64s)),
            capacity::<f32>(u64::from(counts.f32s)),
        ];
        let [text, bytes, bools, i64s, u64s, f64s, f32s] = capacities.map(|result| {
            result.map_err(|error| match error {
                StorePlanError::Capacity(cause) => TypedStorageBuildError::Capacity(cause),
                _ => TypedStorageBuildError::Invariant,
            })
        });
        Ok(Self {
            owners,
            input_entries,
            output_entries,
            removed_entries,
            changes_owners,
            capacities: [text?, bytes?, bools?, i64s?, u64s?, f64s?, f32s?],
        })
    }

    /// Text bytes, payload bytes, bools, i64s, u64s, f64s, then f32s.
    /// These capacities need admission only when `rewrites_payloads` is true.
    pub(in crate::canonical_scene::store) const fn capacities(self) -> [CapacityPlan; 7] {
        self.capacities
    }

    /// Exact successful `build_payloads` work: every input descriptor, including removed rows,
    /// plus each surviving text byte, payload byte, and scalar. Planning is charged separately.
    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        count_work(self.capacities)?
            .checked_add(u64::from(self.input_entries))
            .ok_or(StorePlanError::SizeOverflow)
    }

    pub(in crate::canonical_scene::store) const fn text_bytes(self) -> usize {
        self.capacities[0].desired_capacity()
    }

    pub(in crate::canonical_scene::store) const fn rewrites_payloads(self) -> bool {
        self.removed_entries != 0
    }

    pub(in crate::canonical_scene::store) const fn changes_owners(self) -> bool {
        self.changes_owners
    }

    pub(in crate::canonical_scene::store) const fn output_entries(self) -> u32 {
        self.output_entries
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) const fn removed_entries(self) -> u32 {
        self.removed_entries
    }

    /// Builds only payload pools, inside the caller's central retained-storage admission.
    /// Descriptor storage is built independently using `MetadataEditCursor` in source order.
    pub(in crate::canonical_scene::store) fn build_payloads<C: TypedStorageBuildControl>(
        self,
        profile: &ProfileStorage,
        control: &mut C,
    ) -> BuildResult<(MetadataPayloads, u64, u64), C::Error> {
        self.build_entries(
            &profile.state.as_ref().metadata_entries,
            profile.metadata.as_ref(),
            control,
        )
    }

    fn build_entries<C: TypedStorageBuildControl>(
        self,
        entries: &[StoredMetadataEntry],
        source: &MetadataPayloads,
        control: &mut C,
    ) -> BuildResult<(MetadataPayloads, u64, u64), C::Error> {
        if u32::try_from(entries.len()).ok() != Some(self.input_entries) {
            return Err(TypedStorageBuildError::Invariant);
        }
        let p = self.capacities;
        let mut output = MetadataPayloads {
            text: allocate_text(p[0])?,
            bytes: allocate(p[1])?,
            bools: allocate(p[2])?,
            i64s: allocate(p[3])?,
            u64s: allocate(p[4])?,
            f64s: allocate(p[5])?,
            f32s: allocate(p[6])?,
        };
        let mut kept = 0_u32;
        for entry in entries {
            let entry = control
                .run_unit(|| self.owners.output_owner(entry.owner).map(|_| *entry))
                .map_err(TypedStorageBuildError::Control)?;
            let Some(entry) = entry else {
                continue;
            };
            kept = kept
                .checked_add(1)
                .ok_or(TypedStorageBuildError::Invariant)?;
            copy_text(&mut output.text, p[0], entry.key, &source.text, control)?;
            copy_value(&mut output, p, entry.value, source, control)?;
        }
        if kept != self.output_entries {
            return Err(TypedStorageBuildError::Invariant);
        }
        let (bytes, allocations) = backing_totals([
            finish_text(&output.text, p[0])?,
            finish(&output.bytes, p[1])?,
            finish(&output.bools, p[2])?,
            finish(&output.i64s, p[3])?,
            finish(&output.u64s, p[4])?,
            finish(&output.f64s, p[5])?,
            finish(&output.f32s, p[6])?,
        ])?;
        Ok((output, bytes, allocations))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct MetadataCounts {
    text: u32,
    bytes: u32,
    bools: u32,
    i64s: u32,
    u64s: u32,
    f64s: u32,
    f32s: u32,
}

#[cfg(test)]
impl MetadataCounts {
    fn matches(self, pools: &MetadataPayloads) -> bool {
        u32::try_from(pools.text.len()).ok() == Some(self.text)
            && u32::try_from(pools.bytes.len()).ok() == Some(self.bytes)
            && u32::try_from(pools.bools.len()).ok() == Some(self.bools)
            && u32::try_from(pools.i64s.len()).ok() == Some(self.i64s)
            && u32::try_from(pools.u64s.len()).ok() == Some(self.u64s)
            && u32::try_from(pools.f64s.len()).ok() == Some(self.f64s)
            && u32::try_from(pools.f32s.len()).ok() == Some(self.f32s)
    }
}

/// Compact descriptor ranges only; the Scene edit maps each returned owner separately.
#[derive(Clone, Copy, Default)]
pub(in crate::canonical_scene::store) struct MetadataEditCursor {
    counts: MetadataCounts,
}

impl MetadataEditCursor {
    pub(in crate::canonical_scene::store) fn new() -> Self {
        Self::default()
    }

    /// Call exactly once per kept entry, in source order, only for a payload-rewriting plan.
    /// Failure leaves the cursor unchanged. Empty arrays retain their original variant.
    /// The caller charges its descriptor-building action; this cursor never reads payloads.
    pub(in crate::canonical_scene::store) fn remap(
        &mut self,
        entry: StoredMetadataEntry,
    ) -> Option<StoredMetadataEntry> {
        let mut c = self.counts;
        let key = TextRange(take(&mut c.text, entry.key.0, 1, true)?);
        use StoredMetadataValue as Value;
        let value = match entry.value {
            Value::Bool(r) => Value::Bool(take(&mut c.bools, r, 1, false)?),
            Value::I64(r) => Value::I64(take(&mut c.i64s, r, 1, false)?),
            Value::U64(r) => Value::U64(take(&mut c.u64s, r, 1, false)?),
            Value::F64(r) => Value::F64(take(&mut c.f64s, r, 1, false)?),
            Value::String(r) => Value::String(TextRange(take(&mut c.text, r.0, 1, true)?)),
            Value::Bytes {
                media_type,
                payload,
            } => Value::Bytes {
                media_type: TextRange(take(&mut c.text, media_type.0, 1, true)?),
                payload: take(&mut c.bytes, payload, 1, true)?,
            },
            Value::Vec2(r) => Value::Vec2(take(&mut c.f32s, r, 2, false)?),
            Value::Vec3(r) => Value::Vec3(take(&mut c.f32s, r, 3, false)?),
            Value::Vec4(r) => Value::Vec4(take(&mut c.f32s, r, 4, false)?),
            Value::Color(r) => Value::Color(take(&mut c.f32s, r, 4, false)?),
            Value::Mat4(r) => Value::Mat4(take(&mut c.f32s, r, 16, false)?),
            Value::BoolArray(r) => Value::BoolArray(take(&mut c.bools, r, 1, true)?),
            Value::I64Array(r) => Value::I64Array(take(&mut c.i64s, r, 1, true)?),
            Value::U64Array(r) => Value::U64Array(take(&mut c.u64s, r, 1, true)?),
            Value::F64Array(r) => Value::F64Array(take(&mut c.f64s, r, 1, true)?),
            Value::Vec2Array(r) => Value::Vec2Array(take(&mut c.f32s, r, 2, true)?),
            Value::Vec3Array(r) => Value::Vec3Array(take(&mut c.f32s, r, 3, true)?),
            Value::Vec4Array(r) => Value::Vec4Array(take(&mut c.f32s, r, 4, true)?),
            Value::ColorArray(r) => Value::ColorArray(take(&mut c.f32s, r, 4, true)?),
            Value::Mat4Array(r) => Value::Mat4Array(take(&mut c.f32s, r, 16, true)?),
        };
        self.counts = c;
        Some(StoredMetadataEntry {
            owner: entry.owner,
            key,
            value,
        })
    }
}

fn take<T>(
    cursor: &mut u32,
    source: TableRange<T>,
    width: usize,
    array: bool,
) -> Option<TableRange<T>> {
    let valid_length = if array {
        source.len().is_multiple_of(width)
    } else {
        source.len() == width
    };
    if !valid_length {
        return None;
    }
    let source_start = u32::try_from(source.start()).ok()?;
    let length = u32::try_from(source.len()).ok()?;
    source_start.checked_add(length)?;
    let start = usize::try_from(*cursor).ok()?;
    *cursor = cursor.checked_add(length)?;
    Some(TableRange::new(start, source.len()))
}

fn validate_entry_ranges(entry: StoredMetadataEntry, pools: &MetadataPayloads) -> Option<()> {
    entry.key.get_str(&pools.text)?;
    use StoredMetadataValue as Value;
    match entry.value {
        Value::Bool(r) => checked_range(r, pools.bools.len(), 1, false),
        Value::I64(r) => checked_range(r, pools.i64s.len(), 1, false),
        Value::U64(r) => checked_range(r, pools.u64s.len(), 1, false),
        Value::F64(r) => checked_range(r, pools.f64s.len(), 1, false),
        Value::String(r) => r.get_str(&pools.text).map(|_| ()),
        Value::Bytes {
            media_type,
            payload,
        } => {
            media_type.get_str(&pools.text)?;
            checked_range(payload, pools.bytes.len(), 1, true)
        }
        Value::Vec2(r) => checked_range(r, pools.f32s.len(), 2, false),
        Value::Vec3(r) => checked_range(r, pools.f32s.len(), 3, false),
        Value::Vec4(r) | Value::Color(r) => checked_range(r, pools.f32s.len(), 4, false),
        Value::Mat4(r) => checked_range(r, pools.f32s.len(), 16, false),
        Value::BoolArray(r) => checked_range(r, pools.bools.len(), 1, true),
        Value::I64Array(r) => checked_range(r, pools.i64s.len(), 1, true),
        Value::U64Array(r) => checked_range(r, pools.u64s.len(), 1, true),
        Value::F64Array(r) => checked_range(r, pools.f64s.len(), 1, true),
        Value::Vec2Array(r) => checked_range(r, pools.f32s.len(), 2, true),
        Value::Vec3Array(r) => checked_range(r, pools.f32s.len(), 3, true),
        Value::Vec4Array(r) | Value::ColorArray(r) => checked_range(r, pools.f32s.len(), 4, true),
        Value::Mat4Array(r) => checked_range(r, pools.f32s.len(), 16, true),
    }
}

fn checked_range<T>(range: TableRange<T>, length: usize, width: usize, array: bool) -> Option<()> {
    if (array && range.len().is_multiple_of(width)) || (!array && range.len() == width) {
        range.checked(length).map(|_| ())
    } else {
        None
    }
}

fn copy_text<C: TypedStorageBuildControl>(
    output: &mut String,
    plan: CapacityPlan,
    range: TextRange,
    source: &str,
    control: &mut C,
) -> BuildResult<(), C::Error> {
    let value = range
        .get_str(source)
        .ok_or(TypedStorageBuildError::Invariant)?;
    text(output, plan, value, control)?;
    Ok(())
}

fn copy_range<T: Copy, C: TypedStorageBuildControl>(
    output: &mut Vec<T>,
    plan: CapacityPlan,
    range: TableRange<T>,
    source: &[T],
    control: &mut C,
) -> BuildResult<(), C::Error> {
    let values = range.get(source).ok_or(TypedStorageBuildError::Invariant)?;
    append(output, plan, values, control)?;
    Ok(())
}

fn copy_value<C: TypedStorageBuildControl>(
    output: &mut MetadataPayloads,
    p: [CapacityPlan; 7],
    value: StoredMetadataValue,
    source: &MetadataPayloads,
    control: &mut C,
) -> BuildResult<(), C::Error> {
    use StoredMetadataValue as Value;
    match value {
        Value::Bool(r) | Value::BoolArray(r) => {
            copy_range(&mut output.bools, p[2], r, &source.bools, control)?;
        }
        Value::I64(r) | Value::I64Array(r) => {
            copy_range(&mut output.i64s, p[3], r, &source.i64s, control)?;
        }
        Value::U64(r) | Value::U64Array(r) => {
            copy_range(&mut output.u64s, p[4], r, &source.u64s, control)?;
        }
        Value::F64(r) | Value::F64Array(r) => {
            copy_range(&mut output.f64s, p[5], r, &source.f64s, control)?;
        }
        Value::String(r) => copy_text(&mut output.text, p[0], r, &source.text, control)?,
        Value::Bytes {
            media_type,
            payload,
        } => {
            copy_text(&mut output.text, p[0], media_type, &source.text, control)?;
            copy_range(&mut output.bytes, p[1], payload, &source.bytes, control)?;
        }
        Value::Vec2(r)
        | Value::Vec3(r)
        | Value::Vec4(r)
        | Value::Color(r)
        | Value::Mat4(r)
        | Value::Vec2Array(r)
        | Value::Vec3Array(r)
        | Value::Vec4Array(r)
        | Value::ColorArray(r)
        | Value::Mat4Array(r) => {
            copy_range(&mut output.f32s, p[6], r, &source.f32s, control)?;
        }
    }
    Ok(())
}
