//! Private input adaptation for draco-core 2.5.1. The original stream is
//! validated before any bytes are rewritten. Splitting a group makes its
//! POSITION values and point mapping available before their prediction consumers.
//! Transform 2 needs a synthesized center because the backend expects its
//! pre-2.2 layout.

use std::{borrow::Cow, mem::size_of, ops::Range};

use baozi_import::ImportError;

use crate::{bitstream::Stream, budget::Budget, invalid, reserved};

const SELECTOR_BYTES: usize = 3;

pub(super) struct GroupSplit {
    pub(super) group_count_at: usize,
    pub(super) group_index: usize,
    pub(super) header_at: usize,
    pub(super) descriptors_at: usize,
    pub(super) descriptor_cut: usize,
    pub(super) encodings_at: usize,
    pub(super) prefix_count: usize,
    pub(super) count: usize,
    pub(super) value_cut: usize,
    pub(super) transforms_at: usize,
    pub(super) transform_cut: usize,
}

struct Center {
    at: usize,
    value: [u8; 4],
}

pub(crate) struct BackendInput<'a> {
    original: &'a [u8],
    split: Option<GroupSplit>,
    centers: Vec<Center>,
}

impl<'a> BackendInput<'a> {
    pub(crate) fn new(original: &'a [u8]) -> Self {
        Self {
            original,
            split: None,
            centers: Vec::new(),
        }
    }

    pub(super) fn offset(&self, suffix: Stream<'_>) -> usize {
        self.original.len() - suffix.remaining().len()
    }

    pub(super) fn split(
        &mut self,
        split: GroupSplit,
        corners: usize,
        budget: &mut Budget,
    ) -> Result<(), ImportError> {
        budget.retain(256 + corners as u64 * 76)?;
        budget.work(corners as u64 * 28)?;
        self.split = Some(split);
        Ok(())
    }

    pub(super) fn insert_center(
        &mut self,
        suffix: Stream<'_>,
        center: i32,
        budget: &mut Budget,
    ) -> Result<(), ImportError> {
        if self.centers.len() == self.centers.capacity() {
            let additional = self.centers.len().max(1);
            budget.retain(additional as u64 * size_of::<Center>() as u64)?;
            self.centers
                .try_reserve_exact(additional)
                .map_err(|_| ImportError::allocation("Draco octahedral centers", additional))?;
        }
        self.centers.push(Center {
            at: self.offset(suffix),
            value: center.to_le_bytes(),
        });
        Ok(())
    }

    pub(crate) fn into_bytes(self, budget: &mut Budget) -> Result<Cow<'a, [u8]>, ImportError> {
        if self.split.is_none() && self.centers.is_empty() {
            return Ok(Cow::Borrowed(self.original));
        }
        let original_len = self.original.len();
        let split_extra = self.split.as_ref().map_or(0, |split| {
            SELECTOR_BYTES
                + count_width(split.prefix_count)
                + count_width(split.count - split.prefix_count)
                - (split.descriptors_at - split.header_at)
        });
        let len = original_len
            .checked_add(split_extra + self.centers.len() * 4)
            .ok_or_else(|| invalid("adapted attribute stream size overflow"))?;
        budget.retain(len as u64)?;
        budget.work(len as u64 + self.centers.len() as u64 * 16)?;
        let mut bytes = reserved(len, "Draco backend input")?;
        if let Some(split) = &self.split {
            self.write_split(split, &mut bytes)?;
        } else {
            self.copy_range(0..original_len, &mut bytes);
        }
        Ok(Cow::Owned(bytes))
    }

    fn write_split(&self, split: &GroupSplit, out: &mut Vec<u8>) -> Result<(), ImportError> {
        let identifier_start = split.group_count_at + 1;
        let split_identifier_end = identifier_start + (split.group_index + 1) * SELECTOR_BYTES;
        let groups = self.original[split.group_count_at]
            .checked_add(1)
            .ok_or_else(|| invalid("too many adapted attribute groups"))?;
        self.copy_range(0..split.group_count_at, out);
        out.push(groups);
        self.copy_range(identifier_start..split_identifier_end, out);
        self.copy_range(
            split_identifier_end - SELECTOR_BYTES..split_identifier_end,
            out,
        );
        self.copy_range(split_identifier_end..split.header_at, out);

        let encoding_cut = split.encodings_at + split.prefix_count;
        let encodings_end = split.encodings_at + split.count;
        write_count(split.prefix_count, out);
        self.copy_range(split.descriptors_at..split.descriptor_cut, out);
        self.copy_range(split.encodings_at..encoding_cut, out);
        write_count(split.count - split.prefix_count, out);
        self.copy_range(split.descriptor_cut..split.encodings_at, out);
        self.copy_range(encoding_cut..encodings_end, out);

        self.copy_range(encodings_end..split.value_cut, out);
        self.copy_range(split.transforms_at..split.transform_cut, out);
        self.copy_range(split.value_cut..split.transforms_at, out);
        self.copy_range(split.transform_cut..self.original.len(), out);
        Ok(())
    }

    fn copy_range(&self, range: Range<usize>, out: &mut Vec<u8>) {
        let mut start = range.start;
        let first = self.centers.partition_point(|center| center.at <= start);
        for center in &self.centers[first..] {
            if center.at > range.end {
                break;
            }
            out.extend_from_slice(&self.original[start..center.at]);
            out.extend_from_slice(&center.value);
            start = center.at;
        }
        out.extend_from_slice(&self.original[start..range.end]);
    }
}

fn count_width(count: usize) -> usize {
    1 + usize::from(count >= 128)
}

fn write_count(count: usize, out: &mut Vec<u8>) {
    if count >= 128 {
        out.push((count as u8) | 0x80);
        out.push((count >> 7) as u8);
    } else {
        out.push(count as u8);
    }
}
