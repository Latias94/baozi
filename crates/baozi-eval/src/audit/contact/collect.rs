use std::cmp::Reverse;

use baozi_core::{NodeId, Scene};

use crate::occurrence::MeshSources;
use crate::{ScenePose, WidePose};

use super::super::kinematic_sweep::movement::RigidClusterId;
use super::ContactAuditConfig;
use super::classify;
use super::control::{self, BudgetLimit, Stop, Work, WorkResult};
use super::extract::{self, Body};
use super::mating::Relations;
use super::report::{
    ContactAnalysis, ContactBody, ContactClassification, ContactPairReport, ContactUnknownReason,
};

pub(super) type PairObserver<'a> = dyn FnMut(
        &ContactPairReport,
        [Option<NodeId>; 2],
        [ContactBody; 2],
        &mut Work<'_>,
    ) -> WorkResult<()>
    + 'a;

pub(super) fn run(
    sources: MeshSources<'_>,
    (pose, wide): (&ScenePose, &WidePose<'_>),
    units: f64,
    (config, node_clusters): (&ContactAuditConfig, Option<&[RigidClusterId]>),
    analysis: &mut ContactAnalysis,
    observer: &mut PairObserver<'_>,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let total = analysis.report.body_count;
    let maximum = total.min(config.max_bodies);
    let floating = if maximum == total && total > 1 {
        total
    } else {
        0
    };
    let initial = work.transaction(|work| {
        Ok((
            work.vec(maximum)?,
            work.vec(maximum)?,
            work.vec(maximum)?,
            work.vec(floating)?,
        ))
    });
    let (mut bodies, identities, marks, floating_indices) = match initial {
        Ok(buffers) => buffers,
        Err(Stop::Budget) => return without_geometry(sources, config, analysis, work),
        Err(stop) => return Err(stop),
    };
    analysis.report.bodies = identities;
    analysis.body_marks = marks;
    analysis.report.floating_body_indices = floating_indices;
    let extraction = extract::visit_sources(sources, work, |source, work| {
        if bodies.len() == maximum {
            return Err(Stop::Budget);
        }
        // Commit attribution only after a complete body has been admitted. On failure,
        // the geometry, BVH and staged attribution buffers are all dropped.
        let (identity, body) = work.transaction(|work| {
            let (identity, body, mut marks) = source.extract(
                pose,
                wide,
                units,
                bodies.len(),
                analysis.triangles.len(),
                work,
            )?;
            work.reserve(&mut analysis.triangles, marks.len())?;
            analysis.triangles.append(&mut marks);
            work.release(marks);
            Ok((identity, body))
        })?;
        bodies.push(body);
        analysis.report.bodies.push(identity);
        analysis.body_marks.push(Default::default());
        Ok(())
    });
    match extraction {
        Ok(()) => {}
        Err(Stop::Budget) => omitted(
            analysis,
            bodies.len(),
            if bodies.len() == maximum {
                BudgetLimit::Bodies
            } else {
                BudgetLimit::Memory
            },
        ),
        Err(stop) => return Err(stop),
    }
    let mut filters = work.vec(sources.scene.collision_filter_pairs.len())?;
    for &[a, b] in &sources.scene.collision_filter_pairs {
        work.step()?;
        filters.push([a.min(b), a.max(b)]);
    }
    control::sort(&mut filters, |&pair| pair, work)?;
    let reserve = workspace(&bodies, work)?;
    let mut relations = work.leave_available(reserve, |work| {
        Relations::load(
            sources.scene,
            wide,
            config,
            units,
            &mut analysis.report.diagnostics,
            work,
        )
    })?;
    let capacity = prepare_details(sources, config, analysis, reserve, work)?;
    classify_pairs(
        (sources.scene, &bodies),
        config,
        analysis,
        &mut relations,
        (capacity, &filters, reserve, node_clusters),
        observer,
        work,
    )?;
    relations.finish(
        !analysis.extraction_incomplete,
        &mut analysis.report.diagnostics,
        work,
    )?;
    finish_floating(&bodies, analysis, work)?;
    finish_details(analysis, capacity, work)?;
    analysis.report.triangle_checks = work.triangle_checks;
    Ok(())
}

// Pair details and mating declarations can use only the bytes left after the largest
// pair's temporary buffers. Tree traversal itself uses no heap scratch.
fn workspace(bodies: &[Body], work: &mut Work<'_>) -> WorkResult<usize> {
    if bodies.len() < 2 {
        return Ok(0);
    }
    let mut largest = [[0; 2]; 2];
    for body in bodies {
        work.step()?;
        for (two, bytes) in largest.iter_mut().zip(classify::workspace(body)) {
            if bytes >= two[0] {
                *two = [bytes, two[0]];
            } else {
                two[1] = two[1].max(bytes);
            }
        }
    }
    Ok(largest
        .into_iter()
        .map(|[a, b]| a.saturating_add(b))
        .max()
        .unwrap_or(0))
}

fn classify_pairs(
    (scene, bodies): (&Scene, &[Body]),
    config: &ContactAuditConfig,
    analysis: &mut ContactAnalysis,
    relations: &mut Relations,
    (capacity, filters, reserve, node_clusters): (
        usize,
        &[[NodeId; 2]],
        usize,
        Option<&[RigidClusterId]>,
    ),
    observer: &mut PairObserver<'_>,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let mut checks_exhausted = false;
    let cluster = |body: ContactBody| {
        let cluster = node_clusters?.get(body.node?.index())?;
        let skinned = body.instance.is_some_and(|id| scene[id].skin.is_some());
        // With no shared ID, this occurrence acts as a singleton and is always tested.
        (!body.deformed && !skinned).then_some(*cluster)
    };
    for (left, body_a) in bodies.iter().enumerate() {
        let cluster_a = cluster(analysis.report.bodies[left]);
        for (right, body_b) in bodies.iter().enumerate().skip(left + 1) {
            work.step()?;
            if body_a.link.is_some() && body_a.link == body_b.link {
                continue;
            }
            let nodes = [left, right].map(|index| analysis.report.bodies[index].node);
            let owners = [body_a.link.or(nodes[0]), body_b.link.or(nodes[1])];
            if !filters.is_empty() && is_filtered(owners, nodes, filters) {
                let mut report = ContactPairReport::new(left, right);
                report.exempted_filter = true;
                analysis.report.filtered_pairs += 1;
                // An explicitly excluded peer cannot establish that a body is isolated.
                analysis.body_marks[left].connected = true;
                analysis.body_marks[right].connected = true;
                retain(&mut analysis.report.pairs, capacity, report);
                continue;
            }
            // Keep authored filter counts across poses. Rest already tested rigid peers.
            if cluster_a.is_some() && cluster_a == cluster(analysis.report.bodies[right]) {
                continue;
            }
            let mut report = ContactPairReport::new(left, right);
            if classify::is_candidate(body_a, body_b, config.near_gap_threshold_meters) {
                if checks_exhausted {
                    mark_unexamined(analysis, &mut report, BudgetLimit::TriangleChecks);
                } else if analysis.report.candidate_pairs == config.max_candidate_pairs {
                    mark_unexamined(analysis, &mut report, BudgetLimit::CandidatePairs);
                } else {
                    analysis.report.candidate_pairs += 1;
                    match work.scoped(|work| {
                        classify::pair(
                            &mut report,
                            [body_a, body_b],
                            config,
                            analysis,
                            relations,
                            work,
                        )
                    }) {
                        Ok(()) => {}
                        Err(stop @ (Stop::Budget | Stop::TriangleChecks)) => {
                            checks_exhausted = matches!(stop, Stop::TriangleChecks);
                            let limit = if checks_exhausted {
                                BudgetLimit::TriangleChecks
                            } else {
                                BudgetLimit::Memory
                            };
                            mark_unexamined(analysis, &mut report, limit);
                        }
                        Err(stop) => return Err(stop),
                    }
                }
            }
            if report.classification == ContactClassification::NearGap && !report.exempted_mating {
                analysis.report.non_exempted_near_gaps += 1;
            }
            relations.observe_non_contact_pair(
                nodes,
                [body_a, body_b],
                report.classification,
                work,
            )?;
            let links = [body_a.link, body_b.link];
            analysis.record_pair(&report, links);
            analysis.report.status_counts.record(report.classification);
            if report.classification == ContactClassification::Intersecting {
                let identities = [left, right].map(|index| analysis.report.bodies[index]);
                work.leave_available(reserve, |work| observer(&report, owners, identities, work))?;
            }
            retain(&mut analysis.report.pairs, capacity, report);
        }
    }
    Ok(())
}

fn is_filtered(
    [owner_a, owner_b]: [Option<NodeId>; 2],
    [node_a, node_b]: [Option<NodeId>; 2],
    filters: &[[NodeId; 2]],
) -> bool {
    let [Some(a), Some(b)] = [node_a, node_b] else {
        return false;
    };
    let owners = [owner_a.filter(|&id| id != a), owner_b.filter(|&id| id != b)];
    std::iter::once(a).chain(owners[0]).any(|a| {
        std::iter::once(b)
            .chain(owners[1])
            .any(|b| filters.binary_search(&[a.min(b), a.max(b)]).is_ok())
    })
}

fn finish_floating(
    bodies: &[Body],
    analysis: &mut ContactAnalysis,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let report = &mut analysis.report;
    report.floating_incomplete = report.incomplete;
    // Every extracted body has an unresolved pair with every omitted body.
    if !analysis.extraction_incomplete && bodies.len() > 1 {
        let indices = &mut report.floating_body_indices;
        for index in 0..bodies.len() {
            work.step()?;
            indices.push(index);
        }
        control::sort(indices, |&index| (bodies[index].link, index), work)?;
        let first_link = bodies[indices[0]].link;
        let last_link = bodies[indices[indices.len() - 1]].link;
        let sole_link = first_link.is_some() && first_link == last_link;
        let mut kept = 0;
        let mut start = 0;
        while !sole_link && start < indices.len() {
            let end = match bodies[indices[start]].link {
                Some(link) => {
                    start
                        + indices[start..]
                            .partition_point(|&index| bodies[index].link == Some(link))
                }
                None => start + 1,
            };
            let mut isolated = true;
            for &index in &indices[start..end] {
                work.step()?;
                let mark = analysis.body_marks[index];
                isolated &= !mark.connected && !mark.has_unknown;
            }
            if isolated {
                indices.copy_within(start..end, kept);
                kept += end - start;
            }
            start = end;
        }
        indices.truncate(kept);
        control::sort(indices, |&index| index, work)?;
    }
    report.floating_bodies_total = report.floating_body_indices.len();
    if report.floating_bodies_total == 0 {
        work.release(std::mem::take(&mut report.floating_body_indices));
    }
    Ok(())
}

fn without_geometry(
    sources: MeshSources<'_>,
    config: &ContactAuditConfig,
    analysis: &mut ContactAnalysis,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    omitted(analysis, 0, BudgetLimit::Memory);
    let capacity = prepare_details(sources, config, analysis, 0, work)?;
    finish_details(analysis, capacity, work)
}

fn prepare_details(
    sources: MeshSources<'_>,
    config: &ContactAuditConfig,
    analysis: &mut ContactAnalysis,
    reserve: usize,
    work: &mut Work<'_>,
) -> WorkResult<usize> {
    let total = analysis.report.body_count;
    let cap = config
        .max_reported_pairs
        .min(usize::try_from(pairs(total)).unwrap_or(usize::MAX));
    if cap == 0 {
        return Ok(0);
    }
    let extracted = analysis.body_marks.len();
    if extracted < total {
        // The first K omitted pairs can refer to at most K additional identities, plus
        // the first identity when no body has been extracted at all.
        let wanted = cap
            .saturating_add(usize::from(extracted == 0))
            .min(total - extracted);
        let mut index = 0;
        let result = work.leave_available(
            reserve.saturating_add(size_of::<ContactPairReport>()),
            |work| {
                extract::visit_sources(sources, work, |source, work| {
                    if index >= extracted {
                        if index - extracted == wanted {
                            return Err(Stop::Budget);
                        }
                        work.reserve(&mut analysis.report.bodies, 1)?;
                        analysis.report.bodies.push(source.identity());
                    }
                    index += 1;
                    Ok(())
                })
            },
        );
        match result {
            Ok(()) | Err(Stop::Budget) => {}
            Err(stop) => return Err(stop),
        }
    }
    let cap = cap.min(work.remaining().saturating_sub(reserve) / size_of::<ContactPairReport>());
    analysis.report.pairs = work.vec(cap).unwrap_or_default();
    Ok(analysis.report.pairs.capacity())
}

fn finish_details(
    analysis: &mut ContactAnalysis,
    capacity: usize,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let extracted = analysis.body_marks.len();
    let retained = analysis.report.bodies.len();
    if capacity != 0 && extracted < retained {
        let mut samples = 0;
        'examples: for left in 0..retained {
            for right in (left + 1).max(extracted)..retained {
                work.step()?;
                let mut row = ContactPairReport::new(left, right);
                row.unknown(ContactUnknownReason::BudgetExceeded);
                retain(&mut analysis.report.pairs, capacity, row);
                samples += 1;
                if samples == capacity {
                    break 'examples;
                }
            }
        }
    }
    control::sort(&mut analysis.report.pairs, |row| Reverse(rank(row)), work)
}

