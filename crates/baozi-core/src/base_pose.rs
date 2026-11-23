//! Derived queries over authored node base poses, without Scene mutation or time sampling.

use std::{alloc::Layout, fmt, mem::size_of};

use baozi_operation::CancellationToken;
use thiserror::Error;

use crate::{
    Aabb, AttributeData, MeshInstanceId, MeshInstanceRef, NodeId, NodeRef, NumericConversionError,
    PrimitiveId, SceneEntityKind, SceneGenerationId, SceneLookupError, ValidatedScene,
};

const IDENTITY: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Explicit bounds for a derived spatial query, independent of Scene storage accounting.
///
/// World-table work counts one unit per source node for evaluation and final output.
/// A forest with child edges also counts one unit per node for slot initialization.
/// A single-node world query counts one unit per node on its ancestor path, including itself.
/// Placement visits account for work and scratch capacity as described by
/// [`ValidatedScene::visit_base_pose_placements`].
/// Bounds-query work counts visited instances, effective morph weights, primitives,
/// and logical Position elements.
/// Point transformations use fixed-size F64 arithmetic.
/// Sparse bounds transform explicit rows and, at its first omitted ordinal, the default once.
/// Repeated implicit rows keep their logical work charges in batches of at most 256, with a
/// cancellation check before each batch; no repeated point arithmetic or heap storage is needed.
/// World-table bytes bound the combined actual capacities of the owned F64 transform table and
/// any temporary `usize` traversal queue, excluding their inline owners. A forest of roots
/// appends final matrices directly, so it needs no queue. A single-node result owns its matrix
/// inline. A single-node query needs only the capacity of its temporary path. Bounds queries
/// allocate no heap storage or dense copies of sparse attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpatialQueryLimits {
    max_work: u64,
    max_bytes: u64,
}

impl SpatialQueryLimits {
    pub const fn new(max_work: u64, max_bytes: u64) -> Self {
        Self {
            max_work,
            max_bytes,
        }
    }

    pub const fn max_work(self) -> u64 {
        self.max_work
    }

    pub const fn max_bytes(self) -> u64 {
        self.max_bytes
    }
}

/// Which explicit query limit was exceeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpatialQueryLimit {
    Work,
    Bytes,
}

/// Why a read-only spatial query could not produce its complete result.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum SpatialQueryError {
    #[error(transparent)]
    Lookup(#[from] SceneLookupError),
    #[error("spatial query {limit:?} reached {actual}, above limit {maximum}")]
    LimitExceeded {
        limit: SpatialQueryLimit,
        actual: u64,
        maximum: u64,
    },
    #[error("spatial query size or work cannot be represented")]
    SizeOverflow,
    #[error("spatial query allocation failed")]
    AllocationFailed,
    #[error("spatial query cancelled")]
    Cancelled,
    #[error("base-pose world transform for {node:?} cannot be represented: {source}")]
    TransformNumeric {
        node: NodeId,
        #[source]
        source: NumericConversionError,
    },
    #[error(
        "world Position {vertex} of {primitive:?} in {instance:?} cannot be represented: {source}"
    )]
    PositionNumeric {
        instance: MeshInstanceId,
        primitive: PrimitiveId,
        vertex: u32,
        #[source]
        source: NumericConversionError,
    },
    #[error("static bounds do not evaluate the skin bound to {instance:?}")]
    SkinUnsupported { instance: MeshInstanceId },
    #[error("static bounds do not evaluate nonzero morph weight {target} of {instance:?}")]
    NonzeroMorphWeight {
        instance: MeshInstanceId,
        target: u32,
    },
}

/// Owned, generation-bound local-to-world matrices for the authored node base pose.
///
/// Coordinates and units remain those of the originating Scene, including unknown declarations.
/// No clip is sampled, no skin is evaluated, and no geometry is changed. Construction visits the
/// existing node forest once; lookup is O(1). This table may outlive the Scene. After any Scene edit
/// publishes a new generation, derive a new table for queries on that output.
///
/// Authored matrix/TRS components remain F32 and widen exactly on read. Local-matrix derivation,
/// parent composition and point transformation all compute and retain F64, with no F32 rounding.
/// Nonfinite arithmetic and multiplication of nonzero operands rounding to zero are rejected;
/// finite F64 subnormals and exact cancellation to zero are accepted. F64 arithmetic is not exact
/// real arithmetic and does not preserve every residual smaller than an F64 result's precision.
pub struct BasePoseWorldTransforms {
    generation: SceneGenerationId,
    transforms: WorldTransforms,
}

