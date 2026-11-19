use super::*;
use baozi_io::{AssetOpenError, AssetOpenErrorKind, AssetOpenStage};

fn graph_work(exec: &ImportRootExecution<'_, '_>) -> u64 {
    let state = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
    assert_eq!(state.attempted(), state.consumed());
    state.consumed()
}

#[test]
fn graph_lookup_uses_the_detector_and_parser_work_allowance() {
    for (maximum, asset_primary) in [(5, true), (4, true), (5, false), (4, false)] {
        let limits = ResourceLimits {
            max_work_units: maximum,
            ..ResourceLimits::default()
        };
        with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
            let authority = AuthorityDomain::new();
            let path = AssetPath::new("main.asset").unwrap();
            let identity = dependency_identity(&authority, path.as_str());
            let mut graph = ResourceGraph::new(&limits);
            graph.bind_primary(exec, &path, 0).unwrap();
            let terminal = std::cell::RefCell::new(None);
            crate::DetectionScope::new(exec, &terminal)
                .with_work(2, || Ok(()))
                .unwrap();
            exec.charge_attempted(ImportDimension::WorkUnits, 2)
                .unwrap();
            let primary_binding = asset_primary.then_some((&authority, &path));
            let result = graph.find_node(exec, &identity, primary_binding);
            if maximum == 5 {
                assert_eq!(result.unwrap(), asset_primary.then_some(0));
            } else {
                assert!(matches!(
                    result,
                    Err(ResourceGraphError::Scope(ScopeAbortCause::Ledger(
                        baozi_operation::LedgerCause::LimitExceeded {
                            class: baozi_operation::CounterClass::Attempted,
                            dimension: ImportDimension::WorkUnits,
                            value: 5,
                            limit: 4,
                        }
                    )))
                ));
            }
            let work = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
            assert_eq!(work.attempted(), 5);
            assert_eq!(work.consumed(), if maximum == 5 { 3 } else { 2 });
            assert_eq!((graph.acquired.len(), graph.relation_count), (1, 0));
        });
    }
}

