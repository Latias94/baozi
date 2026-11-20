use super::*;
use baozi_operation::{CancellationSignal, ControlCause};
use std::sync::atomic::{AtomicUsize, Ordering};

struct CancelOnPoll {
    calls: Arc<AtomicUsize>,
    cancel_at: Arc<AtomicUsize>,
}

impl CancellationSignal for CancelOnPoll {
    fn is_cancelled(&self) -> bool {
        let call = self.calls.fetch_add(1, Ordering::AcqRel) + 1;
        call >= self.cancel_at.load(Ordering::Acquire)
    }
}

#[test]
fn primary_binding_records_length_without_scanning_payload() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let path = AssetPath::new("primary.bin").unwrap();
        let bytes = vec![23; 2 * (16 * 1024) + 17];
        let mut graph = ResourceGraph::new(&limits);

        let before = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        graph.bind_primary(exec, &path, bytes.len()).unwrap();
        let before_sealing = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        // Binding records the actual byte length without inspecting the immutable payload.
        assert_eq!(before_sealing.attempted() - before.attempted(), 0);
        assert_eq!(before_sealing.consumed() - before.consumed(), 0);
        assert_eq!(graph.adjacency.capacity(), 0);
        assert_eq!(graph.dependencies.capacity_bytes(), 0);
        let live = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        exec.tighten_dimension_policy(
            ImportDimension::ScratchBytes,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, live),
        )
        .unwrap();
        graph.seal(exec).unwrap();
        let pending = graph.take_resources().unwrap();
        assert!(matches!(
            graph.seal(exec),
            Err(ResourceGraphError::AlreadySealed)
        ));
        assert!(matches!(
            graph.take_resources(),
            Err(ResourceGraphError::IncompleteRelation)
        ));
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            live
        );
        let observations = pending.into_resources(path);
        assert_eq!(observations.acquired().len(), 1);
        assert_eq!(observations.primary().byte_length(), bytes.len() as u64);
        assert_eq!(observations.requests().len(), 0);
    });
}

#[test]
fn cancelled_primary_binding_does_not_publish_a_partial_node() {
    let limits = ResourceLimits::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
    let control = ImportOperationControl::default().with_cancellation(CancelOnPoll {
        calls: Arc::clone(&calls),
        cancel_at: Arc::clone(&cancel_at),
    });
    with_store_body(limits.clone(), control, |exec| {
        let path = AssetPath::new("primary.bin").unwrap();
        let bytes = vec![29; 2 * (16 * 1024) + 17];
        let mut graph = ResourceGraph::new(&limits);
        let live = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        let before = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        let polls_before = calls.load(Ordering::Acquire);
        cancel_at.store(polls_before + 2, Ordering::Release);

        assert!(matches!(
            graph.bind_primary(exec, &path, bytes.len()),
            Err(ResourceGraphError::Scope(ScopeAbortCause::Control(
                ControlCause::Cancelled { .. }
            )))
        ));
        assert_eq!(graph.dependencies.capacity_bytes(), 0);
        assert!(matches!(
            graph.source_for_primary(),
            Err(ResourceGraphError::MissingPrimary)
        ));
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            live
        );
        let work = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        assert_eq!(work.attempted() - before.attempted(), 0);
        assert_eq!(work.consumed() - before.consumed(), 0);
        assert_eq!(calls.load(Ordering::Acquire) - polls_before, 2);
        let nodes = exec
            .dimension_state(ImportDimension::ResourceGraphNodes)
            .unwrap();
        assert_eq!(nodes.attempted(), 1);
        assert_eq!(nodes.consumed(), 0);
    });
}