enum WorldTransforms {
    Single([[f64; 4]; 4]),
    Many(Vec<[[f64; 4]; 4]>),
}

impl fmt::Debug for BasePoseWorldTransforms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BasePoseWorldTransforms")
            .field("generation", &self.generation)
            .field("node_count", &self.node_count())
            .finish()
    }
}

impl BasePoseWorldTransforms {
    pub const fn generation(&self) -> SceneGenerationId {
        self.generation
    }

    pub fn node_count(&self) -> usize {
        match &self.transforms {
            WorldTransforms::Single(_) => 1,
            WorldTransforms::Many(transforms) => transforms.len(),
        }
    }

    /// Actual owned transform capacity in bytes, excluding this table's inline fields.
    ///
    /// The temporary traversal queue is released during construction and is not included here.
    pub fn allocated_bytes(&self) -> usize {
        match &self.transforms {
            WorldTransforms::Single(_) => 0,
            WorldTransforms::Many(transforms) => transforms.capacity() * size_of::<[[f64; 4]; 4]>(),
        }
    }

    /// Returns a node's local-to-world matrix in O(1), checking generation and range.
    ///
    /// The array is column-major with column-vector semantics: `p_world = matrix * p_local`.
    pub fn node_transform(&self, node: NodeId) -> Result<[[f64; 4]; 4], SceneLookupError> {
        self.check_generation(SceneEntityKind::Node, node.generation())?;
        let transform = match &self.transforms {
            WorldTransforms::Single(transform) => (node.index() == 0).then_some(*transform),
            WorldTransforms::Many(transforms) => transforms.get(node.index() as usize).copied(),
        };
        transform.ok_or(SceneLookupError::OutOfRange {
            kind: SceneEntityKind::Node,
            length: self.node_count(),
        })
    }

