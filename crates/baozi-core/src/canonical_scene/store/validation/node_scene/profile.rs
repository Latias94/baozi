//! Shared profile validation counts and scratch for the central Scene validator.

pub(in crate::canonical_scene::store) use crate::canonical_scene::store::typed_storage::profile::validation::{
    ProfileMeteredCounts, ProfileMeteredScratch,
};

#[cfg(test)]
mod tests;
