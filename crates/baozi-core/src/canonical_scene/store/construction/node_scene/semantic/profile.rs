use super::{NodeSceneSemanticResult, invariant};
use crate::canonical_scene::store::production::{CanonicalProfileOwner, SessionOpaqueReason};
use crate::canonical_scene::store::typed_storage::profile::{
    MetadataPayloads, ProfileState, ProfileStorage, SourcePayloads, StoredResource,
    StoredResourceStability, StoredSource, StoredSourceLocator,
};
use crate::canonical_scene::store::typed_storage::{GeometryStorage, TextRange};
use crate::provenance::{DigestAlgorithm, SourceObjectLocatorRef};
mod metadata;
use metadata::MetadataCursor;
pub(in crate::canonical_scene::store) use metadata::{
    NodeSceneProfileMetadataArray, NodeSceneProfileMetadataArrayKind,
    NodeSceneProfileMetadataEntry, NodeSceneProfileMetadataValue,
};

#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct NodeSceneProfileTables<'scene> {
    geometry: &'scene GeometryStorage,
    sources: &'scene SourcePayloads,
    state: &'scene ProfileState,
    metadata: &'scene MetadataPayloads,
}

impl<'scene> NodeSceneProfileTables<'scene> {
    pub(in crate::canonical_scene::store) fn try_new(
        profile: &'scene ProfileStorage,
        geometry: &'scene GeometryStorage,
    ) -> NodeSceneSemanticResult<Self> {
        Ok(Self {
            geometry,
            sources: &profile.sources,
            state: &profile.state,
            metadata: &profile.metadata,
        })
    }

    pub(in crate::canonical_scene::store) fn source_at(
        self,
        index: usize,
    ) -> NodeSceneSemanticResult<NodeSceneProfileSource<'scene>> {
        read_source(
            self.sources,
            index,
            self.sources
                .sources
                .get(index)
                .ok_or_else(|| invariant("source row is outside its actual table"))?,
        )
    }
    pub(in crate::canonical_scene::store) fn resource_at(
        self,
        index: usize,
    ) -> NodeSceneSemanticResult<NodeSceneProfileResource<'scene>> {
        read_resource(
            self.sources,
            index,
            self.sources
                .resources
                .get(index)
                .ok_or_else(|| invariant("resource row is outside its actual table"))?,
        )
    }
    pub(in crate::canonical_scene::store) fn source_origin(
        self,
        owner: CanonicalProfileOwner,
    ) -> Option<usize> {
        match owner {
            CanonicalProfileOwner::Attribute { primitive, local } => {
                let attribute = self
                    .geometry
                    .primitive_attributes(primitive as usize)?
                    .get(local as usize)?;
                attribute
                    .source_origin
                    .map(|source| (source.get() - 1) as usize)
            }
            owner => self
                .state
                .source_origins
                .binary_search_by_key(&owner, |row| row.owner)
                .ok()
                .map(|index| self.state.source_origins[index].source as usize),
        }
    }
    pub(super) fn into_cursor(self) -> NodeSceneProfileCursor<'scene> {
        NodeSceneProfileCursor {
            tables: self,
            next_resource: 0,
            next_source: 0,
            next_origin: 0,
            next_primitive_origin: 0,
            next_attribute_origin: 0,
            metadata: MetadataCursor::default(),
        }
    }
}

pub(in crate::canonical_scene::store) enum NodeSceneProfileStep<T> {
    Item(T),
    End,
}

#[must_use = "the profile cursor must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) struct NodeSceneProfileCursor<'scene> {
    tables: NodeSceneProfileTables<'scene>,
    next_resource: usize,
    next_source: usize,
    next_origin: usize,
    next_primitive_origin: usize,
    next_attribute_origin: usize,
    metadata: MetadataCursor<'scene>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::canonical_scene::store) struct NodeSceneProfileMetadataLanes<'scene> {
    text: Option<&'scene str>,
    bytes: Option<&'scene [u8]>,
    bools: Option<&'scene [u8]>,
    i64s: Option<&'scene [i64]>,
    u64s: Option<&'scene [u64]>,
    f64s: Option<&'scene [f64]>,
    f32s: Option<&'scene [f32]>,
}