    /// Bounds all base Position vertices of one placement in the Scene's world coordinates.
    ///
    /// Includes unreferenced vertices and implicit sparse defaults, independently of topology or
    /// index-stream emptiness. Transforms actual positions, so shear does not inflate the result
    /// by introducing nonexistent local-box corners. Empty geometry returns `None`; a point has
    /// a zero-size `Some(Aabb)`. F32 Position widens exactly; F64 Position retains its width.
    /// The AABB encloses computed F64 world vertices, without an additional real-arithmetic
    /// interval, outward rounding or rasterization guarantee.
    ///
    /// Any skin or nonzero effective morph weight is rejected, including on empty geometry.
    /// Instance morph overrides take precedence over mesh defaults. Clips may be present; only
    /// authored base transforms are used. There is no animation-time parameter.
    ///
    /// Dense point arithmetic is linear in logical Position count. Sparse arithmetic is linear
    /// in explicit rows, plus one default when any row is implicit. Logical work admission still
    /// visits implicit runs in batches of at most 256.
    /// The query neither scans other instances nor allocates heap storage.
    pub fn instance_bounds(
        &self,
        instance: MeshInstanceRef<'_>,
        limits: SpatialQueryLimits,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Option<Aabb>, SpatialQueryError> {
        let mut query = Query::new(limits, cancellation)?;
        let bounds = self.bound_instance(instance, &mut query)?;
        query.poll()?;
        Ok(bounds)
    }

    /// Explicitly unions the bounds of every mesh instance in this exact Scene generation.
    ///
    /// Uninstanced meshes, cameras and lights do not contribute. One unsupported instance rejects
    /// the complete query. Shared geometry is visited once per placement, under its world matrix.
    /// The single work limit covers the complete scan; no partial bounds escape on failure.
    pub fn scene_bounds(
        &self,
        scene: &ValidatedScene,
        limits: SpatialQueryLimits,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Option<Aabb>, SpatialQueryError> {
        let mut query = Query::new(limits, cancellation)?;
        self.check_generation(SceneEntityKind::Node, scene.generation())?;
        let mut bounds = None;
        for instance in scene.mesh_instances() {
            if let Some(instance_bounds) = self.bound_instance(instance, &mut query)? {
                include_point(&mut bounds, instance_bounds.min);
                include_point(&mut bounds, instance_bounds.max);
            }
        }
        query.poll()?;
        Ok(bounds)
    }

    fn check_generation(
        &self,
        kind: SceneEntityKind,
        actual: SceneGenerationId,
    ) -> Result<(), SceneLookupError> {
        if actual != self.generation {
            return Err(SceneLookupError::GenerationMismatch {
                kind,
                expected: self.generation,
                actual,
            });
        }
        Ok(())
    }

    fn bound_instance(
        &self,
        instance: MeshInstanceRef<'_>,
        query: &mut Query<'_>,
    ) -> Result<Option<Aabb>, SpatialQueryError> {
        query.step()?;
        let id = instance.id();
        self.check_generation(SceneEntityKind::MeshInstance, id.generation())?;
        if instance.skin().is_some() {
            return Err(SpatialQueryError::SkinUnsupported { instance: id });
        }
        let mesh = instance.mesh();
        let weights = instance
            .morph_weights()
            .unwrap_or_else(|| mesh.default_morph_weights());
        for (target, &weight) in weights.iter().enumerate() {
            query.step()?;
            if weight != 0.0 {
                return Err(SpatialQueryError::NonzeroMorphWeight {
                    instance: id,
                    target: target as u32,
                });
            }
        }
        let world = self.node_transform(instance.node().id())?;
        let mut bounds = None;
        for primitive in mesh.primitives() {
            query.step()?;
            let Some(positions) = primitive.positions() else {
                continue;
            };
            let mut include = |vertex: u32, position: [f64; 3]| {
                let point = transform_point(world, position).map_err(|source| {
                    SpatialQueryError::PositionNumeric {
                        instance: id,
                        primitive: primitive.id(),
                        vertex,
                        source,
                    }
                })?;
                include_point(&mut bounds, point);
                Ok::<_, SpatialQueryError>(())
            };
            match positions.data() {
                AttributeData::DenseF32 { values, .. } => {
                    for (vertex, position) in values.as_chunks::<3>().0.iter().enumerate() {
                        query.step()?;
                        include(
                            vertex as u32,
                            [position[0], position[1], position[2]].map(f64::from),
                        )?;
                    }
                }
                AttributeData::DenseF64 { values, .. } => {
                    for (vertex, position) in values.as_chunks::<3>().0.iter().enumerate() {
                        query.step()?;
                        include(vertex as u32, [position[0], position[1], position[2]])?;
                    }
                }
                AttributeData::SparseF32 {
                    logical_count,
                    indices,
                    values,
                    default,
                    ..
                } => {
                    include_sparse_positions(
                        logical_count,
                        indices,
                        values,
                        default,
                        query,
                        &mut include,
                    )?;
                }
                AttributeData::SparseF64 {
                    logical_count,
                    indices,
                    values,
                    default,
                    ..
                } => {
                    include_sparse_positions(
                        logical_count,
                        indices,
                        values,
                        default,
                        query,
                        &mut include,
                    )?;
                }
                _ => unreachable!("validated Position has F32x3 or F64x3 storage"),
            }
        }
        Ok(bounds)
    }
}

fn include_sparse_positions<T: Copy + Into<f64>>(
    logical_count: u32,
    indices: &[u32],
    values: &[T],
    default: &[T],
    query: &mut Query<'_>,
    mut include: impl FnMut(u32, [f64; 3]) -> Result<(), SpatialQueryError>,
) -> Result<(), SpatialQueryError> {
    let mut next_vertex = 0;
    let mut default_seen = false;
    // The terminal ordinal includes a trailing implicit run without reading another value.
    for (explicit, vertex) in indices
        .iter()
        .copied()
        .chain(std::iter::once(logical_count))
        .enumerate()
    {
        if next_vertex < vertex {
            if !default_seen {
                query.step()?;
                include(
                    next_vertex,
                    [default[0].into(), default[1].into(), default[2].into()],
                )?;
                default_seen = true;
                next_vertex += 1;
            }
            query.advance(vertex - next_vertex)?;
        }
        if explicit == indices.len() {
            break;
        }
        query.step()?;
        let start = explicit * 3;
        include(
            vertex,
            [
                values[start].into(),
                values[start + 1].into(),
                values[start + 2].into(),
            ],
        )?;
        next_vertex = vertex + 1;
    }
    Ok(())
}

impl ValidatedScene {
    /// Derives all authored base-pose world matrices in O(node count) time and space.
    ///
    /// Traverses the retained forest, composing `parent_world * local`, with no dependence on
    /// source node order. Each root starts at its authored transform. The query preserves the
    /// Scene and its generation. Cancellation is checked before allocation, once per work
    /// unit, when dequeuing each parent, and before returning. Both query buffers are discarded
    /// on any failure.
    ///
    /// For N source nodes, a forest containing only roots takes N work units and writes its
    /// matrices once in source node order. A forest with child edges takes 2N units and uses an
    /// N-entry `usize` queue to compose matrices independently of source node order.
    /// A single-node result owns its one matrix inline.
    /// The complete work and combined requested matrix/queue capacity are checked before allocation;
    /// combined actual capacities are checked before initialization. The queue is released before
    /// returning, and the result's `allocated_bytes()` describes only its retained matrix storage.
    pub fn base_pose_world_transforms(
        &self,
        limits: SpatialQueryLimits,
        cancellation: Option<&CancellationToken>,
    ) -> Result<BasePoseWorldTransforms, SpatialQueryError> {
        let query = Query::new(limits, cancellation)?;
        let count = self.node_count();
        let has_children = count > 1 && self.root_count() < count;
        let work = u64::try_from(count).map_err(|_| SpatialQueryError::SizeOverflow)?;
        let work = work
            .checked_mul(1 + u64::from(has_children))
            .ok_or(SpatialQueryError::SizeOverflow)?;
        check_limit(SpatialQueryLimit::Work, work, limits.max_work)?;
        // The validated forest fixes the work count before allocation. Traversal only polls.
        if count == 1 {
            query.poll()?;
            let transforms =
                WorldTransforms::Single(self.base_pose_transform(0).local_columns_f64());
            query.poll()?;
            return Ok(BasePoseWorldTransforms {
                generation: self.generation(),
                transforms,
            });
        }
        let queued = if has_children { count } else { 0 };
        query.bytes(world_table_bytes(count, queued)?)?;
        let mut transforms = Vec::new();
        transforms
            .try_reserve_exact(count)
            .map_err(|_| SpatialQueryError::AllocationFailed)?;
        query.bytes(world_table_bytes(transforms.capacity(), queued)?)?;
        if has_children {
            let mut queue = Vec::<usize>::new();
            queue
                .try_reserve_exact(count)
                .map_err(|_| SpatialQueryError::AllocationFailed)?;
            query.bytes(world_table_bytes(transforms.capacity(), queue.capacity())?)?;
            for _ in 0..count {
                query.poll()?;
                transforms.push(IDENTITY);
            }
            for root in self.base_pose_children(None) {
                query.poll()?;
                let index = root.index() as usize;
                transforms[index] = self.base_pose_transform(index).local_columns_f64();
                queue.push(index);
            }
            let mut next = 0;
            while let Some(&node) = queue.get(next) {
                query.poll()?;
                next += 1;
                let parent = transforms[node];
                for child in self.base_pose_children(Some(node)) {
                    query.poll()?;
                    let index = child.index() as usize;
                    let world =
                        compose(parent, self.base_pose_transform(index).local_columns_f64())
                            .map_err(|source| SpatialQueryError::TransformNumeric {
                                node: child,
                                source,
                            })?;
                    transforms[index] = world;
                    queue.push(index);
                }
            }
        } else {
            for index in 0..count {
                query.poll()?;
                transforms.push(self.base_pose_transform(index).local_columns_f64());
            }
        }
        query.poll()?;
        Ok(BasePoseWorldTransforms {
            generation: self.generation(),
            transforms: WorldTransforms::Many(transforms),
        })
    }

    /// Visits each mesh instance in [`Self::mesh_instances`] order with its authored
    /// base-pose local-to-world matrix in column-major F64.
    ///
    /// Evaluates only placement nodes and their ancestors, using the same root-to-leaf
    /// composition and numeric checks as [`Self::base_pose_world_transforms`]. All placements
    /// share one work and scratch budget. A single placement uses the work and path storage of
    /// [`NodeRef::base_pose_world_transform`]. Otherwise, the query charges one unit per
    /// placement, one per distinct node cached while resolving nonroot paths, and one per
    /// nonroot leaf evaluation. The two most recent placement matrices are held inline. The
    /// arena retains matrices for nodes with children. Root placements use
    /// their authored transform directly. The query checks the arena's requested and actual
    /// capacities. Empty and all-root visits require no heap storage.
    ///
    /// Cancellation is polled at entry, during evaluation, before each callback and before
    /// returning. A failure can leave the callback with a prefix of the results. Scratch limits
    /// cover the query's heap storage. The caller owns any allocations made by the callback.
    pub fn visit_base_pose_placements<'scene>(
        &'scene self,
        limits: SpatialQueryLimits,
        cancellation: Option<&CancellationToken>,
        mut visit: impl FnMut(MeshInstanceRef<'scene>, [[f64; 4]; 4]),
    ) -> Result<(), SpatialQueryError> {
        let mut query = Query::new(limits, cancellation)?;
        let mut instances = self.mesh_instances();
        if instances.len() == 1 {
            let instance = instances.next().expect("one validated placement");
            let world = instance.node().base_pose_world_transform_in(&mut query)?;
            visit(instance, world);
            return query.poll();
        }

        let mut worlds = PlacementWorlds(Vec::new());
        let mut placements = [None; 2];
        let mut recent = 0;
        for instance in instances {
            query.step()?;
            let node = instance.node();
            let node_id = node.id();
            let world = if let Some((cached, world)) = &placements[recent]
                && *cached == node_id
            {
                *world
            } else {
                recent ^= 1;
                match &placements[recent] {
                    Some((cached, world)) if *cached == node_id => *world,
                    _ => {
                        let world = worlds.resolve_placement(self, node, &mut query)?;
                        placements[recent] = Some((node_id, world));
                        world
                    }
                }
            };
            query.poll()?;
            visit(instance, world);
        }
        query.poll()
    }
}

impl NodeRef<'_> {
    /// Derives this node's authored local-to-world matrix from its own ancestor path.
    ///
    /// Uses the same root-to-leaf F64 composition and numeric errors as
    /// [`ValidatedScene::base_pose_world_transforms`]. Work and temporary storage are bounded
    /// by path length. A root needs one work unit and no heap storage.
    pub fn base_pose_world_transform(
        self,
        limits: SpatialQueryLimits,
        cancellation: Option<&CancellationToken>,
    ) -> Result<[[f64; 4]; 4], SpatialQueryError> {
        let mut query = Query::new(limits, cancellation)?;
        self.base_pose_world_transform_in(&mut query)
    }

    #[inline]
    fn base_pose_world_transform_in(
        self,
        query: &mut Query<'_>,
    ) -> Result<[[f64; 4]; 4], SpatialQueryError> {
        query.step()?;
        let world = match self.parent() {
            Some(parent) => self.compose_ancestor_path(parent, query)?,
            None => self.authored_transform().local_columns_f64(),
        };
        query.poll()?;
        Ok(world)
    }

    fn compose_ancestor_path(
        self,
        mut root: Self,
        query: &mut Query<'_>,
    ) -> Result<[[f64; 4]; 4], SpatialQueryError> {
        let mut child_count = 1;
        loop {
            query.step()?;
            let Some(parent) = root.parent() else {
                break;
            };
            child_count += 1;
            root = parent;
        }

        let mut world = root.authored_transform().local_columns_f64();
        let path_bytes = |capacity: usize| {
            capacity
                .checked_mul(size_of::<Self>())
                .and_then(|bytes| u64::try_from(bytes).ok())
                .ok_or(SpatialQueryError::SizeOverflow)
        };
        query.bytes(path_bytes(child_count)?)?;
        let mut path = Vec::new();
        path.try_reserve_exact(child_count)
            .map_err(|_| SpatialQueryError::AllocationFailed)?;
        query.bytes(path_bytes(path.capacity())?)?;
        let mut node = self;
        for _ in 0..child_count {
            query.poll()?;
            path.push(node);
            node = node.parent().expect("measured ancestor path");
        }
        for node in path.into_iter().rev() {
            query.poll()?;
            world = compose(world, node.authored_transform().local_columns_f64()).map_err(
                |source| SpatialQueryError::TransformNumeric {
                    node: node.id(),
                    source,
                },
            )?;
        }
        Ok(world)
    }
}

struct PlacementWorld {
    world: [[f64; 4]; 4],
    node: u32,
    children: [u32; 2],
}

// Each trie entry stores a node and its world matrix. Links use arena indices, with zero
// denoting absence since the first entry is the trie root. Following the key's low bits
// first spreads nearby source indices. At depth 32 the prefix fixes the entire key.
struct PlacementWorlds(Vec<PlacementWorld>);

impl PlacementWorlds {
    fn resolve_placement(
        &mut self,
        scene: &ValidatedScene,
        node: NodeRef<'_>,
        query: &mut Query<'_>,
    ) -> Result<[[f64; 4]; 4], SpatialQueryError> {
        let Some(parent) = node.parent() else {
            return Ok(node.authored_transform().local_columns_f64());
        };
        if node.children().len() != 0 {
            // A placed node with children may also be needed as an ancestor.
            return self.resolve_path(scene, node, query);
        }

        // Charge the leaf before its ancestors, then compose it without an arena entry.
        query.step()?;
        let parent_world = self.resolve_path(scene, parent, query)?;
        query.poll()?;
        let local = node.authored_transform().local_columns_f64();
        compose(parent_world, local).map_err(|source| SpatialQueryError::TransformNumeric {
            node: node.id(),
            source,
        })
    }