#[test]
fn unique_resources_and_repeated_leaf_references_use_bounded_graph_work() {
    for leaf_count in [64_usize, 256, 1_024] {
        let limits = ResourceLimits {
            // Let regressions reach the finite per-phase assertions below instead of ending at
            // a shared session limit before their work can be compared.
            max_work_units: 16_000_000,
            ..ResourceLimits::default()
        };
        let mut measurements = None;
        with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
            let authority = AuthorityDomain::new();
            let primary_path = AssetPath::new("main.bin").unwrap();
            let primary_binding = Some((&authority, &primary_path));
            let role = DependencyRoleId::new("test.resource").unwrap();
            let mut graph = ResourceGraph::new(&limits);
            graph
                .bind_primary(exec, &primary_path, b"primary".len())
                .unwrap();
            let primary = graph.source_for_primary().unwrap();
            let count = u64::try_from(leaf_count).unwrap();
            let identities: Vec<_> = (0..leaf_count)
                .map(|index| dependency_identity(&authority, &format!("r{index:04}.bin")))
                .collect();

            // Warm acquisition storage independently of logical graph insertion. This phase includes
            // index initialization, record moves/rebuilds, miss/insertion/transition probes, and no
            // graph nodes or relations. All paths have nine bytes and all snapshots have one byte.
            let before_warm = graph_work(exec);
            for (index, identity) in identities.iter().enumerate() {
                let before = graph_work(exec);
                let (cache_index, snapshot) = cache_snapshot(&mut graph, exec, identity, b"x");
                assert_eq!(cache_index, index);
                assert_eq!(snapshot.bytes(), b"x");
                if index == 0 {
                    // The empty cache initializes eight slots and performs one insertion probe and
                    // one resolving-to-available probe. The initial empty lookup examines no slot.
                    assert_eq!(graph_work(exec) - before, 8 + 1 + 1);
                }
            }
            let warm_work = graph_work(exec) - before_warm;
            assert_eq!(graph.acquired.len(), 1);
            assert_eq!(graph.relation_count, 0);
            assert!(warm_work >= 8 + 2 * count);
            // Independent finite budgets for a half-full randomized index. Geometric growth needs
            // at most 4N initialized slots, N moved records, and N scanned rebuild records. Three
            // ordinary probe operations per identity and at most N rebuilt keys each get 16 probes
            // on average. This is a regression envelope, not a worst-case hashing guarantee.
            let maintenance_budget = (4 + 1 + 1) * count;
            let probe_budget = (3 + 1) * 16 * count;
            assert!(
                warm_work <= maintenance_budget + probe_budget,
                "cache warm-up at N={count}: {warm_work}"
            );

            // Sample only individual acquisition lookups against the now immutable cache. Bound the
            // actual probe costs independently before using them to predict graph operations. A
            // graph-wide prefix walk cannot hide by making this measurement grow with N.
            let mut probes = Vec::with_capacity(leaf_count);
            for (index, identity) in identities.iter().enumerate() {
                let before = graph_work(exec);
                let Some(ResourceAcquisitionState::Available { cache_index, .. }) =
                    graph.acquisition_state(exec, identity).unwrap()
                else {
                    panic!("warm-up must retain an available acquisition");
                };
                assert_eq!(cache_index, index);
                let actual = graph_work(exec) - before;
                assert!((1..=64).contains(&actual), "lookup probes: {actual}");
                probes.push(actual);
            }
            let total_probes: u64 = probes.iter().sum();
            assert!(
                total_probes <= 16 * count,
                "acquisition lookup probes at N={count}: {total_probes}"
            );

            let before_find = graph_work(exec);
            for identity in &identities {
                assert_eq!(
                    graph.find_node(exec, identity, primary_binding).unwrap(),
                    None
                );
            }
            assert_eq!(
                graph_work(exec) - before_find,
                count + total_probes,
                "unbound graph lookup performs one primary comparison plus acquisition probes"
            );

            let before_unique = graph_work(exec);
            for identity in &identities {
                add_available(
                    &mut graph,
                    exec,
                    primary_binding,
                    primary,
                    &role,
                    identity,
                    b"x",
                );
            }
            let unique_work = graph_work(exec) - before_unique;
            // A nine-byte reference, one relation action, one primary comparison, and one cache
            // binding make 12 fixed actions. Target lookup and acquisition reuse each probe once.
            assert_eq!(unique_work, 12 * count + 2 * total_probes);
            let nodes = exec
                .dimension_state(ImportDimension::ResourceGraphNodes)
                .unwrap();
            let relations = exec
                .dimension_state(ImportDimension::ResourceGraphRelations)
                .unwrap();
            assert_eq!(nodes.attempted(), count + 1);
            assert_eq!(nodes.consumed(), count + 1);
            assert_eq!(relations.attempted(), count);
            assert_eq!(relations.consumed(), count);

            let last = identities.last().unwrap();
            let last_probes = *probes.last().unwrap();
            let before_lookup = graph_work(exec);
            let last_node = graph
                .find_node(exec, last, primary_binding)
                .unwrap()
                .unwrap();
            let lookup_work = graph_work(exec) - before_lookup;
            assert_eq!(lookup_work, 1 + last_probes);
            let before_reuse = graph_work(exec);
            for _ in 0..leaf_count {
                assert_eq!(
                    add_available(
                        &mut graph,
                        exec,
                        primary_binding,
                        primary,
                        &role,
                        last,
                        b"x"
                    ),
                    last_node,
                );
            }
            let reuse_work = graph_work(exec) - before_reuse;
            // The existing-target depth action replaces new binding initialization. Acquisition
            // reuse is a separate probe pass even when its shared snapshot digest is already cached.
            assert_eq!(
                reuse_work,
                12 * count + 2 * count * last_probes,
                "reuse must perform only fixed actions and both bounded probe passes at N={count}"
            );
            let nodes = exec
                .dimension_state(ImportDimension::ResourceGraphNodes)
                .unwrap();
            let relations = exec
                .dimension_state(ImportDimension::ResourceGraphRelations)
                .unwrap();
            assert_eq!(nodes.attempted(), count + 1);
            assert_eq!(nodes.consumed(), count + 1);
            assert_eq!(relations.attempted(), 2 * count);
            assert_eq!(relations.consumed(), 2 * count);
            assert_eq!(graph.acquired.len(), leaf_count + 1);
            assert_eq!(graph.relations.len(), 2 * leaf_count);
            assert_eq!(graph.adjacency.iter().map(|node| node.depth).max(), Some(1));

            graph.seal(exec).unwrap();
            let observations = graph.take_resources().unwrap();
            assert_eq!(observations.acquired().len(), leaf_count + 1);
            assert_eq!(observations.requests().len(), 2 * leaf_count);
            assert_eq!(observations.primary().identity().value(), &primary_path);
            let repeated = observations.requests().filter(|request| matches!(request.reference(), ResourceReference::Normalized(reference) if reference.value() == last.path())).count();
            assert_eq!(repeated, leaf_count + 1);
            for request in observations.requests() {
                assert!(std::ptr::eq(request.origin(), observations.primary()));
                let ResourceRequestOutcome::Available { target } = request.outcome() else {
                    panic!("available request")
                };
                assert!(
                    observations
                        .acquired()
                        .iter()
                        .any(|row| std::ptr::eq(row, target))
                );
                assert!(std::ptr::eq(request.target().unwrap(), target));
            }
            drop(graph);
            drop(observations);
            measurements = Some((
                warm_work,
                total_probes,
                unique_work,
                reuse_work,
                lookup_work,
            ));
        });
        let (warm_work, total_probes, unique_work, reuse_work, lookup_work) =
            measurements.expect("the graph body must record its measured work");
        eprintln!(
            "resource_graph_growth leaves={leaf_count} cache_warm_work={warm_work} \
             acquisition_probes={total_probes} unique_work={unique_work} \
             reuse_work={reuse_work} last_lookup_work={lookup_work}",
        );
    }
}

