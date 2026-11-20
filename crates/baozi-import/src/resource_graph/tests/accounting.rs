use super::*;
use crate::authoring::{Presence, StaticSceneBuilder};
use crate::ledger::{ImportTerminalCause, ImportTerminalFailureClass};
use crate::store::{
    ImportParserOutcome, ImportStoreHostError, ImportStoreTerminalOutcome, finish_scene,
    scene_validation_limits,
};
use baozi_core::__scene_integration::integration::SceneConstruction;
use baozi_operation::{CancellationOrigin, CancellationToken, ControlCause};

#[test]
fn provisional_observations_keep_paths_and_tables_through_terminal_completion() {
    let limits = ResourceLimits::default();
    let mut owner = store_owner(&limits, ImportOperationControl::default());
    let source = AssetPath::new(format!(
        "models/{}primary.asset",
        "retained-path/".repeat(24)
    ))
    .unwrap();
    let source_backing = source.as_str().as_ptr();
    let source_capacity = source.capacity_bytes() as u64;
    let staged = owner
        .with_root_execution(|exec| {
            let baseline = exec
                .dimension_state(ImportDimension::ScratchBytes)?
                .live_bytes();
            let authority = AuthorityDomain::new();
            let primary_binding = Some((&authority, &source));
            let mut graph = ResourceGraph::new(&limits);
            graph
                .bind_primary(exec, &source, b"immutable-primary".len())
                .unwrap();
            let role = DependencyRoleId::new("test.resource").unwrap();
            let dependency = dependency_identity(&authority, "models/dependency.bin");
            add_available(
                &mut graph,
                exec,
                primary_binding,
                0,
                &role,
                &dependency,
                b"dependency",
            );
            let unavailable = dependency_identity(&authority, "models/missing.bin");
            let mut pending = graph
                .begin_relation(
                    exec,
                    1,
                    &role,
                    DependencyRequirement::Optional,
                    "./missing.bin",
                )
                .unwrap();
            pending
                .record_admitted_reference(exec, "./missing.bin")
                .unwrap();
            graph
                .complete_unavailable(
                    exec,
                    pending,
                    Some(unavailable.path()),
                    Some(&unavailable),
                    ResourceUnavailableDisposition {
                        class: ResourceUnavailableClass::Io,
                        code: ResourceUnavailableCode::new("missing"),
                        stable_identity_schema: None,
                    },
                )
                .unwrap();
            let dependency_backing = graph.dependencies.as_ptr();
            let identity_backing = graph.dependencies[0].identity().value().as_str().as_ptr();
            let reference_backing: Vec<_> = graph
                .relations
                .iter()
                .map(|relation| {
                    let ResourceReference::Normalized(identity) = &relation.observation.reference
                    else {
                        panic!("admitted normalized reference")
                    };
                    identity.value().as_str().as_ptr()
                })
                .collect();
            let spelling_backing: Vec<_> = graph
                .relations
                .iter()
                .map(|relation| {
                    relation
                        .observation
                        .authored_reference
                        .spelling()
                        .unwrap()
                        .as_ptr()
                })
                .collect();
            let RequestOutcomeRecord::Unavailable {
                identity_evidence: Some(identity),
                ..
            } = &graph.relations[1].observation.outcome
            else {
                panic!("missing target retains authorized identity")
            };
            let unavailable_backing = identity.value().as_str().as_ptr();
            graph.seal(exec).unwrap();
            assert_eq!(graph.dependencies.capacity_bytes(), 0);
            assert_eq!(graph.adjacency.capacity_bytes(), 0);
            assert!(graph.relations.is_empty());
            let pending_resources = graph.take_resources().unwrap();
            let before_graph_drop = exec
                .dimension_state(ImportDimension::ScratchBytes)?
                .live_bytes();
            drop(graph);
            let live = exec
                .dimension_state(ImportDimension::ScratchBytes)?
                .live_bytes();
            assert!(live > baseline + source_capacity);
            assert!(live < before_graph_drop);
            Ok::<_, ImportStoreHostError>((
                pending_resources,
                dependency_backing,
                identity_backing,
                reference_backing,
                spelling_backing,
                unavailable_backing,
            ))
        })
        .unwrap();
    let (
        pending_resources,
        dependency_backing,
        identity_backing,
        reference_backing,
        spelling_backing,
        unavailable_backing,
    ) = staged;
    let input = StaticSceneBuilder::new(Presence::Present(&[]), &[]);
    let construction =
        SceneConstruction::try_new(input.into_batch(), scene_validation_limits(&limits)).unwrap();
    owner.submit_scene(construction).unwrap();
    assert!(matches!(
        finish_scene(owner.into_finish(ImportParserOutcome::Accepted)).unwrap(),
        ImportStoreTerminalOutcome::Success { .. }
    ));
    let observations = pending_resources.into_resources(source);
    assert_eq!(
        observations.primary().identity().value().as_str().as_ptr(),
        source_backing
    );
    assert_eq!(
        observations.primary()._identity_storage.bytes(),
        source_capacity
    );
    let dependency = observations.acquired().nth(1).unwrap();
    assert!(std::ptr::eq(dependency, dependency_backing));
    assert_eq!(
        dependency.identity().value().as_str().as_ptr(),
        identity_backing
    );
    assert!(std::ptr::eq(
        observations.requests().nth(1).unwrap().origin(),
        dependency
    ));
    for (index, request) in observations.requests().enumerate() {
        let ResourceReference::Normalized(identity) = request.reference() else {
            panic!("admitted normalized reference")
        };
        assert_eq!(identity.value().as_str().as_ptr(), reference_backing[index]);
        assert_eq!(
            request.authored_reference().spelling().unwrap().as_ptr(),
            spelling_backing[index]
        );
    }
    let unavailable = observations.requests().nth(1).unwrap();
    let ResourceRequestOutcome::Unavailable {
        identity_evidence: Some(identity),
        ..
    } = unavailable.outcome()
    else {
        panic!("missing target retains authorized identity");
    };
    assert_eq!(identity.value().as_str().as_ptr(), unavailable_backing);
    assert!(unavailable.target().is_none());
}