    fn resolve_path(
        &mut self,
        scene: &ValidatedScene,
        mut node: NodeRef<'_>,
        query: &mut Query<'_>,
    ) -> Result<[[f64; 4]; 4], SpatialQueryError> {
        let start = self.0.len();
        let mut parent_world = 'ancestors: loop {
            query.poll()?;
            let key = node.id().index();
            let mut link = None;
            if !self.0.is_empty() {
                let mut slot = 0;
                let mut bits = key;
                loop {
                    let entry = &self.0[slot];
                    if entry.node == key {
                        // A validated ancestor path cannot revisit one of its pending entries.
                        break 'ancestors Some(entry.world);
                    }
                    let branch = (bits & 1) as usize;
                    bits >>= 1;
                    let child = entry.children[branch];
                    if child == 0 {
                        link = Some((slot, branch));
                        break;
                    }
                    slot = child as usize;
                }
            }
            let slot = self.append(key, query)?;
            if let Some((parent, branch)) = link {
                self.0[parent].children[branch] = slot;
            }
            let Some(parent) = node.parent() else {
                break None;
            };
            node = parent;
        };

        // The newly appended suffix is the uncached path in leaf-to-root order.
        for entry in self.0[start..].iter_mut().rev() {
            query.poll()?;
            let local = scene
                .base_pose_transform(entry.node as usize)
                .local_columns_f64();
            entry.world = if let Some(parent) = parent_world {
                compose(parent, local).map_err(|source| SpatialQueryError::TransformNumeric {
                    node: NodeId::new(scene.generation(), entry.node),
                    source,
                })?
            } else {
                local
            };
            parent_world = Some(entry.world);
        }
        Ok(parent_world.expect("placement or cached ancestor evaluated"))
    }

