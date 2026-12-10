use std::{
    cell::Cell,
    cmp::Ordering,
    mem::size_of,
    ops::{Deref, DerefMut},
};

use super::UvPackLimits;
use crate::{PassContext, PostProcessError};

pub(super) fn exhausted(limit: &str) -> PostProcessError {
    PostProcessError::invalid(format!("UV packing budget exhausted ({limit})"))
}

pub(in crate::passes) struct Work<'a, 'ctx> {
    pub limits: UvPackLimits,
    pub context: &'a PassContext<'ctx>,
    pub(in crate::passes) comparisons: Cell<usize>,
    scratch: Cell<usize>,
}

impl<'a, 'ctx> Work<'a, 'ctx> {
    pub fn new(limits: UvPackLimits, context: &'a PassContext<'ctx>) -> Self {
        Self {
            limits,
            context,
            comparisons: Cell::new(0),
            scratch: Cell::new(0),
        }
    }

    pub fn tick(&self, count: usize) -> Result<(), PostProcessError> {
        let old = self.comparisons.get();
        let next = old
            .checked_add(count)
            .filter(|&n| n <= self.limits.max_comparisons)
            .ok_or_else(|| exhausted("max_comparisons"))?;
        if old / 1024 != next / 1024 {
            self.context.check_cancelled()?;
        }
        self.comparisons.set(next);
        Ok(())
    }

    // A fallible in-place heapsort bounds both comparator work and scratch, and can stop
    // immediately on cancellation. Callers supply total keys for deterministic tie-breaking.
    pub fn sort<T>(
        &self,
        values: &mut [T],
        compare: impl Fn(&T, &T) -> Ordering,
    ) -> Result<(), PostProcessError> {
        let sift = |values: &mut [T], mut parent: usize| -> Result<(), PostProcessError> {
            while parent < values.len() / 2 {
                let left = 2 * parent + 1;
                let right = left + 1;
                self.tick(2)?;
                let child =
                    if right < values.len() && compare(&values[left], &values[right]).is_lt() {
                        right
                    } else {
                        left
                    };
                if !compare(&values[parent], &values[child]).is_lt() {
                    break;
                }
                values.swap(parent, child);
                parent = child;
            }
            Ok(())
        };
        for parent in (0..values.len() / 2).rev() {
            sift(values, parent)?;
        }
        for end in (1..values.len()).rev() {
            values.swap(0, end);
            sift(&mut values[..end], 0)?;
        }
        Ok(())
    }

    pub fn charge(&self, bytes: usize) -> Result<Charge<'_>, PostProcessError> {
        let total = self
            .scratch
            .get()
            .checked_add(bytes)
            .filter(|&n| n <= self.limits.max_scratch_bytes)
            .ok_or_else(|| exhausted("max_scratch_bytes"))?;
        self.scratch.set(total);
        Ok(Charge {
            total: &self.scratch,
            bytes,
        })
    }

    pub fn buffer<T>(&self) -> Buffer<'_, T> {
        Buffer {
            values: Vec::new(),
            allocation: Charge {
                total: &self.scratch,
                bytes: 0,
            },
            limit: self.limits.max_scratch_bytes,
        }
    }

    pub fn filled<T: Copy>(&self, len: usize, value: T) -> Result<Buffer<'_, T>, PostProcessError> {
        let mut output = self.buffer();
        output.reserve_exact(len)?;
        for start in (0..len).step_by(4096) {
            let chunk = (len - start).min(4096);
            self.tick(chunk)?;
            self.context.check_cancelled()?;
            output.values.resize(start + chunk, value);
        }
        Ok(output)
    }
}

pub(in crate::passes) struct Charge<'a> {
    total: &'a Cell<usize>,
    bytes: usize,
}

impl Charge<'_> {
    pub fn retain(mut self) {
        self.bytes = 0;
    }
}

impl Drop for Charge<'_> {
    fn drop(&mut self) {
        self.total.set(self.total.get() - self.bytes);
    }
}

pub(in crate::passes) struct Buffer<'a, T> {
    values: Vec<T>,
    allocation: Charge<'a>,
    limit: usize,
}

impl<T> Buffer<'_, T> {
    pub fn reserve_exact(&mut self, capacity: usize) -> Result<(), PostProcessError> {
        if capacity <= self.values.capacity() {
            return Ok(());
        }
        let bytes = capacity
            .checked_mul(size_of::<T>())
            .ok_or_else(|| exhausted("max_scratch_bytes"))?;
        let total = self.allocation.total;
        // Account for both allocations until the old storage has been released by Vec.
        let peak = total
            .get()
            .checked_add(bytes)
            .filter(|&n| n <= self.limit)
            .ok_or_else(|| exhausted("max_scratch_bytes"))?;
        self.values
            .try_reserve_exact(capacity - self.values.len())?;
        total.set(peak - self.allocation.bytes);
        self.allocation.bytes = bytes;
        Ok(())
    }

    pub fn push(&mut self, value: T) -> Result<(), PostProcessError> {
        if self.values.len() == self.values.capacity() {
            self.reserve_exact(self.values.capacity().saturating_mul(2).max(4))?;
        }
        self.values.push(value);
        Ok(())
    }

    pub fn swap_remove(&mut self, index: usize) -> T {
        self.values.swap_remove(index)
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }

    // Storage handed to a staged edit stays charged until the pass finishes.
    pub fn into_vec(mut self) -> Vec<T> {
        self.allocation.bytes = 0;
        self.values
    }
}

impl<T> Deref for Buffer<'_, T> {
    type Target = [T];

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

impl<T> DerefMut for Buffer<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}

pub(super) struct Groups<'a>(Buffer<'a, (usize, usize)>);

impl<'a> Groups<'a> {
    pub fn new(len: usize, work: &'a Work<'_, '_>) -> Result<Self, PostProcessError> {
        let mut parents = work.buffer();
        parents.reserve_exact(len)?;
        for i in 0..len {
            work.tick(1)?;
            parents.push((i, 1))?;
        }
        Ok(Self(parents))
    }

    pub fn root(&mut self, mut id: usize) -> usize {
        while self.0[id].0 != id {
            let parent = self.0[id].0;
            self.0[id].0 = self.0[parent].0;
            id = parent;
        }
        id
    }

    pub fn join(&mut self, a: usize, b: usize) {
        let (mut a, mut b) = (self.root(a), self.root(b));
        if a != b {
            if self.0[a].1 < self.0[b].1 {
                std::mem::swap(&mut a, &mut b);
            }
            self.0[b].0 = a;
            self.0[a].1 += self.0[b].1;
        }
    }
}
