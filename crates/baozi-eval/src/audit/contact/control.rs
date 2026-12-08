use std::mem::size_of;

use baozi_core::CancellationToken;

use crate::EvalError;

#[derive(Clone, Copy)]
pub(super) enum Stop {
    Budget,
    TriangleChecks,
    Cancelled,
    Invalid(&'static str),
}

pub(super) type WorkResult<T> = Result<T, Stop>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BudgetLimit {
    Bodies,
    CandidatePairs,
    TriangleChecks,
    Memory,
}

impl std::fmt::Display for BudgetLimit {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Bodies => "body budget (max_bodies)",
            Self::CandidatePairs => "candidate pair budget (max_candidate_pairs)",
            Self::TriangleChecks => "triangle check budget (max_triangle_checks)",
            Self::Memory => "memory budget (max_memory_bytes)",
        })
    }
}

pub(super) struct Work<'a> {
    pub(super) cancellation: Option<&'a CancellationToken>,
    pub(super) bytes: usize,
    pub(super) triangle_checks: usize,
    max_bytes: usize,
    max_checks: usize,
    steps: usize,
}

impl<'a> Work<'a> {
    pub(super) fn new(
        max_bytes: usize,
        max_checks: usize,
        cancellation: Option<&'a CancellationToken>,
    ) -> Self {
        Self {
            cancellation,
            bytes: 0,
            triangle_checks: 0,
            max_bytes,
            max_checks,
            steps: 0,
        }
    }

    pub(super) fn step(&mut self) -> WorkResult<()> {
        self.steps = self.steps.wrapping_add(1);
        if self.steps & 1023 == 0
            && self
                .cancellation
                .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(Stop::Cancelled);
        }
        Ok(())
    }

    pub(super) fn check_triangle(&mut self) -> WorkResult<()> {
        self.step()?;
        if self.triangle_checks == self.max_checks {
            return Err(Stop::TriangleChecks);
        }
        self.triangle_checks += 1;
        Ok(())
    }

    pub(super) fn charge(&mut self, bytes: Option<usize>) -> WorkResult<()> {
        let total = bytes
            .and_then(|bytes| self.bytes.checked_add(bytes))
            .ok_or(Stop::Budget)?;
        if total > self.max_bytes {
            return Err(Stop::Budget);
        }
        self.bytes = total;
        Ok(())
    }

    pub(super) fn vec<T>(&mut self, count: usize) -> WorkResult<Vec<T>> {
        let before = self.bytes;
        self.charge(count.checked_mul(size_of::<T>()))?;
        let mut values = Vec::new();
        if values.try_reserve_exact(count).is_err() {
            self.bytes = before;
            return Err(Stop::Budget);
        }
        Ok(values)
    }

    pub(super) fn remaining(&self) -> usize {
        self.max_bytes - self.bytes
    }

    pub(super) fn release<T>(&mut self, buffer: Vec<T>) {
        self.bytes -= buffer.capacity() * size_of::<T>();
    }

    pub(super) fn reserve<T>(&mut self, buffer: &mut Vec<T>, count: usize) -> WorkResult<()> {
        let required = buffer.len().checked_add(count).ok_or(Stop::Budget)?;
        if required > buffer.capacity() {
            let current = buffer.capacity();
            let target = required.max(
                current
                    .saturating_mul(2)
                    .min(self.remaining() / size_of::<T>()),
            );
            let before = self.bytes;
            self.charge(target.checked_mul(size_of::<T>()))?;
            if buffer.try_reserve_exact(target - buffer.len()).is_err() {
                self.bytes = before;
                return Err(Stop::Budget);
            }
            self.bytes -= current * size_of::<T>();
        }
        Ok(())
    }

    pub(super) fn leave_available<T>(
        &mut self,
        reserved: usize,
        run: impl FnOnce(&mut Self) -> WorkResult<T>,
    ) -> WorkResult<T> {
        let max_bytes = self.max_bytes;
        self.max_bytes -= reserved.min(self.remaining());
        let result = run(self);
        self.max_bytes = max_bytes;
        result
    }

    pub(super) fn transaction<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> WorkResult<T>,
    ) -> WorkResult<T> {
        let bytes = self.bytes;
        let result = run(self);
        if result.is_err() {
            self.bytes = bytes;
        }
        result
    }

    pub(super) fn scoped<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> WorkResult<T>,
    ) -> WorkResult<T> {
        let bytes = self.bytes;
        let result = run(self);
        self.bytes = bytes;
        result
    }
}

impl Stop {
    pub(super) fn occurrence(error: EvalError) -> Self {
        match Self::from_eval(error) {
            Ok(stop) => stop,
            Err(EvalError::InvalidData(message)) => Self::Invalid(message),
            Err(_) => Self::Invalid("invalid mesh occurrence"),
        }
    }

    pub(super) fn into_eval(self) -> EvalError {
        match self {
            Self::Budget | Self::TriangleChecks => EvalError::LimitExceeded("contact audit"),
            Self::Cancelled => EvalError::Cancelled,
            Self::Invalid(message) => EvalError::InvalidData(message),
        }
    }

    pub(super) fn from_eval(error: EvalError) -> Result<Self, EvalError> {
        match error {
            EvalError::Allocation | EvalError::LimitExceeded(_) => Ok(Self::Budget),
            EvalError::Cancelled => Ok(Self::Cancelled),
            other => Err(other),
        }
    }
}

pub(super) fn sort<T, K: Ord>(
    items: &mut [T],
    key: impl Fn(&T) -> K,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let sift = |items: &mut [T], mut root: usize, work: &mut Work<'_>| -> WorkResult<()> {
        while root < items.len() / 2 {
            work.step()?;
            let left = root * 2 + 1;
            let right = left + 1;
            let next = if right < items.len() && key(&items[left]) < key(&items[right]) {
                right
            } else {
                left
            };
            if key(&items[root]) >= key(&items[next]) {
                break;
            }
            items.swap(root, next);
            root = next;
        }
        Ok(())
    };
    for root in (0..items.len() / 2).rev() {
        sift(items, root, work)?;
    }
    for end in (1..items.len()).rev() {
        work.step()?;
        items.swap(0, end);
        sift(&mut items[..end], 0, work)?;
    }
    Ok(())
}