    fn append(&mut self, node: u32, query: &mut Query<'_>) -> Result<u32, SpatialQueryError> {
        query.step()?;
        let len = self.0.len();
        let slot = u32::try_from(len).map_err(|_| SpatialQueryError::SizeOverflow)?;
        if len == self.0.capacity() {
            let row_bytes = size_of::<PlacementWorld>();
            let budget =
                usize::try_from(query.limits.max_bytes / row_bytes as u64).unwrap_or(usize::MAX);
            // Cap doubling by the budget. If it cannot fit one more row, report that row's
            // required capacity before calling the allocator.
            let capacity = len
                .saturating_mul(2)
                .min(budget)
                .min(isize::MAX as usize / row_bytes)
                .min(u32::MAX as usize)
                .max(len + 1);
            let bytes = |capacity| {
                Layout::array::<PlacementWorld>(capacity)
                    .ok()
                    .and_then(|layout| u64::try_from(layout.size()).ok())
                    .ok_or(SpatialQueryError::SizeOverflow)
            };
            query.bytes(bytes(capacity)?)?;
            self.0
                .try_reserve_exact(capacity - len)
                .map_err(|_| SpatialQueryError::AllocationFailed)?;
            query.bytes(bytes(self.0.capacity())?)?;
        }
        self.0.push(PlacementWorld {
            world: IDENTITY,
            node,
            children: [0; 2],
        });
        Ok(slot)
    }
}

