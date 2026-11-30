use std::mem::size_of;

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{CustomPropertiesOptions, DecodeBudget, ImportContext, ImportError};

use crate::{invalid, push, xml::Element};

const NAMESPACE: &str = "collada.extra";
const ENTRY_BYTES: usize = size_of::<(String, MetadataValue)>();
// Allow for B-tree node allocation and spare slots in partially filled nodes.
const MAP_BASE_BYTES: usize = 16 * ENTRY_BYTES;
const MAP_ENTRY_BYTES: usize = 4 * ENTRY_BYTES;

pub(crate) fn selection<'a>(ctx: &'a ImportContext<'_>) -> Option<&'a CustomPropertiesOptions> {
    match ctx.option::<CustomPropertiesOptions>()? {
        CustomPropertiesOptions::Disabled => None,
        CustomPropertiesOptions::PrefixAllowlist(prefixes) if prefixes.is_empty() => None,
        selection => Some(selection),
    }
}

pub(crate) fn capture(
    owner: Element<'_>,
    metadata: &mut MetadataMap,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let Some(selection) = selection(ctx) else {
        return Ok(());
    };
    let mut capture = Capture {
        profiles: MetadataMap::new(),
        path: Vec::new(),
        selection,
        budget,
        ctx,
    };
    capture.read(owner)?;
    if !capture.profiles.is_empty() {
        metadata.insert(copy(NAMESPACE)?, MetadataValue::Map(capture.profiles));
    }
    Ok(())
}

struct Capture<'doc, 'a, 'import> {
    profiles: MetadataMap,
    path: Vec<Element<'doc>>,
    selection: &'a CustomPropertiesOptions,
    budget: &'a DecodeBudget,
    ctx: &'a ImportContext<'import>,
}

impl<'doc> Capture<'doc, '_, '_> {
    fn read(&mut self, owner: Element<'doc>) -> Result<(), ImportError> {
        for child in owner.children() {
            self.ctx.check_cancelled()?;
            match child.name() {
                "extra" => {
                    for technique in child.children() {
                        self.ctx.check_cancelled()?;
                        if technique.name() == "technique"
                            && let Some(profile) = technique.attr("profile")
                            && !profile.trim().is_empty()
                        {
                            self.technique(technique, profile)?;
                        }
                    }
                }
                "mesh" if owner.name() == "geometry" => self.read(child)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn technique(&mut self, technique: Element<'doc>, profile: &str) -> Result<(), ImportError> {
        let mut next = technique.first_child();
        while let Some(element) = next {
            self.ctx.check_cancelled()?;
            if let Some(first_child) = element.first_child() {
                push(&mut self.path, element, self.ctx)?;
                next = Some(first_child);
                continue;
            }
            if self.selection.captures(element.name()) {
                self.leaf(profile, element)?;
            }
            next = element.next_sibling();
            while next.is_none() {
                let Some(parent) = self.path.pop() else { break };
                next = parent.next_sibling();
            }
        }
        Ok(())
    }

    fn leaf(&mut self, profile: &str, leaf: Element<'_>) -> Result<(), ImportError> {
        let first_leaf = self.profiles.is_empty();
        let new_profile = !self.profiles.contains_key(profile);
        let path_bytes = byte_sum(
            self.path
                .iter()
                .map(|element| element.name().len())
                .chain([self.path.len(), leaf.name().len()]),
        )?;
        let key_bytes = byte_sum([
            path_bytes,
            usize::from(new_profile) * profile.len(),
            usize::from(first_leaf) * NAMESPACE.len(),
        ])?;
        // The shared charge includes one entry. Cover the remaining map capacity
        // and reserve up to two array slots per value for geometric growth.
        // Each profile starts a path map. The first leaf also starts the entity
        // metadata map and the map of profiles within it.
        let text = leaf.text();
        let payload_bytes = byte_sum([
            text.len(),
            MAP_ENTRY_BYTES - ENTRY_BYTES + 2 * size_of::<MetadataValue>(),
            usize::from(new_profile) * (MAP_BASE_BYTES + MAP_ENTRY_BYTES),
            usize::from(first_leaf) * 2 * MAP_BASE_BYTES,
        ])?;
        self.budget
            .charge_custom_property(key_bytes, payload_bytes)?;

        if new_profile {
            self.profiles
                .insert(copy(profile)?, MetadataValue::Map(MetadataMap::new()));
        }
        let Some(MetadataValue::Map(properties)) = self.profiles.get_mut(profile) else {
            unreachable!("each profile owns a map of element paths");
        };
        let mut path = string_with_capacity(path_bytes)?;
        for element in &self.path {
            path.push_str(element.name());
            path.push('/');
        }
        path.push_str(leaf.name());
        let MetadataValue::Array(values) = properties
            .entry(path)
            .or_insert_with(|| MetadataValue::Array(Vec::new()))
        else {
            unreachable!("each element path owns an array of leaf texts");
        };
        if values.len() == values.capacity() {
            try_reserve_exact(
                values,
                values.len().max(1),
                "COLLADA custom property values",
            )?;
        }
        values.push(MetadataValue::String(copy(text)?));
        Ok(())
    }
}

fn byte_sum(parts: impl IntoIterator<Item = usize>) -> Result<usize, ImportError> {
    parts
        .into_iter()
        .try_fold(0usize, usize::checked_add)
        .ok_or_else(|| invalid("custom property storage overflow"))
}

fn string_with_capacity(bytes: usize) -> Result<String, ImportError> {
    let mut owned = String::new();
    owned
        .try_reserve_exact(bytes)
        .map_err(|_| ImportError::allocation("COLLADA custom property text", bytes))?;
    Ok(owned)
}

fn copy(text: &str) -> Result<String, ImportError> {
    let mut owned = string_with_capacity(text.len())?;
    owned.push_str(text);
    Ok(owned)
}