#[test]
fn indexed_node_lookup_requires_an_available_bound_exact_identity() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let authority = AuthorityDomain::new();
        let other_authority = AuthorityDomain::new();
        let primary_path = AssetPath::new("main.bin").unwrap();
        let primary_binding = Some((&authority, &primary_path));
        let role = DependencyRoleId::new("test.resource").unwrap();
        let mut graph = ResourceGraph::new(&limits);
        graph
            .bind_primary(exec, &primary_path, b"primary".len())
            .unwrap();
        let primary = graph.source_for_primary().unwrap();
        let primary_identity = dependency_identity(&authority, primary_path.as_str());
        assert_eq!(
            graph
                .find_node(exec, &primary_identity, primary_binding)
                .unwrap(),
            Some(primary)
        );
        let other_primary = dependency_identity(&other_authority, primary_path.as_str());
        assert_eq!(
            graph
                .find_node(exec, &other_primary, primary_binding)
                .unwrap(),
            None
        );
        let other_node = add_available(
            &mut graph,
            exec,
            primary_binding,
            primary,
            &role,
            &other_primary,
            b"x",
        );
        assert_ne!(other_node, primary);
        assert_eq!(
            graph
                .find_node(exec, &other_primary, primary_binding)
                .unwrap(),
            Some(other_node)
        );

        let identity = dependency_identity(&authority, "leaf.bin");
        let (_, snapshot) = cache_snapshot(&mut graph, exec, &identity, b"x");
        assert_eq!(
            graph.find_node(exec, &identity, primary_binding).unwrap(),
            None
        );
        let node = add_available(
            &mut graph,
            exec,
            primary_binding,
            primary,
            &role,
            &identity,
            b"x",
        );
        assert_eq!(
            graph.find_node(exec, &identity, primary_binding).unwrap(),
            Some(node)
        );
        let foreign_identity = dependency_identity(&other_authority, identity.path().as_str());
        assert_eq!(
            graph
                .find_node(exec, &foreign_identity, primary_binding)
                .unwrap(),
            None
        );

        let resolving = dependency_identity(&authority, "resolving.bin");
        graph.reserve_acquisition_capacity(exec).unwrap();
        let identity_reservation =
            reserve_graph_storage(exec, resolving.path().as_str().len() as u64).unwrap();
        assert!(
            graph
                .begin_acquisition(exec, resolving.try_clone().unwrap(), identity_reservation,)
                .unwrap()
        );
        assert_eq!(
            graph.find_node(exec, &resolving, primary_binding).unwrap(),
            None
        );
        assert!(matches!(
            graph.acquisition_state(exec, &resolving).unwrap(),
            Some(ResourceAcquisitionState::Resolving)
        ));
        graph
            .complete_failed_acquisition(
                exec,
                &resolving,
                ScopeAbortCause::AssetOpen(AssetOpenError::new(
                    AssetOpenStage::Open,
                    AssetOpenErrorKind::NotFound,
                )),
                None,
            )
            .unwrap();
        assert_eq!(
            graph.find_node(exec, &resolving, primary_binding).unwrap(),
            None
        );
        assert!(matches!(
            graph.acquisition_state(exec, &resolving).unwrap(),
            Some(ResourceAcquisitionState::Failed { .. })
        ));
        drop(snapshot);
        drop(graph);
    });
}