fn world_table_bytes(transforms: usize, queued_nodes: usize) -> Result<u64, SpatialQueryError> {
    let transform_bytes = transforms
        .checked_mul(size_of::<[[f64; 4]; 4]>())
        .ok_or(SpatialQueryError::SizeOverflow)?;
    let queue_bytes = queued_nodes
        .checked_mul(size_of::<usize>())
        .ok_or(SpatialQueryError::SizeOverflow)?;
    let bytes = transform_bytes
        .checked_add(queue_bytes)
        .ok_or(SpatialQueryError::SizeOverflow)?;
    u64::try_from(bytes).map_err(|_| SpatialQueryError::SizeOverflow)
}

struct Query<'a> {
    limits: SpatialQueryLimits,
    cancellation: Option<&'a CancellationToken>,
    work: u64,
}

impl<'a> Query<'a> {
    fn new(
        limits: SpatialQueryLimits,
        cancellation: Option<&'a CancellationToken>,
    ) -> Result<Self, SpatialQueryError> {
        let query = Self {
            limits,
            cancellation,
            work: 0,
        };
        query.poll()?;
        Ok(query)
    }

    fn poll(&self) -> Result<(), SpatialQueryError> {
        if self
            .cancellation
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(SpatialQueryError::Cancelled);
        }
        Ok(())
    }

    fn step(&mut self) -> Result<(), SpatialQueryError> {
        self.poll()?;
        self.work = self
            .work
            .checked_add(1)
            .ok_or(SpatialQueryError::SizeOverflow)?;
        check_limit(SpatialQueryLimit::Work, self.work, self.limits.max_work)
    }

    fn advance(&mut self, mut count: u32) -> Result<(), SpatialQueryError> {
        while count != 0 {
            self.poll()?;
            let batch = count.min(256);
            let remaining = self.limits.max_work - self.work;
            if u64::from(batch) > remaining {
                // Report the same first denied logical unit as repeated step() calls.
                let actual = self
                    .limits
                    .max_work
                    .checked_add(1)
                    .ok_or(SpatialQueryError::SizeOverflow)?;
                return Err(SpatialQueryError::LimitExceeded {
                    limit: SpatialQueryLimit::Work,
                    actual,
                    maximum: self.limits.max_work,
                });
            }
            self.work += u64::from(batch);
            count -= batch;
        }
        Ok(())
    }

    fn bytes(&self, bytes: u64) -> Result<(), SpatialQueryError> {
        self.poll()?;
        check_limit(SpatialQueryLimit::Bytes, bytes, self.limits.max_bytes)
    }
}