#[test]
fn denied_output_capacity_does_not_consume_observation_payloads() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let authority = AuthorityDomain::new();
        let primary_path = AssetPath::new("primary.bin").unwrap();
        let primary_binding = Some((&authority, &primary_path));
        let mut graph = ResourceGraph::new(&limits);
        graph
            .bind_primary(exec, &primary_path, b"primary".len())
            .unwrap();
        let role = DependencyRoleId::new("test.resource").unwrap();
        let identity = dependency_identity(&authority, "dependency.bin");
        add_available(
            &mut graph,
            exec,
            primary_binding,
            0,
            &role,
            &identity,
            b"dependency",
        );
        let dependency_backing = graph.dependencies.as_ptr();
        let adjacency_backing = graph.adjacency.as_ptr();
        let spelling_backing = graph.relations[0]
            .observation
            .authored_reference
            .spelling()
            .unwrap()
            .as_ptr();
        let baseline = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        exec.tighten_dimension_policy(
            ImportDimension::ScratchBytes,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, baseline),
        )
        .unwrap();
        let request_bytes = std::mem::size_of::<RequestRecord>() as u64;
        assert!(matches!(
            graph.seal(exec),
            Err(ResourceGraphError::Scope(ScopeAbortCause::Ledger(
                baozi_operation::LedgerCause::LimitExceeded {
                    class: baozi_operation::CounterClass::Live,
                    dimension: ImportDimension::ScratchBytes,
                    value,
                    limit,
                }
            ))) if value == baseline + request_bytes && limit == baseline
        ));
        assert_eq!(graph.source_for_primary().unwrap(), 0);
        assert_eq!(graph.dependencies.len(), 1);
        assert_eq!(graph.dependencies.as_ptr(), dependency_backing);
        assert_eq!(graph.adjacency.len(), 2);
        assert_eq!(graph.adjacency.as_ptr(), adjacency_backing);
        assert_eq!(graph.relations.len(), 1);
        assert_eq!(
            graph.relations[0]
                .observation
                .authored_reference
                .spelling()
                .unwrap()
                .as_ptr(),
            spelling_backing
        );
        assert!(graph.sealed_resources.is_none());
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline
        );
    });
}

