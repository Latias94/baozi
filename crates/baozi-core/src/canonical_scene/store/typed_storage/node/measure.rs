//! Invocation-local parent-chain validation without a retained graph representation.

use baozi_operation::CapacityPlan;

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::CanonicalAuthoringControl;
use crate::canonical_scene::store::production::input::{
    NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, Presence,
};
use crate::canonical_scene::store::schema::{
    NODE_SCENE_MATRIX_SCALAR_COUNT, NODE_SCENE_TRS_SCALAR_COUNT,
};
use crate::entity::AuthoredTransformKind;

use super::build::NodeStorageShape;
use super::{NodeAuthoringFailure, NodeAuthoringLimit, NodeAuthoringSemanticError};

#[derive(Debug)]
pub(in crate::canonical_scene::store) struct NodeConstruction<'input> {
    nodes: &'input [NodeAuthoringNode<'input>],
    roots: &'input [NodeLocalId],
    storage: NodeStorageShape,
    reference_count: u64,
    semantic_cells: u64,
}

impl<'input> NodeConstruction<'input> {
    pub(super) const fn source(&self) -> (&[NodeAuthoringNode<'input>], &[NodeLocalId]) {
        (self.nodes, self.roots)
    }

    pub(in crate::canonical_scene::store) const fn canonical_node_count(&self) -> u64 {
        self.authored_node_count() as u64 + 1
    }

    pub(in crate::canonical_scene::store) const fn authored_node_count(&self) -> usize {
        self.nodes.len()
    }

    pub(in crate::canonical_scene::store) const fn source_root_count(&self) -> usize {
        self.roots.len()
    }

    /// Includes synthetic-root/parent edges and camera/light attachment targets.
    pub(in crate::canonical_scene::store) const fn reference_count(&self) -> u64 {
        self.reference_count
    }

    pub(in crate::canonical_scene::store) const fn edge_count(&self) -> u64 {
        self.reference_count
    }

    /// Transform scalars plus the spatial attachment contribution 2N + A.
    pub(in crate::canonical_scene::store) const fn semantic_cell_count(&self) -> u64 {
        self.semantic_cells
    }

    pub(in crate::canonical_scene::store) const fn storage_shape(&self) -> NodeStorageShape {
        self.storage
    }
}

#[derive(Debug, Clone, Copy)]
enum VisitState {
    Unseen,
    Visiting,
    Depth(u32),
}

enum ParentStep {
    Resolved(u32),
    Parent(usize),
}

struct GraphScratch<R> {
    states: Vec<VisitState>,
    // The payload must be destroyed before releasing its reservation on every exit.
    reservation: R,
}

type MeasureResult<T, C> = Result<T, NodeAuthoringFailure<<C as CanonicalAuthoringControl>::Error>>;

struct MeasureContext<'control, C: CanonicalAuthoringControl> {
    control: &'control mut C,
    limits: SceneValidationLimits,
    references: u64,
    semantic_cells: u64,
}

impl<C: CanonicalAuthoringControl> MeasureContext<'_, C> {
    fn run_unit<T>(&mut self, action: impl FnMut() -> T) -> MeasureResult<T, C> {
        self.control
            .run_unit(action)
            .map_err(NodeAuthoringFailure::Control)
    }

    fn run_semantic_unit<T>(
        &mut self,
        action: impl FnMut() -> Result<T, NodeAuthoringSemanticError>,
    ) -> MeasureResult<T, C> {
        self.run_unit(action)?
            .map_err(NodeAuthoringFailure::Semantic)
    }

    fn add_relations(&mut self, count: u64) -> MeasureResult<(), C> {
        let references = self
            .references
            .checked_add(count)
            .ok_or(overflow("references"))?;
        check_limit(
            NodeAuthoringLimit::Edges,
            references,
            self.limits.max_edges(),
        )?;
        check_limit(
            NodeAuthoringLimit::References,
            references,
            self.limits.max_references(),
        )?;
        self.references = references;
        Ok(())
    }

    fn add_descriptor(
        &mut self,
        kind: AuthoredTransformKind,
        attachments: u64,
    ) -> MeasureResult<(), C> {
        let scalars = match kind {
            AuthoredTransformKind::Matrix => NODE_SCENE_MATRIX_SCALAR_COUNT as u64,
            AuthoredTransformKind::Trs => NODE_SCENE_TRS_SCALAR_COUNT as u64,
        };
        // Both attachment slots and every present target enter the Scene aggregate once.
        let semantic_cells = self
            .semantic_cells
            .checked_add(scalars)
            .and_then(|cells| cells.checked_add(2 + attachments))
            .ok_or(overflow("node semantic cells"))?;
        check_limit(
            NodeAuthoringLimit::SemanticCells,
            semantic_cells,
            self.limits.max_payload_cells(),
        )?;
        self.add_relations(attachments)?;
        self.semantic_cells = semantic_cells;
        Ok(())
    }
}