fn check_limit(
    limit: SpatialQueryLimit,
    actual: u64,
    maximum: u64,
) -> Result<(), SpatialQueryError> {
    if actual > maximum {
        return Err(SpatialQueryError::LimitExceeded {
            limit,
            actual,
            maximum,
        });
    }
    Ok(())
}

fn checked_finite(value: f64) -> Result<f64, NumericConversionError> {
    if !value.is_finite() {
        return Err(NumericConversionError::NonFiniteOutput);
    }
    Ok(value)
}

fn checked_product(left: f64, right: f64) -> Result<f64, NumericConversionError> {
    let product = checked_finite(left * right)?;
    if left != 0.0 && right != 0.0 && product == 0.0 {
        return Err(NumericConversionError::UnderflowToZero);
    }
    Ok(product)
}

fn compose(
    parent: [[f64; 4]; 4],
    local: [[f64; 4]; 4],
) -> Result<[[f64; 4]; 4], NumericConversionError> {
    let mut world = IDENTITY;
    for (column, output) in local.into_iter().zip(&mut world) {
        for (row, cell) in output.iter_mut().take(3).enumerate() {
            *cell = checked_affine_row(&parent, column, row)?;
        }
    }
    Ok(world)
}

fn transform_point(
    matrix: [[f64; 4]; 4],
    position: [f64; 3],
) -> Result<[f64; 3], NumericConversionError> {
    let point = [position[0], position[1], position[2], 1.0];
    let mut output = [0.0; 3];
    for (row, cell) in output.iter_mut().enumerate() {
        *cell = checked_affine_row(&matrix, point, row)?;
    }
    Ok(output)
}