#[test]
fn abandoned_cache_slot_reuse_binds_only_the_new_available_identity() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let authority = AuthorityDomain::new();
        let primary_path = AssetPath::new("main.bin").unwrap();
        let primary_binding = Some((&authority, &primary_path));
        let role = DependencyRoleId::new("test.resource").unwrap();
        let mut graph = ResourceGraph::new(&limits);
        graph
            .bind_primary(exec, &primary_path, b"primary".len())
            .unwrap();
        let primary = graph.source_for_primary().unwrap();
        let anchor = dependency_identity(&authority, "anchor.bin");
        let (anchor_cache, snapshot) = cache_snapshot(&mut graph, exec, &anchor, b"x");
        let anchor_node = add_available(
            &mut graph,
            exec,
            primary_binding,
            primary,
            &role,
            &anchor,
            b"x",
        );
        let abandoned = dependency_identity(&authority, "abandoned.bin");
        graph.reserve_acquisition_capacity(exec).unwrap();
        let identity_reservation =
            reserve_graph_storage(exec, abandoned.path().as_str().len() as u64).unwrap();
        assert!(
            graph
                .begin_acquisition(exec, abandoned.try_clone().unwrap(), identity_reservation,)
                .unwrap()
        );
        let abandoned_slot = graph
            .cache
            .controlled_record_index(exec, &abandoned)
            .unwrap()
            .unwrap();
        assert_ne!(abandoned_slot, anchor_cache);
        assert_eq!(
            graph.find_node(exec, &abandoned, primary_binding).unwrap(),
            None
        );
        graph.abandon_acquisition(exec, &abandoned).unwrap();
        assert!(graph.acquisition_state(exec, &abandoned).unwrap().is_none());
        assert_eq!(
            graph.find_node(exec, &abandoned, primary_binding).unwrap(),
            None
        );
        assert!(graph.source_for_cache(abandoned_slot).is_err());

        let replacement = dependency_identity(&authority, "replacement.bin");
        graph.reserve_acquisition_capacity(exec).unwrap();
        let identity_reservation =
            reserve_graph_storage(exec, replacement.path().as_str().len() as u64).unwrap();
        assert!(
            graph
                .begin_acquisition(exec, replacement.try_clone().unwrap(), identity_reservation,)
                .unwrap()
        );
        let replacement_slot = graph
            .complete_acquisition(exec, &replacement, Arc::clone(&snapshot), None)
            .unwrap();
        assert_eq!(replacement_slot, abandoned_slot);
        assert_eq!(graph.origin_identity(replacement_slot), Some(&replacement));
        assert_eq!(
            graph
                .find_node(exec, &replacement, primary_binding)
                .unwrap(),
            None
        );
        assert!(graph.source_for_cache(replacement_slot).is_err());
        let replacement_node = add_available(
            &mut graph,
            exec,
            primary_binding,
            primary,
            &role,
            &replacement,
            b"x",
        );
        assert_ne!(replacement_node, anchor_node);
        assert_eq!(
            graph.source_for_cache(replacement_slot).unwrap(),
            replacement_node
        );
        assert_eq!(
            graph
                .find_node(exec, &replacement, primary_binding)
                .unwrap(),
            Some(replacement_node)
        );
        assert_eq!(
            graph.find_node(exec, &abandoned, primary_binding).unwrap(),
            None
        );
        assert!(graph.acquisition_state(exec, &abandoned).unwrap().is_none());
        assert_eq!(graph.source_for_cache(anchor_cache).unwrap(), anchor_node);
        assert_eq!(
            graph.find_node(exec, &anchor, primary_binding).unwrap(),
            Some(anchor_node)
        );
        graph.seal(exec).unwrap();
        let observations = graph.take_resources().unwrap();
        assert_eq!(observations.acquired().len(), 3);
        assert_eq!(
            observations
                .requests()
                .filter(|request| matches!(
                    request.outcome(),
                    ResourceRequestOutcome::Available { .. }
                ))
                .count(),
            2
        );
        assert!(
            observations
                .acquired()
                .iter()
                .all(|class| class.identity().value() != abandoned.path())
        );
        drop(observations);
        drop(snapshot);
        drop(graph);
    });
}