#[test]
fn cancellation_before_first_dependency_publication_keeps_node_relation_and_cache_unbound() {
    fn complete(cancel_after: Option<usize>) -> usize {
        let limits = ResourceLimits::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
        let control = ImportOperationControl::default().with_cancellation(CancelOnPoll {
            calls: Arc::clone(&calls),
            cancel_at: Arc::clone(&cancel_at),
        });
        let mut completion_polls = 0;
        with_store_body(limits.clone(), control, |exec| {
            let authority = AuthorityDomain::new();
            let path = AssetPath::new("primary.bin").unwrap();
            let primary_binding = Some((&authority, &path));
            let identity = dependency_identity(&authority, "dependency.bin");
            let role = DependencyRoleId::new("test.resource").unwrap();
            let bytes = vec![41; 32 * 1024 + 17];
            let mut graph = ResourceGraph::new(&limits);
            graph.bind_primary(exec, &path, 0).unwrap();
            let primary = graph.source_for_primary().unwrap();
            let (cache_index, snapshot) = cache_snapshot(&mut graph, exec, &identity, &bytes);
            let mut pending = graph
                .begin_relation(
                    exec,
                    primary,
                    &role,
                    DependencyRequirement::Required,
                    "dependency.bin",
                )
                .unwrap();
            graph
                .prepare_target(exec, &mut pending, &identity, primary_binding)
                .unwrap();
            assert!(matches!(pending.target, Some(TargetAdmission::New { .. })));
            let before = calls.load(Ordering::Acquire);
            if let Some(offset) = cancel_after {
                cancel_at.store(before + offset, Ordering::Release);
            }
            let result = graph.complete_available(
                exec,
                pending,
                cache_index,
                snapshot.bytes(),
                AvailableResourceIdentity::new(&identity, identity.path(), None),
                primary_binding,
            );
            completion_polls = calls.load(Ordering::Acquire) - before;
            if cancel_after.is_some() {
                assert!(matches!(
                    result,
                    Err(ResourceGraphError::Scope(ScopeAbortCause::Control(
                        ControlCause::Cancelled { .. }
                    )))
                ));
                assert!(graph.dependencies.is_empty());
                assert_eq!(graph.relation_count, 0);
                assert!(graph.source_for_cache(cache_index).is_err());
            } else {
                result.unwrap();
                assert_eq!(graph.dependencies.len(), 1);
                assert_eq!(graph.relation_count, 1);
                assert!(graph.source_for_cache(cache_index).is_ok());
            }
            assert_eq!(graph.adjacency.len(), 1 + graph.dependencies.len());
            assert_eq!(snapshot.bytes(), bytes);
        });
        completion_polls
    }

    let polls = complete(None);
    assert!(polls > 0);
    // Include the final pre-publication poll without fixing incidental earlier poll counts.
    for offset in 1..=polls {
        complete(Some(offset));
    }
}

#[test]
fn repeated_available_references_reuse_one_immutable_snapshot() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let authority = AuthorityDomain::new();
        let path = AssetPath::new("primary.bin").unwrap();
        let primary_binding = Some((&authority, &path));
        let identity = dependency_identity(&authority, "shared.bin");
        let role = DependencyRoleId::new("test.resource").unwrap();
        let bytes = vec![31; 2 * (16 * 1024) + 17];
        let mut graph = ResourceGraph::new(&limits);
        graph.bind_primary(exec, &path, b"primary".len()).unwrap();
        let primary = graph.source_for_primary().unwrap();
        let (cache_index, snapshot) = cache_snapshot(&mut graph, exec, &identity, &bytes);
        let before_reuse = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        // Metadata operations fit well below the immutable encoded payload size.
        let reuse_budget = (16 * 1024) as u64 - 1;
        exec.tighten_dimension_policy(
            ImportDimension::WorkUnits,
            DimensionPolicy::counter(
                before_reuse.attempted() + reuse_budget,
                before_reuse.consumed() + reuse_budget,
            ),
        )
        .unwrap();

        let node = add_available(
            &mut graph,
            exec,
            primary_binding,
            primary,
            &role,
            &identity,
            &bytes,
        );
        for _ in 1..128 {
            let Some(ResourceAcquisitionState::Available {
                cache_index: reused_index,
                bytes: reused,
                ..
            }) = graph.acquisition_state(exec, &identity).unwrap()
            else {
                panic!("an available acquisition must remain cached");
            };
            assert_eq!(reused_index, cache_index);
            assert!(Arc::ptr_eq(&snapshot, &reused));
            assert_eq!(
                add_available(
                    &mut graph,
                    exec,
                    primary_binding,
                    primary,
                    &role,
                    &identity,
                    reused.bytes()
                ),
                node
            );
        }

        graph.seal(exec).unwrap();
        let observations = graph.take_resources().unwrap().into_resources(path);
        assert_eq!(observations.acquired().len(), 2);
        assert_eq!(
            observations
                .requests()
                .filter(|request| matches!(
                    request.outcome(),
                    ResourceRequestOutcome::Available { .. }
                ))
                .count(),
            128
        );
        assert_eq!(observations.requests().len(), 128);
        let work = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        let attempted = work.attempted() - before_reuse.attempted();
        let consumed = work.consumed() - before_reuse.consumed();
        assert!(attempted <= reuse_budget);
        assert_eq!(consumed, attempted);
    });
}