#[test]
fn incomplete_request_does_not_consume_observation_payloads() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let authority = AuthorityDomain::new();
        let primary_path = AssetPath::new("primary.bin").unwrap();
        let primary_binding = Some((&authority, &primary_path));
        let mut graph = ResourceGraph::new(&limits);
        graph
            .bind_primary(exec, &primary_path, b"primary".len())
            .unwrap();
        let role = DependencyRoleId::new("test.resource").unwrap();
        let identity = dependency_identity(&authority, "dependency.bin");
        add_available(
            &mut graph,
            exec,
            primary_binding,
            0,
            &role,
            &identity,
            b"dependency",
        );
        let pending = graph
            .begin_relation(
                exec,
                0,
                &role,
                DependencyRequirement::Optional,
                "pending.bin",
            )
            .unwrap();
        let dependency_backing = graph.dependencies.as_ptr();
        let spelling_backing = graph.relations[0]
            .observation
            .authored_reference
            .spelling()
            .unwrap()
            .as_ptr();
        let baseline = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        assert!(matches!(
            graph.seal(exec),
            Err(ResourceGraphError::IncompleteRelation)
        ));
        assert_eq!(graph.source_for_primary().unwrap(), 0);
        assert_eq!(graph.dependencies.len(), 1);
        assert_eq!(graph.dependencies.as_ptr(), dependency_backing);
        assert_eq!(graph.relations.len(), 1);
        assert_eq!(
            graph.relations[0]
                .observation
                .authored_reference
                .spelling()
                .unwrap()
                .as_ptr(),
            spelling_backing
        );
        assert!(graph.sealed_resources.is_none());
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline
        );
        drop(pending);
    });
}

#[test]
fn long_observations_identity_is_admitted_before_its_path_is_cloned() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let baseline = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        let source = ResourceIdentity::new(
            AssetPath::new(format!(
                "models/{}primary.asset",
                "retained-path/".repeat(24)
            ))
            .unwrap(),
            ResourceIdentityStability::SessionOpaque(
                ResourceSessionOpaqueReason::UnregisteredResolverIdentity,
            ),
        );
        exec.tighten_dimension_policy(
            ImportDimension::ScratchBytes,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, baseline),
        )
        .unwrap();
        let path_envelope = CapacityPlan::for_type::<u8>(0, 0, source.value().as_str().len())
            .unwrap()
            .envelope_delta_bytes()
            .unwrap();
        assert!(matches!(
            resource_identity(exec, source.value(), ResourceSessionOpaqueReason::UnregisteredResolverIdentity, "test-observations-path"),
            Err(ResourceGraphError::Scope(ScopeAbortCause::Ledger(
                baozi_operation::LedgerCause::LimitExceeded {
                    class: baozi_operation::CounterClass::Live,
                    dimension: ImportDimension::ScratchBytes,
                    value,
                    limit,
                }
            ))) if value == baseline + path_envelope && limit == baseline
        ));
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline
        );
        assert!(source.value().as_str().len() > 300);
    });
}

#[test]
fn primary_only_reserves_exact_path_capacity_without_row_backing() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let baseline = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        let path = AssetPath::new("models/primary.asset").unwrap();
        let path_bytes = path.capacity_bytes() as u64;
        exec.tighten_dimension_policy(
            ImportDimension::ScratchBytes,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, baseline + path_bytes),
        )
        .unwrap();
        let mut graph = ResourceGraph::new(&limits);
        graph.bind_primary(exec, &path, b"primary".len()).unwrap();
        assert_eq!(graph.source_for_primary().unwrap(), 0);
        assert_eq!(
            graph.primary.as_ref().unwrap().identity_storage.bytes(),
            path_bytes
        );
        assert_eq!(graph.dependencies.capacity_bytes(), 0);
        assert_eq!(graph.adjacency.capacity_bytes(), 0);
        assert_eq!(graph.relations.capacity_bytes(), 0);
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline + path_bytes
        );
        graph.seal(exec).unwrap();
        let pending = graph.take_resources().unwrap();
        drop(graph);
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline + path_bytes
        );
        drop(pending);
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline
        );
    });
}