pub(in crate::canonical_scene::store) fn measure_nodes<'input, C: CanonicalAuthoringControl>(
    input: NodeAuthoringBatch<'input>,
    limits: SceneValidationLimits,
    control: &mut C,
) -> Result<NodeConstruction<'input>, NodeAuthoringFailure<C::Error>> {
    control.poll().map_err(NodeAuthoringFailure::Control)?;
    let mut context = MeasureContext {
        control,
        limits,
        references: 0,
        semantic_cells: 0,
    };
    let nodes = input.nodes();
    if nodes.len() > (u32::MAX as usize).saturating_sub(1) {
        return Err(NodeAuthoringSemanticError::NodeDomainTooLarge {
            authored_nodes: nodes.len(),
        }
        .into());
    }
    let authored_nodes = count(nodes.len(), "authored nodes")?;
    let canonical_nodes = authored_nodes
        .checked_add(1)
        .ok_or(overflow("canonical nodes"))?;
    check_limit(
        NodeAuthoringLimit::Nodes,
        canonical_nodes,
        limits.max_nodes(),
    )?;
    let roots = context.run_semantic_unit(|| {
        let Presence::Present(roots) = input.roots() else {
            return Err(NodeAuthoringSemanticError::RootsAbsent);
        };
        check_limit(NodeAuthoringLimit::Depth, 1, limits.max_depth())?;
        Ok(roots)
    })?;
    let source_root_count = u32::try_from(roots.len()).map_err(|_| overflow("source roots"))?;

    let mut name_bytes = 0_u64;
    for (local, node) in nodes.iter().copied().enumerate() {
        let (has_parent, bytes, attachments) = context.run_semantic_unit(|| {
            let has_parent = match node.parent() {
                Presence::Absent => false,
                Presence::Present(parent) => {
                    let parent_local = local_index(parent.node())?;
                    if parent_local >= nodes.len() {
                        return Err(NodeAuthoringSemanticError::ParentOutOfRange {
                            node: local,
                            parent: parent.node().index(),
                            node_count: nodes.len(),
                        });
                    }
                    if parent_local == local {
                        return Err(NodeAuthoringSemanticError::SelfParent { node: local });
                    }
                    true
                }
            };
            let bytes = match node.name() {
                Presence::Absent => 0,
                Presence::Present(name) => count(name.len(), "node name bytes")?,
            };
            let attachments = u64::from(matches!(node.camera(), Presence::Present(_)))
                + u64::from(matches!(node.light(), Presence::Present(_)));
            Ok((has_parent, bytes, attachments))
        })?;
        if has_parent {
            context.add_relations(1)?;
        }
        name_bytes = name_bytes
            .checked_add(bytes)
            .ok_or(overflow("node name bytes"))?;
        context.add_descriptor(node.authored_transform().kind(), attachments)?;
    }
    context.add_relations(u64::from(source_root_count))?;
    let storage = NodeStorageShape::for_shape(canonical_nodes, authored_nodes, name_bytes)
        .map_err(|_| overflow("typed node capacity shape"))?;
    validate_graph(nodes, roots, &mut context)?;
    // validate_graph has already destroyed its payload and then its reservation.
    context
        .control
        .poll()
        .map_err(NodeAuthoringFailure::Control)?;
    Ok(NodeConstruction {
        nodes,
        roots,
        storage,
        reference_count: context.references,
        semantic_cells: context.semantic_cells,
    })
}