fn pairs(body_count: usize) -> u64 {
    let bodies = body_count as u128;
    (bodies * bodies.saturating_sub(1) / 2).min(u128::from(u64::MAX)) as u64
}

pub(super) fn omitted(analysis: &mut ContactAnalysis, extracted: usize, limit: BudgetLimit) {
    let count = pairs(analysis.report.body_count) - pairs(extracted);
    analysis.budget_limit.get_or_insert(limit);
    analysis.extraction_incomplete = true;
    analysis.report.incomplete = true;
    analysis.report.budget_incomplete = true;
    analysis.report.floating_incomplete = true;
    analysis.report.status_counts.unknown += count;
    analysis.report.unexamined_pairs += count;
}

fn mark_unexamined(
    analysis: &mut ContactAnalysis,
    report: &mut ContactPairReport,
    limit: BudgetLimit,
) {
    report.unknown(ContactUnknownReason::BudgetExceeded);
    analysis.budget_limit.get_or_insert(limit);
    analysis.report.incomplete = true;
    analysis.report.budget_incomplete = true;
    analysis.report.unexamined_pairs +=
        u64::from(report.classification == ContactClassification::Unknown);
}

fn rank(pair: &ContactPairReport) -> (ContactClassification, bool, Reverse<[usize; 2]>) {
    (
        pair.classification,
        pair.exempted_filter,
        Reverse([pair.body_a, pair.body_b]),
    )
}

