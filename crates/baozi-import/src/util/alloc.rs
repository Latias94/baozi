//! Fallible allocation helpers for format importers.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash};

use crate::ImportError;

/// Reserves vector capacity with amortized growth and a named allocation error.
pub fn try_reserve<T>(
    values: &mut Vec<T>,
    additional: usize,
    resource: &'static str,
) -> Result<(), ImportError> {
    values
        .try_reserve(additional)
        .map_err(|_| ImportError::allocation(resource, additional))
}

/// Reserves vector capacity for the requested elements without deliberate over-allocation.
pub fn try_reserve_exact<T>(
    values: &mut Vec<T>,
    additional: usize,
    resource: &'static str,
) -> Result<(), ImportError> {
    values
        .try_reserve_exact(additional)
        .map_err(|_| ImportError::allocation(resource, additional))
}

/// Reserves capacity for additional map entries with a named allocation error.
pub fn try_reserve_map<K: Eq + Hash, V, S: BuildHasher>(
    entries: &mut HashMap<K, V, S>,
    additional: usize,
    resource: &'static str,
) -> Result<(), ImportError> {
    entries
        .try_reserve(additional)
        .map_err(|_| ImportError::allocation(resource, additional))
}

/// Reserves capacity for additional set entries with a named allocation error.
pub fn try_reserve_set<T: Eq + Hash, S: BuildHasher>(
    entries: &mut HashSet<T, S>,
    additional: usize,
    resource: &'static str,
) -> Result<(), ImportError> {
    entries
        .try_reserve(additional)
        .map_err(|_| ImportError::allocation(resource, additional))
}