#[test]
fn borrowed_primary_keeps_a_same_label_backend_target_separate() {
    let limits = ResourceLimits {
        max_resource_graph_nodes: 2,
        ..ResourceLimits::default()
    };
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let path = AssetPath::new("primary.bin").unwrap();
        let authority = AuthorityDomain::new();
        let identity = dependency_identity(&authority, path.as_str());
        let role = DependencyRoleId::new("test.resource").unwrap();
        let mut graph = ResourceGraph::new(&limits);
        graph.bind_primary(exec, &path, b"primary".len()).unwrap();
        let primary = graph.source_for_primary().unwrap();
        assert_eq!(primary, 0);
        assert_eq!(graph.find_node(exec, &identity, None).unwrap(), None);

        let target = add_available(
            &mut graph, exec, None, primary, &role, &identity, b"backend",
        );
        assert_eq!(target, 1);
        assert_eq!(
            graph.find_node(exec, &identity, None).unwrap(),
            Some(target)
        );
        assert_eq!(
            add_available(
                &mut graph, exec, None, primary, &role, &identity, b"backend",
            ),
            target
        );
        let other_authority = AuthorityDomain::new();
        let other_identity = dependency_identity(&other_authority, path.as_str());
        assert_eq!(graph.find_node(exec, &other_identity, None).unwrap(), None);
        let nodes = exec
            .dimension_state(ImportDimension::ResourceGraphNodes)
            .unwrap();
        assert_eq!(nodes.attempted(), 2);
        assert_eq!(nodes.consumed(), 2);
        let relations = exec
            .dimension_state(ImportDimension::ResourceGraphRelations)
            .unwrap();
        assert_eq!(relations.attempted(), 2);
        assert_eq!(relations.consumed(), 2);
        assert_eq!(graph.adjacency[primary].depth, 0);
        assert_eq!(graph.adjacency[target].depth, 1);

        graph.seal(exec).unwrap();
        let observations = graph.take_resources().unwrap().into_resources(path);
        let mut acquired = observations.acquired();
        assert_eq!(acquired.len(), 2);
        assert!(std::ptr::eq(
            acquired.next().unwrap(),
            observations.primary()
        ));
        let dependency = acquired.clone().next().unwrap();
        assert!(std::ptr::eq(acquired.next_back().unwrap(), dependency));
        assert_eq!(acquired.len(), 0);
        assert!(acquired.next().is_none());
        assert!(acquired.next_back().is_none());
        assert_eq!(observations.primary().kind(), ResourceKind::Primary);
        assert_eq!(dependency.kind(), ResourceKind::Dependency);
        assert_eq!(observations.requests().len(), 2);
        for resource in observations.acquired() {
            assert_eq!(resource.identity().value(), identity.path());
            assert_eq!(resource.byte_length(), b"primary".len() as u64);
        }
        for request in observations.requests() {
            assert!(std::ptr::eq(request.origin(), observations.primary()));
            assert!(std::ptr::eq(request.target().unwrap(), dependency));
            assert!(matches!(
                request.outcome(),
                ResourceRequestOutcome::Available { target } if std::ptr::eq(target, dependency)
            ));
        }
    });
}