impl<'scene> NodeSceneProfileMetadataLanes<'scene> {
    pub(in crate::canonical_scene::store) const fn text(self) -> Option<&'scene str> {
        self.text
    }

    pub(in crate::canonical_scene::store) const fn bytes(self) -> Option<&'scene [u8]> {
        self.bytes
    }

    pub(in crate::canonical_scene::store) const fn bools(self) -> Option<&'scene [u8]> {
        self.bools
    }

    pub(in crate::canonical_scene::store) const fn i64s(self) -> Option<&'scene [i64]> {
        self.i64s
    }

    pub(in crate::canonical_scene::store) const fn u64s(self) -> Option<&'scene [u64]> {
        self.u64s
    }

    pub(in crate::canonical_scene::store) const fn f64s(self) -> Option<&'scene [f64]> {
        self.f64s
    }

    pub(in crate::canonical_scene::store) const fn f32s(self) -> Option<&'scene [f32]> {
        self.f32s
    }
}

impl<'scene> NodeSceneProfileCursor<'scene> {
    pub(in crate::canonical_scene::store) fn resource_count(&self) -> usize {
        self.tables.sources.resources.len()
    }
    pub(in crate::canonical_scene::store) fn source_count(&self) -> usize {
        self.tables.sources.sources.len()
    }
    pub(in crate::canonical_scene::store) fn count_origins_with<E>(
        &self,
        mut observe: impl FnMut() -> Result<(), E>,
    ) -> Result<usize, E> {
        let mut count = self.tables.state.source_origins.len();
        for primitive in 0..self.tables.geometry.primitives().len() {
            let attributes = self
                .tables
                .geometry
                .primitive_attributes(primitive)
                .expect("validated primitive fields exist");
            if attributes.is_empty() {
                observe()?;
            }
            for attribute in attributes {
                observe()?;
                count += usize::from(attribute.source_origin.is_some());
            }
        }
        Ok(count)
    }
    pub(in crate::canonical_scene::store) fn source_text_bytes(&self) -> usize {
        self.tables.sources.text.len()
    }
    pub(in crate::canonical_scene::store) fn metadata_entry_count(&self) -> usize {
        self.tables.state.metadata_entries.len()
    }
    pub(in crate::canonical_scene::store) fn metadata_lanes(
        &self,
    ) -> NodeSceneProfileMetadataLanes<'scene> {
        let pools = self.tables.metadata;
        // Empty pools are absent lanes in the semantic transcript.
        NodeSceneProfileMetadataLanes {
            text: (!pools.text.is_empty()).then_some(pools.text.as_str()),
            bytes: (!pools.bytes.is_empty()).then_some(pools.bytes.as_slice()),
            bools: (!pools.bools.is_empty()).then_some(pools.bools.as_slice()),
            i64s: (!pools.i64s.is_empty()).then_some(pools.i64s.as_slice()),
            u64s: (!pools.u64s.is_empty()).then_some(pools.u64s.as_slice()),
            f64s: (!pools.f64s.is_empty()).then_some(pools.f64s.as_slice()),
            f32s: (!pools.f32s.is_empty()).then_some(pools.f32s.as_slice()),
        }
    }

    pub(in crate::canonical_scene::store) fn step_resource(
        &mut self,
    ) -> NodeSceneSemanticResult<NodeSceneProfileStep<NodeSceneProfileResource<'scene>>> {
        if self.next_resource == self.resource_count() {
            return Ok(NodeSceneProfileStep::End);
        }
        let row = self.tables.resource_at(self.next_resource)?;
        self.next_resource += 1;
        Ok(NodeSceneProfileStep::Item(row))
    }
    pub(in crate::canonical_scene::store) fn step_source(
        &mut self,
    ) -> NodeSceneSemanticResult<NodeSceneProfileStep<NodeSceneProfileSource<'scene>>> {
        if self.next_source == self.source_count() {
            return Ok(NodeSceneProfileStep::End);
        }
        let row = self.tables.source_at(self.next_source)?;
        self.next_source += 1;
        Ok(NodeSceneProfileStep::Item(row))
    }
    /// Merges flat and inline origins in canonical owner order.
    /// Every visited attribute requires admission, including those without an origin.
    pub(in crate::canonical_scene::store) fn next_origin<E>(
        &mut self,
        mut observe: impl FnMut() -> Result<(), E>,
    ) -> Result<Option<NodeSceneProfileOrigin>, E> {
        let origins = &self.tables.state.source_origins;
        // The flat table has no Attribute owners; this domain lies between its two parts.
        if let Some(row) = origins.get(self.next_origin)
            && row.owner
                < (CanonicalProfileOwner::Attribute {
                    primitive: 0,
                    local: 0,
                })
        {
            self.next_origin += 1;
            return Ok(Some(NodeSceneProfileOrigin {
                owner: row.owner,
                source: row.source as usize,
            }));
        }
        while self.next_primitive_origin < self.tables.geometry.primitives().len() {
            let attributes = self
                .tables
                .geometry
                .primitive_attributes(self.next_primitive_origin)
                .expect("validated primitive fields exist");
            if attributes.is_empty() {
                observe()?;
            }
            while let Some(attribute) = attributes.get(self.next_attribute_origin) {
                observe()?;
                let local = self.next_attribute_origin;
                self.next_attribute_origin += 1;
                if let Some(source) = attribute.source_origin {
                    return Ok(Some(NodeSceneProfileOrigin {
                        owner: CanonicalProfileOwner::Attribute {
                            primitive: self.next_primitive_origin as u32,
                            local: local as u32,
                        },
                        source: (source.get() - 1) as usize,
                    }));
                }
            }
            self.next_primitive_origin += 1;
            self.next_attribute_origin = 0;
        }
        let Some(row) = origins.get(self.next_origin) else {
            return Ok(None);
        };
        self.next_origin += 1;
        Ok(Some(NodeSceneProfileOrigin {
            owner: row.owner,
            source: row.source as usize,
        }))
    }
    pub(in crate::canonical_scene::store) fn next_metadata_entry(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneProfileMetadataEntry<'scene>>> {
        self.metadata.next(
            self.tables.state,
            self.tables.metadata,
            self.tables.geometry,
        )
    }
    pub(in crate::canonical_scene::store) fn finish(self) -> NodeSceneSemanticResult<()> {
        if self.next_resource != self.resource_count()
            || self.next_source != self.source_count()
            || self.next_origin != self.tables.state.source_origins.len()
            || self.next_primitive_origin != self.tables.geometry.primitives().len()
            || self.next_attribute_origin != 0
        {
            return Err(invariant(
                "profile cursor ended before real source rows were exhausted",
            ));
        }
        self.metadata
            .finish(self.tables.state, self.tables.metadata)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct NodeSceneProfileOrigin {
    pub(in crate::canonical_scene::store) owner: CanonicalProfileOwner,
    pub(in crate::canonical_scene::store) source: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum NodeSceneProfileResourceStability<'scene> {
    Stable {
        owner: &'scene str,
        schema: &'scene str,
        schema_version: u32,
    },
    SessionOpaque(SessionOpaqueReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct NodeSceneProfileResource<'scene> {
    index: usize,
    identity: &'scene str,
    stability: NodeSceneProfileResourceStability<'scene>,
}

impl<'scene> NodeSceneProfileResource<'scene> {
    pub(in crate::canonical_scene::store) const fn index(self) -> usize {
        self.index
    }

    pub(in crate::canonical_scene::store) const fn identity(self) -> &'scene str {
        self.identity
    }

    pub(in crate::canonical_scene::store) const fn stability(
        self,
    ) -> NodeSceneProfileResourceStability<'scene> {
        self.stability
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct NodeSceneProfileDigest<'scene> {
    algorithm: DigestAlgorithm,
    bytes: &'scene [u8],
}

impl<'scene> NodeSceneProfileDigest<'scene> {
    pub(in crate::canonical_scene::store) const fn algorithm(self) -> DigestAlgorithm {
        self.algorithm
    }

    pub(in crate::canonical_scene::store) const fn bytes(self) -> &'scene [u8] {
        self.bytes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct NodeSceneProfileSource<'scene> {
    index: usize,
    resource: usize,
    format: &'scene str,
    locator: SourceObjectLocatorRef<'scene>,
    display_name: Option<&'scene str>,
    content_digest: Option<NodeSceneProfileDigest<'scene>>,
}

impl<'scene> NodeSceneProfileSource<'scene> {
    pub(in crate::canonical_scene::store) const fn index(self) -> usize {
        self.index
    }

    pub(in crate::canonical_scene::store) const fn resource(self) -> usize {
        self.resource
    }

    pub(in crate::canonical_scene::store) const fn format(self) -> &'scene str {
        self.format
    }

    pub(in crate::canonical_scene::store) const fn locator(self) -> SourceObjectLocatorRef<'scene> {
        self.locator
    }

    pub(in crate::canonical_scene::store) const fn display_name(self) -> Option<&'scene str> {
        self.display_name
    }

    pub(in crate::canonical_scene::store) const fn content_digest(
        self,
    ) -> Option<NodeSceneProfileDigest<'scene>> {
        self.content_digest
    }
}