fn validate_graph<C: CanonicalAuthoringControl>(
    nodes: &[NodeAuthoringNode<'_>],
    roots: &[NodeLocalId],
    context: &mut MeasureContext<'_, C>,
) -> MeasureResult<(), C> {
    if nodes.is_empty() {
        if let Some(root) = roots.first() {
            return context.run_semantic_unit(|| {
                Err(NodeAuthoringSemanticError::RootOutOfRange {
                    root_index: 0,
                    root: root.index(),
                    node_count: 0,
                })
            });
        }
        return Ok(());
    }
    const RESOURCE: &str = "node graph visit state";
    let capacity_error = |cause| NodeAuthoringSemanticError::ScratchCapacity {
        resource: RESOURCE,
        cause,
    };
    let plan = CapacityPlan::for_type::<VisitState>(0, 0, nodes.len()).map_err(capacity_error)?;
    let envelope = plan.envelope_delta_bytes().map_err(capacity_error)?;
    check_limit(
        NodeAuthoringLimit::ScratchBytes,
        envelope,
        context.limits.max_scratch_bytes(),
    )?;
    let reservation = context
        .control
        .reserve_scratch(envelope)
        .map_err(NodeAuthoringFailure::Control)?;
    context
        .control
        .validate_scratch(&reservation)
        .map_err(NodeAuthoringFailure::Control)?;
    let mut scratch = GraphScratch {
        states: Vec::new(),
        reservation,
    };
    plan.verify_preflight(0, 0).map_err(capacity_error)?;
    scratch
        .states
        .try_reserve_exact(plan.allocator_additional())
        .map_err(|_| NodeAuthoringSemanticError::ScratchAllocation { resource: RESOURCE })?;
    let actual = plan
        .finish(scratch.states.len(), scratch.states.capacity())
        .map_err(capacity_error)?;
    check_limit(
        NodeAuthoringLimit::ScratchBytes,
        actual,
        context.limits.max_scratch_bytes(),
    )?;
    context
        .control
        .resize_scratch(&mut scratch.reservation, actual)
        .map_err(NodeAuthoringFailure::Control)?;
    while scratch.states.len() < nodes.len() {
        context.run_unit(|| scratch.states.push(VisitState::Unseen))?;
    }

    let maximum_depth = context.limits.max_depth();
    for (root_index, &root) in roots.iter().enumerate() {
        context.run_semantic_unit(|| {
            let local = local_index(root)?;
            let state = scratch.states.get_mut(local).ok_or(
                NodeAuthoringSemanticError::RootOutOfRange {
                    root_index,
                    root: root.index(),
                    node_count: nodes.len(),
                },
            )?;
            if !matches!(state, VisitState::Unseen) {
                return Err(NodeAuthoringSemanticError::DuplicateRoot {
                    root: root.index(),
                    duplicate_index: root_index,
                });
            }
            if let Presence::Present(parent) = nodes[local].parent() {
                return Err(NodeAuthoringSemanticError::RootHasParent {
                    root: local,
                    parent: parent.node().index(),
                });
            }
            check_limit(NodeAuthoringLimit::Depth, 2, maximum_depth)?;
            *state = VisitState::Depth(2);
            Ok(())
        })?;
    }
    for (local, node) in nodes.iter().copied().enumerate() {
        context.run_semantic_unit(|| {
            if matches!(node.parent(), Presence::Absent)
                && !matches!(scratch.states.get(local), Some(VisitState::Depth(2)))
            {
                return Err(NodeAuthoringSemanticError::MissingRoot { node: local });
            }
            Ok(())
        })?;
    }

    for start in 0..nodes.len() {
        let resolved =
            context.run_unit(|| matches!(scratch.states.get(start), Some(VisitState::Depth(_))))?;
        if resolved {
            continue;
        }
        let mut cursor = start;
        let mut chain_length = 0_u32;
        let base_depth = loop {
            let step = context.run_semantic_unit(|| {
                let state = scratch
                    .states
                    .get_mut(cursor)
                    .ok_or(overflow("node traversal state"))?;
                match *state {
                    VisitState::Depth(depth) => Ok(ParentStep::Resolved(depth)),
                    VisitState::Visiting => Err(NodeAuthoringSemanticError::Cycle { node: cursor }),
                    VisitState::Unseen => {
                        *state = VisitState::Visiting;
                        chain_length = chain_length.checked_add(1).ok_or(overflow("node depth"))?;
                        let Presence::Present(parent) = nodes[cursor].parent() else {
                            return Err(NodeAuthoringSemanticError::MissingRoot { node: cursor });
                        };
                        Ok(ParentStep::Parent(local_index(parent.node())?))
                    }
                }
            })?;
            match step {
                ParentStep::Resolved(depth) => break depth,
                ParentStep::Parent(parent) => cursor = parent,
            }
        };
        let mut depth = base_depth
            .checked_add(chain_length)
            .ok_or(overflow("node depth"))?;
        check_limit(
            NodeAuthoringLimit::Depth,
            u64::from(depth),
            context.limits.max_depth(),
        )?;
        // Walk the same parent links again, resolving from the starting leaf upward.
        // Every newly visited node is assigned once; no path stack or repeated tail scan exists.
        cursor = start;
        while chain_length != 0 {
            cursor = context.run_semantic_unit(|| {
                let state = scratch
                    .states
                    .get_mut(cursor)
                    .ok_or(overflow("node traversal state"))?;
                if !matches!(state, VisitState::Visiting) {
                    return Err(overflow("node traversal state"));
                }
                *state = VisitState::Depth(depth);
                let Presence::Present(parent) = nodes[cursor].parent() else {
                    return Err(NodeAuthoringSemanticError::MissingRoot { node: cursor });
                };
                depth = depth.checked_sub(1).ok_or(overflow("node depth"))?;
                chain_length -= 1;
                local_index(parent.node())
            })?;
        }
    }
    Ok(())
}

fn count(value: usize, dimension: &'static str) -> Result<u64, NodeAuthoringSemanticError> {
    u64::try_from(value).map_err(|_| overflow(dimension))
}

fn local_index(local: NodeLocalId) -> Result<usize, NodeAuthoringSemanticError> {
    usize::try_from(local.index()).map_err(|_| overflow("local node index"))
}

fn overflow(dimension: &'static str) -> NodeAuthoringSemanticError {
    NodeAuthoringSemanticError::AccountingOverflow { dimension }
}

fn check_limit(
    limit: NodeAuthoringLimit,
    actual: u64,
    maximum: u64,
) -> Result<(), NodeAuthoringSemanticError> {
    if actual > maximum {
        Err(NodeAuthoringSemanticError::LimitExceeded {
            limit,
            actual,
            maximum,
        })
    } else {
        Ok(())
    }
}
