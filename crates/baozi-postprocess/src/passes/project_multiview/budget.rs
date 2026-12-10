use std::{
    cell::Cell,
    cmp::Ordering,
    mem::size_of,
    ops::{Deref, DerefMut},
};

use crate::{PassContext, PostProcessError, PostProcessErrorKind};

use super::ProjectMultiviewConfig;

pub(super) fn exhausted(resource: &str) -> PostProcessError {
    PostProcessErrorKind::LimitExceeded(format!("multiview projection {resource} budget exceeded"))
        .into()
}

pub(super) fn add(left: usize, right: usize) -> Result<usize, PostProcessError> {
    left.checked_add(right).ok_or_else(|| exhausted("memory"))
}

pub(super) fn bytes<T>(count: usize) -> Result<usize, PostProcessError> {
    count
        .checked_mul(size_of::<T>())
        .ok_or_else(|| exhausted("memory"))
}

pub(super) struct Work<'a, 'ctx> {
    pub context: &'a PassContext<'ctx>,
    memory: Memory,
    raster: Cell<u64>,
    nesting: Cell<usize>,
}

impl<'a, 'ctx> Work<'a, 'ctx> {
    pub fn new(config: &ProjectMultiviewConfig, context: &'a PassContext<'ctx>) -> Self {
        let context_budget = context.budget();
        Self {
            context,
            memory: Memory {
                live: Cell::new(0),
                limit: config.max_peak_bytes().min(context_budget.max_memory_bytes),
            },
            raster: Cell::new(config.max_raster_pixels()),
            nesting: Cell::new(context_budget.max_nesting_work),
        }
    }

    pub fn raster(&self, pixels: usize) -> Result<(), PostProcessError> {
        let pixels = u64::try_from(pixels).map_err(|_| exhausted("raster-pixel"))?;
        self.raster.set(
            self.raster
                .get()
                .checked_sub(pixels)
                .ok_or_else(|| exhausted("raster-pixel"))?,
        );
        self.context.check_cancelled()
    }

    pub fn step(&self) -> Result<(), PostProcessError> {
        self.charge_steps(1)
    }

    pub fn charge_steps(&self, count: usize) -> Result<(), PostProcessError> {
        self.nesting.set(
            self.nesting
                .get()
                .checked_sub(count)
                .ok_or_else(|| exhausted("geometry and chart work"))?,
        );
        self.context.check_cancelled()
    }

    pub fn steps_left(&self) -> usize {
        self.nesting.get()
    }

    pub fn remaining(&self) -> usize {
        self.memory.limit - self.memory.live.get()
    }

    pub fn charge(&self, count: usize) -> Result<Charge<'_>, PostProcessError> {
        self.memory.charge(count)
    }

    pub fn buffer<T>(&self) -> Buffer<'_, T> {
        Buffer {
            rows: Vec::new(),
            charge: Charge {
                memory: &self.memory,
                count: 0,
            },
        }
    }

    pub fn sort<T>(
        &self,
        rows: &mut [T],
        compare: impl Fn(&T, &T) -> Ordering,
    ) -> Result<(), PostProcessError> {
        let sift = |rows: &mut [T], mut root: usize| -> Result<(), PostProcessError> {
            while root < rows.len() / 2 {
                self.step()?;
                let mut child = 2 * root + 1;
                if child + 1 < rows.len() && compare(&rows[child], &rows[child + 1]).is_lt() {
                    child += 1;
                }
                if !compare(&rows[root], &rows[child]).is_lt() {
                    break;
                }
                rows.swap(root, child);
                root = child;
            }
            Ok(())
        };
        for root in (0..rows.len() / 2).rev() {
            sift(rows, root)?;
        }
        for end in (1..rows.len()).rev() {
            rows.swap(0, end);
            sift(&mut rows[..end], 0)?;
        }
        Ok(())
    }

    pub fn filled<T: Copy>(
        &self,
        count: usize,
        value: T,
    ) -> Result<Buffer<'_, T>, PostProcessError> {
        let mut buffer = self.buffer();
        buffer.reserve(count)?;
        for start in (0..count).step_by(4096) {
            self.context.check_cancelled()?;
            buffer.rows.resize(start + (count - start).min(4096), value);
        }
        Ok(buffer)
    }
}

struct Memory {
    live: Cell<usize>,
    limit: usize,
}

impl Memory {
    fn charge(&self, count: usize) -> Result<Charge<'_>, PostProcessError> {
        let live = add(self.live.get(), count)?;
        if live > self.limit {
            return Err(PostProcessErrorKind::LimitExceeded(format!(
                "multiview projection memory budget exceeded ({live} bytes requested, limit {} bytes)",
                self.limit
            ))
            .into());
        }
        self.live.set(live);
        Ok(Charge {
            memory: self,
            count,
        })
    }
}

pub(super) struct Charge<'a> {
    memory: &'a Memory,
    count: usize,
}

impl Charge<'_> {
    pub fn retain(mut self) {
        self.count = 0;
    }
}

impl Drop for Charge<'_> {
    fn drop(&mut self) {
        self.memory.live.set(self.memory.live.get() - self.count);
    }
}

pub(super) struct Buffer<'a, T> {
    rows: Vec<T>,
    charge: Charge<'a>,
}

impl<T> Buffer<'_, T> {
    pub fn reserve(&mut self, capacity: usize) -> Result<(), PostProcessError> {
        if capacity > self.rows.capacity() {
            let new = self.charge.memory.charge(bytes::<T>(capacity)?)?;
            self.rows.try_reserve_exact(capacity - self.rows.len())?;
            self.charge = new;
        }
        Ok(())
    }

    pub fn push(&mut self, value: T) -> Result<(), PostProcessError> {
        if self.rows.len() == self.rows.capacity() {
            self.reserve(self.rows.len().saturating_mul(2).max(4))?;
        }
        self.rows.push(value);
        Ok(())
    }

    pub fn pop(&mut self) -> Option<T> {
        self.rows.pop()
    }

    pub fn clear(&mut self) {
        self.rows.clear();
    }

    pub fn into_retained(self) -> Vec<T> {
        self.charge.retain();
        self.rows
    }
}

impl<T> Deref for Buffer<'_, T> {
    type Target = [T];

    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl<T> DerefMut for Buffer<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.rows
    }
}