fn read_resource<'scene>(
    payloads: &'scene SourcePayloads,
    row: usize,
    resource: &'scene StoredResource,
) -> NodeSceneSemanticResult<NodeSceneProfileResource<'scene>> {
    let text = payloads.text.as_str();
    let stability = match resource.stability {
        StoredResourceStability::Stable {
            owner,
            schema,
            version,
        } => NodeSceneProfileResourceStability::Stable {
            owner: read_text(text, owner)?,
            schema: read_text(text, schema)?,
            schema_version: version.get(),
        },
        StoredResourceStability::SessionOpaque(reason) => {
            NodeSceneProfileResourceStability::SessionOpaque(reason)
        }
    };
    Ok(NodeSceneProfileResource {
        index: row,
        identity: read_text(text, resource.identity)?,
        stability,
    })
}

fn read_source<'scene>(
    payloads: &'scene SourcePayloads,
    row: usize,
    source: &'scene StoredSource,
) -> NodeSceneSemanticResult<NodeSceneProfileSource<'scene>> {
    let resource = index(source.resource)?;
    if resource >= payloads.resources.len() {
        return Err(invariant(
            "validated profile source is outside resource space",
        ));
    }
    let text = payloads.text.as_str();
    let locator = match source.locator {
        StoredSourceLocator::Indexed { kind, index } => {
            SourceObjectLocatorRef::Indexed { kind, index }
        }
        StoredSourceLocator::Structural(locator) => SourceObjectLocatorRef::Structural(locator),
        StoredSourceLocator::Namespaced {
            schema,
            version,
            value,
        } => SourceObjectLocatorRef::Namespaced {
            schema: read_text(text, schema)?,
            schema_version: version.get(),
            value: read_text(text, value)?,
        },
    };
    Ok(NodeSceneProfileSource {
        index: row,
        resource,
        format: read_text(text, source.format)?,
        locator,
        display_name: source
            .display_name
            .map(|range| read_text(text, range))
            .transpose()?,
        content_digest: source
            .content_digest
            .as_ref()
            .map(|digest| NodeSceneProfileDigest {
                algorithm: digest.algorithm(),
                bytes: digest.as_bytes(),
            }),
    })
}

fn read_text(text: &str, range: TextRange) -> NodeSceneSemanticResult<&str> {
    range
        .get_str(text)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invariant("validated profile text range is unreadable or empty"))
}

fn index(value: u32) -> NodeSceneSemanticResult<usize> {
    usize::try_from(value).map_err(|_| invariant("validated profile index does not fit usize"))
}