fn retain(buffer: &mut Vec<ContactPairReport>, maximum: usize, row: ContactPairReport) {
    if maximum == 0 {
        return;
    }
    if buffer.len() < maximum {
        let mut index = buffer.len();
        buffer.push(row);
        while index > 0 && rank(&buffer[index]) < rank(&buffer[(index - 1) / 2]) {
            buffer.swap(index, (index - 1) / 2);
            index = (index - 1) / 2;
        }
    } else if rank(&row) > rank(&buffer[0]) {
        buffer[0] = row;
        let mut index = 0;
        while index < buffer.len() / 2 {
            let left = index * 2 + 1;
            let right = left + 1;
            let next = if right < buffer.len() && rank(&buffer[right]) < rank(&buffer[left]) {
                right
            } else {
                left
            };
            if rank(&buffer[index]) <= rank(&buffer[next]) {
                break;
            }
            buffer.swap(index, next);
            index = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use baozi_core::{LogicalMesh, Primitive, Scene, TopologyKind};

    use super::*;

    #[test]
    fn temporary_pair_memory_failure_does_not_exhaust_triangle_checks() {
        let triangle =
            |points: [[f64; 3]; 3]| Primitive::new(TopologyKind::Triangles, points.to_vec().into());
        let flat = triangle([[0.0; 3], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]]);
        let mut scene = Scene::new();
        scene.add_mesh(LogicalMesh::new(vec![
            flat.clone(),
            triangle([[3.0, 3.0, 0.0], [4.0, 3.0, 0.0], [3.0, 4.0, 0.0]]),
        ]));
        scene.add_mesh(LogicalMesh::new(vec![flat]));
        scene.add_mesh(LogicalMesh::new(vec![triangle([
            [0.5, 0.5, -1.0],
            [0.5, 0.5, 1.0],
            [0.5, 3.0, 0.0],
        ])]));
        let pose = ScenePose::from_rest(&scene).unwrap();
        let wide = WidePose::new(&scene, &pose, None).unwrap();
        let mut bodies = Vec::new();
        let mut analysis = ContactAnalysis::default();
        let mut extract_work = Work::new(usize::MAX, usize::MAX, None);
        assert!(
            extract::visit_sources(
                MeshSources::contact(&scene, Some(&pose), &[], None),
                &mut extract_work,
                |source, work| {
                    let (id, body, mut marks) = source.extract(
                        &pose,
                        &wide,
                        1.0,
                        bodies.len(),
                        analysis.triangles.len(),
                        work,
                    )?;
                    bodies.push(body);
                    analysis.report.bodies.push(id);
                    analysis.body_marks.push(Default::default());
                    analysis.triangles.append(&mut marks);
                    Ok(())
                }
            )
            .is_ok()
        );
        let scratch = classify::workspace(&bodies[1])[0] + classify::workspace(&bodies[2])[0];
        assert!(classify::workspace(&bodies[0])[0] + classify::workspace(&bodies[1])[0] > scratch);
        let mut pair_work = Work::new(scratch, 100, None);
        assert!(
            classify_pairs(
                (&scene, &bodies),
                &ContactAuditConfig::default(),
                &mut analysis,
                &mut Relations::default(),
                (0, &[], 0, None),
                &mut |_, _, _, _| Ok(()),
                &mut pair_work
            )
            .is_ok()
        );
        assert_eq!(analysis.report.candidate_pairs, 3);
        assert_eq!(analysis.report.status_counts.unknown, 2);
        assert_eq!(analysis.report.status_counts.intersecting, 1);
        assert!(pair_work.triangle_checks > 0);
        assert_eq!(pair_work.bytes, 0);
    }
}