#[test]
fn shared_snapshot_keeps_distinct_authority_qualified_cache_entries() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let authority = AuthorityDomain::new();
        let path = AssetPath::new("primary.bin").unwrap();
        let primary_binding = Some((&authority, &path));
        let identity = dependency_identity(&authority, "first.bin");
        let alias = dependency_identity(&authority, "alias.bin");
        let role = DependencyRoleId::new("test.resource").unwrap();
        let bytes = vec![37; (16 * 1024) + 17];
        let mut graph = ResourceGraph::new(&limits);
        graph.bind_primary(exec, &path, b"".len()).unwrap();
        let primary = graph.source_for_primary().unwrap();
        let (_, snapshot) = cache_snapshot(&mut graph, exec, &identity, &bytes);
        let before_reuse = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        // Metadata operations fit well below the immutable encoded payload size.
        let reuse_budget = (16 * 1024) as u64 - 1;
        exec.tighten_dimension_policy(
            ImportDimension::WorkUnits,
            DimensionPolicy::counter(
                before_reuse.attempted() + reuse_budget,
                before_reuse.consumed() + reuse_budget,
            ),
        )
        .unwrap();
        // Distinct cache identities may refer to the same immutable payload owner.
        let first = add_available(
            &mut graph,
            exec,
            primary_binding,
            primary,
            &role,
            &identity,
            &bytes,
        );
        graph.reserve_acquisition_capacity(exec).unwrap();
        let identity_reservation =
            reserve_graph_storage(exec, alias.path().as_str().len() as u64).unwrap();
        assert!(
            graph
                .begin_acquisition(exec, alias.try_clone().unwrap(), identity_reservation,)
                .unwrap()
        );
        graph
            .complete_acquisition(exec, &alias, Arc::clone(&snapshot), None)
            .unwrap();
        let second = add_available(
            &mut graph,
            exec,
            primary_binding,
            primary,
            &role,
            &alias,
            &bytes,
        );

        assert_ne!(first, second);
        assert_eq!(
            graph.node_byte_length(first),
            graph.node_byte_length(second)
        );
        let work = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        let attempted = work.attempted() - before_reuse.attempted();
        let consumed = work.consumed() - before_reuse.consumed();
        assert!(attempted <= reuse_budget);
        assert_eq!(consumed, attempted);
    });
}

#[test]
fn available_reference_rejects_cache_snapshot_and_existing_target_mismatches() {
    for mismatch in [
        "index",
        "owner",
        "slice",
        "target",
        "length",
        "primary",
        "borrowed-primary",
    ] {
        let limits = ResourceLimits::default();
        with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
            let authority = AuthorityDomain::new();
            let path = AssetPath::new("primary.bin").unwrap();
            let primary_binding = (mismatch != "borrowed-primary").then_some((&authority, &path));
            let identity = dependency_identity(
                &authority,
                if mismatch == "borrowed-primary" {
                    path.as_str()
                } else {
                    "dependency.bin"
                },
            );
            let other_identity = dependency_identity(&authority, "other.bin");
            let role = DependencyRoleId::new("test.resource").unwrap();
            let mut graph = ResourceGraph::new(&limits);
            graph.bind_primary(exec, &path, b"same".len()).unwrap();
            let primary = graph.source_for_primary().unwrap();
            let (cache_index, snapshot) = cache_snapshot(&mut graph, exec, &identity, b"same");
            let (other_index, other_snapshot) =
                cache_snapshot(&mut graph, exec, &other_identity, b"same");
            let existing = if matches!(mismatch, "target" | "length") {
                let target = add_available(
                    &mut graph,
                    exec,
                    primary_binding,
                    primary,
                    &role,
                    &identity,
                    b"same",
                );
                let other = add_available(
                    &mut graph,
                    exec,
                    primary_binding,
                    primary,
                    &role,
                    &other_identity,
                    b"same",
                );
                Some((target, other))
            } else {
                None
            };
            let mut pending = graph
                .begin_relation(
                    exec,
                    primary,
                    &role,
                    DependencyRequirement::Required,
                    identity.path().as_str(),
                )
                .unwrap();
            graph
                .prepare_target(exec, &mut pending, &identity, primary_binding)
                .unwrap();
            match mismatch {
                "target" => {
                    let Some(TargetAdmission::Existing { index, .. }) = &mut pending.target else {
                        panic!("the cached dependency must bind an existing target");
                    };
                    *index = existing.unwrap().1;
                }
                "length" => {
                    graph.dependencies[existing.unwrap().0 - 1].byte_length += 1;
                }
                "primary" | "borrowed-primary" => {
                    pending.target = Some(TargetAdmission::Existing {
                        index: primary,
                        depth_updates: AccountedVec::new(),
                    });
                }
                _ => {}
            }
            let (index, bytes) = match mismatch {
                "index" => (other_index, snapshot.bytes()),
                "owner" => (cache_index, other_snapshot.bytes()),
                "slice" => (cache_index, &snapshot.bytes()[..3]),
                "target" | "length" | "primary" | "borrowed-primary" => {
                    (cache_index, snapshot.bytes())
                }
                _ => unreachable!(),
            };

            let dependency_count = graph.dependencies.len();
            let relation_count = graph.relation_count;
            let cache_binding = graph.source_for_cache(cache_index).ok();
            let before = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
            assert!(
                matches!(
                    graph.complete_available(
                        exec,
                        pending,
                        index,
                        bytes,
                        AvailableResourceIdentity::new(&identity, identity.path(), None),
                        primary_binding,
                    ),
                    Err(ResourceGraphError::IdentityMismatch)
                ),
                "{mismatch}"
            );
            assert_eq!(graph.dependencies.len(), dependency_count);
            assert_eq!(graph.relation_count, relation_count);
            assert_eq!(graph.source_for_cache(cache_index).ok(), cache_binding);
            let work = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
            assert_eq!(work.attempted() - before.attempted(), 0);
            assert_eq!(work.consumed() - before.consumed(), 0);
        });
    }
}

