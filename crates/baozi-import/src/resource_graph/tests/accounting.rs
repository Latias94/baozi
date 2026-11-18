use super::*;

#[test]
fn provisional_observations_keeps_paths_and_tables_live_after_the_graph_is_destroyed() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let baseline = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        let source = AssetPath::new(format!(
            "models/{}primary.asset",
            "retained-path/".repeat(24)
        ))
        .unwrap();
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
        let identity_backing: Vec<_> = graph
            .nodes
            .iter()
            .map(|node| node.observation.identity.value().as_str().as_ptr())
            .collect();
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
        assert!(graph.nodes.is_empty());
        assert!(graph.relations.is_empty());
        let observations = graph.take_resources().unwrap();
        let together = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        drop(graph);
        let retained = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        assert!(retained - baseline >= source.as_str().len() as u64);
        assert!(retained < together);
        assert_eq!(observations.acquired()[0].identity().value(), &source);
        for (resource, backing) in observations.acquired().iter().zip(identity_backing) {
            assert_eq!(
                resource.identity().value().as_str().as_ptr(),
                backing,
                "finalization must move each acquired identity's actual backing"
            );
        }
        for (index, request) in observations.requests().enumerate() {
            let ResourceReference::Normalized(identity) = request.reference() else {
                panic!("admitted normalized reference")
            };
            assert_eq!(
                identity.value().as_str().as_ptr(),
                reference_backing[index],
                "finalization must move normalized reference backing"
            );
            assert_eq!(
                request.authored_reference().spelling().unwrap().as_ptr(),
                spelling_backing[index],
                "finalization must move authored spelling backing"
            );
        }
        let ResourceRequestOutcome::Unavailable {
            identity_evidence: Some(identity),
            ..
        } = observations.requests().nth(1).unwrap().outcome()
        else {
            panic!("missing target retains authorized identity")
        };
        assert_eq!(
            identity.value().as_str().as_ptr(),
            unavailable_backing,
            "finalization must move unavailable target backing"
        );
        assert!(observations.requests().nth(1).unwrap().target().is_none());
        drop(observations);
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline
        );
    });
}

#[test]
fn denied_output_capacity_does_not_consume_observation_payloads() {
    for deny_requests in [false, true] {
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
            let primary_backing = graph.nodes[0]
                .observation
                .identity
                .value()
                .as_str()
                .as_ptr();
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
            let output_headroom = if deny_requests {
                let acquired = resource_output_vec::<ImportResource>(
                    exec,
                    graph.nodes.len(),
                    "resource-observations",
                )
                .unwrap();
                let admitted = exec
                    .dimension_state(ImportDimension::ScratchBytes)
                    .unwrap()
                    .live_bytes()
                    - baseline;
                assert!(admitted > 0);
                drop(acquired);
                admitted
            } else {
                0
            };
            let limit = baseline + output_headroom;
            exec.tighten_dimension_policy(
                ImportDimension::ScratchBytes,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, limit),
            )
            .unwrap();
            assert!(matches!(
                graph.seal(exec),
                Err(ResourceGraphError::Scope(ScopeAbortCause::Ledger(
                    baozi_operation::LedgerCause::LimitExceeded {
                        dimension: ImportDimension::ScratchBytes,
                        value,
                        limit: actual_limit,
                        ..
                    }
                ))) if value > limit && actual_limit == limit
            ));
            assert_eq!(graph.nodes.len(), 2);
            assert_eq!(graph.relations.len(), 1);
            assert_eq!(
                graph.nodes[0]
                    .observation
                    .identity
                    .value()
                    .as_str()
                    .as_ptr(),
                primary_backing
            );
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
        let primary_backing = graph.nodes[0]
            .observation
            .identity
            .value()
            .as_str()
            .as_ptr();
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
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.relations.len(), 1);
        assert_eq!(
            graph.nodes[0]
                .observation
                .identity
                .value()
                .as_str()
                .as_ptr(),
            primary_backing
        );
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
fn public_identity_capacity_stays_charged_until_its_owner_drops() {
    let limits = ResourceLimits::default();
    with_store_body(limits.clone(), ImportOperationControl::default(), |exec| {
        let baseline = exec
            .dimension_state(ImportDimension::ScratchBytes)
            .unwrap()
            .live_bytes();
        let path = AssetPath::new("models/primary.asset").unwrap();
        let mut graph = ResourceGraph::new(&limits);
        graph.bind_primary(exec, &path, b"primary".len()).unwrap();
        let node = &graph.nodes[0];
        assert_eq!(node.observation.identity.value(), &path);
        let path_bytes = node.observation._identity_storage.bytes();
        assert_eq!(
            path_bytes,
            node.observation.identity.value().capacity_bytes() as u64
        );
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline + graph.nodes.capacity_bytes() + path_bytes
        );
        drop(graph);
        assert_eq!(
            exec.dimension_state(ImportDimension::ScratchBytes)
                .unwrap()
                .live_bytes(),
            baseline
        );
    });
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
        assert_eq!(graph.nodes.len(), 1);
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
        let mut graph = ResourceGraph::new(&limits);
        graph
            .bind_primary(
                exec,
                &AssetPath::new("primary.bin").unwrap(),
                b"primary".len(),
            )
            .unwrap();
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
        let observations = graph.take_resources().unwrap();
        drop(graph);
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