#[test]
fn acquisition_operations_observe_cancellation_before_the_next_probe() {
    for operation in ["lookup", "begin", "available", "abandon", "failed"] {
        let limits = ResourceLimits::default();
        let cancellation = baozi_operation::CancellationToken::new();
        let control = ImportOperationControl::default().with_cancellation(cancellation.clone());
        with_store_body(limits.clone(), control, |exec| {
            let authority = AuthorityDomain::new();
            let mut graph = ResourceGraph::new(&limits);
            graph
                .bind_primary(exec, &AssetPath::new("main.bin").unwrap(), b"primary".len())
                .unwrap();
            let anchor = dependency_identity(&authority, "anchor.bin");
            let (_, snapshot) = cache_snapshot(&mut graph, exec, &anchor, b"x");
            let identity = dependency_identity(&authority, "resolving.bin");
            graph.reserve_acquisition_capacity(exec).unwrap();
            let identity_reservation =
                reserve_graph_storage(exec, identity.path().as_str().len() as u64).unwrap();
            assert!(
                graph
                    .begin_acquisition(exec, identity.try_clone().unwrap(), identity_reservation,)
                    .unwrap()
            );
            let candidate = dependency_identity(&authority, "candidate.bin");
            graph.reserve_acquisition_capacity(exec).unwrap();
            let mut candidate_reservation =
                Some(reserve_graph_storage(exec, candidate.path().as_str().len() as u64).unwrap());
            let before = graph_work(exec);
            cancellation.cancel();
            let result = match operation {
                "lookup" => graph
                    .acquisition_state(exec, &identity)
                    .map(|_| ())
                    .map_err(ResourceGraphError::into_scope_cause),
                "begin" => graph
                    .begin_acquisition(exec, candidate, candidate_reservation.take().unwrap())
                    .map(|_| ())
                    .map_err(ResourceGraphError::into_scope_cause),
                "available" => graph
                    .complete_acquisition(exec, &identity, Arc::clone(&snapshot), None)
                    .map(|_| ())
                    .map_err(ResourceGraphError::into_scope_cause),
                "abandon" => graph
                    .abandon_acquisition(exec, &identity)
                    .map_err(ResourceGraphError::into_scope_cause),
                "failed" => graph
                    .complete_failed_acquisition(
                        exec,
                        &identity,
                        ScopeAbortCause::AssetOpen(AssetOpenError::new(
                            AssetOpenStage::Open,
                            AssetOpenErrorKind::NotFound,
                        )),
                        None,
                    )
                    .map(|_| ()),
                _ => unreachable!(),
            };
            assert!(
                matches!(
                    result,
                    Err(ScopeAbortCause::Control(
                        baozi_operation::ControlCause::Cancelled { .. }
                    ))
                ),
                "{operation} must preserve cancellation instead of reporting a missing cache transition"
            );
            assert_eq!(graph_work(exec), before);
            drop(candidate_reservation);
            drop(snapshot);
            drop(graph);
        });
    }
}

#[test]
fn acquisition_lookup_preserves_graph_work_denial_as_a_scope_ledger_failure() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let authority = AuthorityDomain::new();
        let identity = dependency_identity(&authority, "available.bin");
        let mut graph = ResourceGraph::new(&limits);
        let (_, snapshot) = cache_snapshot(&mut graph, exec, &identity, b"x");
        let before = graph_work(exec);
        exec.tighten_dimension_policy(
            ImportDimension::WorkUnits,
            DimensionPolicy::counter(before, before),
        )
        .unwrap();
        assert!(matches!(
            graph.acquisition_state(exec, &identity),
            Err(ResourceGraphError::Scope(ScopeAbortCause::Ledger(
                baozi_operation::LedgerCause::LimitExceeded {
                    class: baozi_operation::CounterClass::Attempted,
                    dimension: ImportDimension::WorkUnits,
                    value,
                    limit,
                }
            ))) if value == before + 1 && limit == before
        ));
        let work = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
        assert_eq!(work.attempted(), before + 1);
        assert_eq!(work.consumed(), before);
        assert_eq!(graph.acquired.len(), 0);
        assert_eq!(graph.relation_count, 0);
        drop(snapshot);
        drop(graph);
    });
}