#[test]
fn primary_capacity_denial_leaves_node_unbound_and_keeps_the_first_cause() {
    let limits = ResourceLimits::default();
    let cancellation = CancellationToken::new();
    let control = ImportOperationControl::default().with_cancellation(cancellation.clone());
    let mut owner = store_owner(&limits, control);
    owner
        .with_root_execution(|exec| {
            let path = AssetPath::new("models/primary.asset").unwrap();
            let baseline = exec
                .dimension_state(ImportDimension::ScratchBytes)?
                .live_bytes();
            let required = baseline + path.capacity_bytes() as u64;
            exec.tighten_dimension_policy(
                ImportDimension::ScratchBytes,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, required - 1),
            )?;
            let mut graph = ResourceGraph::new(&limits);
            assert!(matches!(
                graph.bind_primary(exec, &path, b"primary".len()),
                Err(ResourceGraphError::Scope(ScopeAbortCause::Ledger(
                    baozi_operation::LedgerCause::LimitExceeded {
                        class: baozi_operation::CounterClass::Live,
                        dimension: ImportDimension::ScratchBytes,
                        value,
                        limit,
                    }
                ))) if value == required && limit == required - 1
            ));
            assert!(matches!(
                graph.source_for_primary(),
                Err(ResourceGraphError::MissingPrimary)
            ));
            assert!(matches!(
                graph.seal(exec),
                Err(ResourceGraphError::MissingPrimary)
            ));
            assert_eq!(graph.dependencies.capacity_bytes(), 0);
            assert_eq!(graph.adjacency.capacity_bytes(), 0);
            assert_eq!(
                exec.dimension_state(ImportDimension::ScratchBytes)?
                    .live_bytes(),
                baseline
            );
            let nodes = exec.dimension_state(ImportDimension::ResourceGraphNodes)?;
            assert_eq!((nodes.attempted(), nodes.consumed()), (1, 0));
            Ok::<_, ImportStoreHostError>(())
        })
        .unwrap();

    cancellation.cancel();
    let outcome = finish_scene(owner.into_finish(ImportParserOutcome::Rejected)).unwrap();
    let ImportStoreTerminalOutcome::Failure {
        evidence,
        control_cause,
        ..
    } = outcome
    else {
        panic!("primary admission must reject the invocation");
    };
    assert!(matches!(
        evidence.terminal_cause(),
        ImportTerminalCause::Failure(failure)
            if failure.class() == ImportTerminalFailureClass::Ledger
    ));
    assert!(matches!(
        control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        })
    ));
}

#[test]
fn public_identity_budget_rejects_before_a_copy_can_escape() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let baseline = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        exec.tighten_dimension_policy(
            ImportDimension::ScratchBytes,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, baseline),
        )
        .unwrap();
        let path = AssetPath::new("models/primary.asset").unwrap();
        let path_envelope = CapacityPlan::for_type::<u8>(0, 0, path.as_str().len())
            .unwrap()
            .envelope_delta_bytes()
            .unwrap();
        assert!(matches!(
            resource_identity(
                exec,
                &path,
                ResourceSessionOpaqueReason::UnregisteredCallerIdentity,
                "test-public-identity",
            ),
            Err(ResourceGraphError::Scope(ScopeAbortCause::Ledger(
                baozi_operation::LedgerCause::LimitExceeded {
                    class: baozi_operation::CounterClass::Live,
                    dimension: ImportDimension::ScratchBytes,
                    value,
                    limit,
                }
            ))) if value == baseline + path_envelope && limit == baseline
        ));
        let state = exec.dimension_state(ImportDimension::ScratchBytes).unwrap();
        assert_eq!(state.live_bytes(), baseline);
    });
}