fn checked_affine_row(
    matrix: &[[f64; 4]; 4],
    values: [f64; 4],
    row: usize,
) -> Result<f64, NumericConversionError> {
    let mut sum = 0.0_f64;
    let mut residual = 0.0;
    // Neumaier summation retains addition residuals through cancellation with translation.
    for (column, value) in matrix.iter().zip(values) {
        let term = checked_product(column[row], value)?;
        let next = checked_finite(sum + term)?;
        residual += if sum.abs() >= term.abs() {
            (sum - next) + term
        } else {
            (term - next) + sum
        };
        sum = next;
    }
    checked_finite(sum + residual)
}

fn include_point(bounds: &mut Option<Aabb>, point: [f64; 3]) {
    if let Some(bounds) = bounds {
        for (axis, value) in point.into_iter().enumerate() {
            bounds.min[axis] = bounds.min[axis].min(value);
            bounds.max[axis] = bounds.max[axis].max(value);
        }
    } else {
        *bounds = Some(Aabb {
            min: point,
            max: point,
        });
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sparse_bounds_tests {
    use super::*;

    #[test]
    fn repeated_sparse_defaults_are_transformed_once_in_source_order() {
        for logical_count in [16, 4096, 65_536] {
            let mut query =
                Query::new(SpatialQueryLimits::new(u64::from(logical_count), 0), None).unwrap();
            let mut visited = Vec::new();
            include_sparse_positions(
                logical_count,
                &[logical_count - 1],
                &[1.0_f32, 2.0, 3.0],
                &[0.0; 3],
                &mut query,
                |vertex, position| {
                    visited.push((vertex, transform_point(IDENTITY, position).unwrap()));
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(
                visited,
                [(0, [0.0; 3]), (logical_count - 1, [1.0, 2.0, 3.0])]
            );
            assert_eq!(query.work, u64::from(logical_count));
        }
    }

    #[test]
    fn cancellation_after_first_default_precedes_implicit_work_limit() {
        for max_work in [1, u64::MAX] {
            let cancellation = CancellationToken::new();
            let mut query =
                Query::new(SpatialQueryLimits::new(max_work, 0), Some(&cancellation)).unwrap();
            let mut visits = 0;
            let result = include_sparse_positions(
                65_536,
                &[65_535],
                &[1.0_f64, 2.0, 3.0],
                &[0.0; 3],
                &mut query,
                |vertex, _| {
                    assert_eq!(vertex, 0);
                    visits += 1;
                    cancellation.cancel();
                    Ok(())
                },
            );
            assert_eq!(result, Err(SpatialQueryError::Cancelled));
            assert_eq!(visits, 1);
            assert_eq!(query.work, 1);
        }
    }

    #[test]
    fn implicit_admission_keeps_first_limit_error_ahead_of_work_overflow() {
        for (maximum, expected) in [
            (
                u64::MAX - 2,
                SpatialQueryError::LimitExceeded {
                    limit: SpatialQueryLimit::Work,
                    actual: u64::MAX - 1,
                    maximum: u64::MAX - 2,
                },
            ),
            (u64::MAX, SpatialQueryError::SizeOverflow),
        ] {
            let mut query = Query::new(SpatialQueryLimits::new(maximum, 0), None).unwrap();
            query.work = u64::MAX - 4;
            assert_eq!(query.advance(10), Err(expected));
        }
    }
}