#[test]
fn cached_snapshot_reuse_preserves_content_and_cycle_guards() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let authority = AuthorityDomain::new();
        let path = AssetPath::new("primary.bin").unwrap();
        let primary_binding = Some((&authority, &path));
        let primary_identity =
            DependencyIdentity::new(authority.clone(), path.try_clone().unwrap());
        let identity = dependency_identity(&authority, "dependency.bin");
        let role = DependencyRoleId::new("test.resource").unwrap();
        let bytes = vec![47; (16 * 1024) + 17];
        let mut graph = ResourceGraph::new(&limits);
        graph.bind_primary(exec, &path, b"".len()).unwrap();
        let primary = graph.source_for_primary().unwrap();
        let dependency = add_available(
            &mut graph,
            exec,
            primary_binding,
            primary,
            &role,
            &identity,
            &bytes,
        );
        let mut cycle = graph
            .begin_relation(
                exec,
                dependency,
                &role,
                DependencyRequirement::Required,
                path.as_str(),
            )
            .unwrap();
        assert!(matches!(
            graph.prepare_target(exec, &mut cycle, &primary_identity, primary_binding),
            Err(ResourceGraphError::Cycle)
        ));

        let mut pending = graph
            .begin_relation(
                exec,
                primary,
                &role,
                DependencyRequirement::Required,
                "dependency.bin",
            )
            .unwrap();
        graph
            .prepare_target(exec, &mut pending, &identity, primary_binding)
            .unwrap();
        let (cache_index, snapshot) = cache_snapshot(&mut graph, exec, &identity, &bytes);
        let before = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        // Completing the cached relationship needs only bounded metadata work.
        let reuse_budget = (16 * 1024) as u64 - 1;
        exec.tighten_dimension_policy(
            ImportDimension::WorkUnits,
            DimensionPolicy::counter(
                before.attempted() + reuse_budget,
                before.consumed() + reuse_budget,
            ),
        )
        .unwrap();
        graph
            .complete_available(
                exec,
                pending,
                cache_index,
                snapshot.bytes(),
                AvailableResourceIdentity::new(&identity, identity.path(), None),
                primary_binding,
            )
            .unwrap();
        assert_eq!(graph.dependencies.len(), 1);
        assert_eq!(graph.node_byte_length(dependency), Some(bytes.len() as u64));
        let work = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        let attempted = work.attempted() - before.attempted();
        let consumed = work.consumed() - before.consumed();
        assert!(attempted <= reuse_budget);
        assert_eq!(consumed, attempted);
    });
}