#[test]
fn pending_depth_updates_retain_only_their_own_scratch_capacity() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let startup = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        let (mut graph, (authority, primary_path), role, target, source) =
            shared_depth_prefix(exec, 3);
        let primary_binding = Some((&authority, &primary_path));
        let mut pending = graph
            .begin_relation(
                exec,
                source,
                &role,
                DependencyRequirement::Required,
                target.path().as_str(),
            )
            .unwrap();
        let baseline = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        graph
            .prepare_target(exec, &mut pending, &target, primary_binding)
            .unwrap();
        let Some(TargetAdmission::Existing { depth_updates, .. }) = &pending.target else {
            panic!("an existing shared target must retain its planned depth updates")
        };
        assert!(!depth_updates.is_empty());
        let live = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        assert_eq!(live, baseline + depth_updates.capacity_bytes());
        drop(pending);
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline
        );
        drop(graph);
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            startup
        );
    });
}

#[test]
fn borrowed_primary_does_not_bypass_target_node_admission() {
    let limits = ResourceLimits {
        max_resource_graph_nodes: 1,
        ..ResourceLimits::default()
    };
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let path = AssetPath::new("primary.bin").unwrap();
        let authority = AuthorityDomain::new();
        let identity = dependency_identity(&authority, path.as_str());
        let role = DependencyRoleId::new("test.resource").unwrap();
        let mut graph = ResourceGraph::new(&limits);
        graph.bind_primary(exec, &path, b"primary".len()).unwrap();
        let mut pending = graph
            .begin_relation(
                exec,
                0,
                &role,
                DependencyRequirement::Required,
                path.as_str(),
            )
            .unwrap();

        assert!(matches!(
            graph.prepare_target(exec, &mut pending, &identity, None),
            Err(ResourceGraphError::Limit {
                resource: "max_resource_graph_nodes",
                limit: 1,
            })
        ));
        assert!(pending.target.is_none());
        assert_eq!(graph.source_for_primary().unwrap(), 0);
        assert!(graph.dependencies.is_empty());
        assert_eq!(graph.relation_count, 0);
        let nodes = exec
            .dimension_state(ImportDimension::ResourceGraphNodes)
            .unwrap();
        assert_eq!(nodes.attempted(), 1);
        assert_eq!(nodes.consumed(), 1);
    });
}

#[test]
fn rejected_reference_retains_only_honest_original_length() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let path = AssetPath::new("primary.bin").unwrap();
        let mut graph = ResourceGraph::new(&limits);
        graph.bind_primary(exec, &path, b"primary".len()).unwrap();
        let raw = format!("\n{}", "文".repeat(AssetPath::MAX_BYTES));
        let role = DependencyRoleId::new("test.resource").unwrap();
        let pending = graph
            .begin_relation(exec, 0, &role, DependencyRequirement::Optional, &raw)
            .unwrap();
        graph
            .complete_unavailable(
                exec,
                pending,
                None,
                None,
                ResourceUnavailableDisposition {
                    class: ResourceUnavailableClass::Reference,
                    code: ResourceUnavailableCode::new("path-rejected"),
                    stable_identity_schema: None,
                },
            )
            .unwrap();
        graph.seal(exec).unwrap();
        let pending = graph.take_resources().unwrap();
        drop(graph);
        let observations = pending.into_resources(path);
        let request = observations.requests().next().unwrap();
        assert!(std::ptr::eq(request.origin(), observations.primary()));
        assert!(request.target().is_none());
        assert!(matches!(
            request.reference(),
            ResourceReference::Rejected { .. }
        ));
        let detail = request.authored_reference();
        assert_eq!(detail.byte_length(), raw.len());
        assert!(!detail.truncated());
        assert!(detail.redacted());
        assert_eq!(detail.spelling(), None);
        for debug in [
            format!("{observations:?}"),
            format!("{request:?}"),
            format!("{:?}", request.outcome()),
        ] {
            assert!(!debug.contains(&raw));
        }
        assert!(!format!("{request:?}").contains("ImportResources"));
    });
}
