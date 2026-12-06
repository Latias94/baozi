use baozi_core::{LogicalMesh, Primitive};

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
use rayon::prelude::*;

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
use super::vertex_map::reserved;
use crate::{PassContext, PostProcessError};

pub(super) fn primitives(meshes: &mut [LogicalMesh]) -> impl Iterator<Item = &mut Primitive> {
    meshes.iter_mut().flat_map(|mesh| &mut mesh.primitives)
}

pub(super) fn rows(primitive: &Primitive) -> usize {
    primitive
        .positions
        .len()
        .saturating_add(primitive.corner_count())
}

pub(super) fn primitive_workers(
    context: &PassContext<'_>,
    meshes: &[LogicalMesh],
    cost: impl Fn(&Primitive) -> usize,
) -> usize {
    workers(
        context,
        meshes.iter().flat_map(|mesh| &mesh.primitives).map(cost),
    )
}

pub(super) fn mesh_workers(
    context: &PassContext<'_>,
    meshes: &[LogicalMesh],
    cost: impl Fn(&Primitive) -> usize,
) -> usize {
    workers(
        context,
        meshes.iter().map(|mesh| {
            mesh.primitives
                .iter()
                .map(&cost)
                .fold(0, usize::saturating_add)
        }),
    )
}

pub(super) fn workers(_context: &PassContext<'_>, _costs: impl Iterator<Item = usize>) -> usize {
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    if let Some(pool) = _context.thread_pool() {
        let threads = pool.current_num_threads();
        if threads == 1 {
            return 1;
        }
        // Count rows outside the largest item to estimate the work that can overlap.
        const MIN_ROWS: usize = 8 * 1024;
        let (mut largest, mut other) = (0, 0usize);
        for cost in _costs {
            other = other.saturating_add(cost.min(largest));
            largest = largest.max(cost);
            if other >= MIN_ROWS {
                return threads;
            }
        }
    }
    1
}

/// Stages independent edits and commits them, including any partial edit at the first error,
/// in the order a serial pass would visit its items.
pub(super) fn for_each<'a, T: Sync + 'a, Edit: Default + Send>(
    items: impl Iterator<Item = &'a mut T>,
    context: &mut PassContext<'_>,
    workers: usize,
    prepare: impl Fn(usize, &T, &mut PassContext<'_>, &mut Edit) -> Result<(), PostProcessError> + Sync,
    apply: impl FnMut(&mut T, Edit),
) -> Result<(), PostProcessError> {
    for_each_keyed(items.enumerate(), context, workers, prepare, apply)
}

pub(super) fn for_each_keyed<'a, Key: Copy + Sync, T: Sync + 'a, Edit: Default + Send>(
    items: impl Iterator<Item = (Key, &'a mut T)>,
    context: &mut PassContext<'_>,
    _workers: usize,
    prepare: impl Fn(Key, &T, &mut PassContext<'_>, &mut Edit) -> Result<(), PostProcessError> + Sync,
    mut apply: impl FnMut(&mut T, Edit),
) -> Result<(), PostProcessError> {
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    if let Some(pool) = context.thread_pool().filter(|_| _workers > 1) {
        let mut items = items;
        // Bound speculative replacements and scratch space by the size of the pool.
        let mut batch = reserved(_workers)?;
        let mut edits = reserved(_workers)?;
        loop {
            batch.extend(items.by_ref().take(_workers));
            if batch.is_empty() {
                return Ok(());
            }
            let parent = &*context;
            pool.install(|| {
                batch
                    .par_iter()
                    .map(|(index, item)| {
                        let mut worker = parent.fork();
                        let mut edit = Edit::default();
                        let status = prepare(*index, item, &mut worker, &mut edit);
                        (edit, worker.into_report(), status)
                    })
                    .collect_into_vec(&mut edits);
            });
            for ((_, item), (edit, report, status)) in batch.drain(..).zip(edits.drain(..)) {
                apply(item, edit);
                context.merge_diagnostics(report);
                status?;
            }
        }
    }
    for (index, item) in items {
        let mut edit = Edit::default();
        let status = prepare(index, item, context, &mut edit);
        apply(item, edit);
        status?;
    }
    Ok(())
}

pub(super) fn replace<T>(item: &mut T, edit: Option<T>) {
    if let Some(edit) = edit {
        *item = edit;
    }
}

#[cfg(all(test, feature = "parallel", not(target_family = "wasm")))]
mod tests {
    use std::{
        sync::{Mutex, mpsc},
        time::Duration,
    };

    use super::*;
    use crate::{CancellationToken, PostProcessDiagnostic, PostProcessErrorKind, Severity};

    #[test]
    fn parallel_work_requires_an_explicit_pool_and_enough_independent_rows() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let context = PassContext::default();
        pool.install(|| assert_eq!(workers(&context, [8192, 8192].into_iter()), 1));
        let context = context.with_thread_pool(&pool);
        assert_eq!(workers(&context, [usize::MAX, 1].into_iter()), 1);
        assert_eq!(workers(&context, [8192, 8192].into_iter()), 2);
    }

    #[test]
    fn ordered_workers_count_local_and_merge_omissions_at_the_correct_severity() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let diagnostic = |severity| {
            PostProcessDiagnostic::new("test", "test.diagnostic", "example").with_severity(severity)
        };
        let expected = [
            Severity::Info,
            Severity::Error,
            Severity::Info,
            Severity::Info,
            Severity::Info,
            Severity::Warning,
            Severity::Info,
            Severity::Info,
        ];
        for (limit, max_dropped) in [
            (0, Some(Severity::Error)),
            (3, Some(Severity::Warning)),
            (7, Some(Severity::Info)),
            (8, None),
        ] {
            let run = |mut context: PassContext<'_>| {
                context.record_diagnostic(diagnostic(expected[0]));
                for_each(
                    [(); 2].iter_mut(),
                    &mut context,
                    2,
                    |index, _, worker, _: &mut ()| {
                        let range = if index == 0 { 1..5 } else { 5..8 };
                        for &severity in &expected[range] {
                            worker.record_diagnostic(diagnostic(severity));
                        }
                        Ok(())
                    },
                    |_, ()| {},
                )
                .unwrap();
                context.into_report()
            };
            let context = PassContext::new().with_max_diagnostics(limit);
            let report = run(context.with_thread_pool(&pool));
            assert_eq!(report, run(PassContext::new().with_max_diagnostics(limit)));
            assert_eq!(report.dropped_diagnostics(), expected.len() - limit);
            assert_eq!(report.max_dropped_severity(), max_dropped);
            assert_eq!(
                report
                    .diagnostics()
                    .iter()
                    .map(|d| d.severity)
                    .collect::<Vec<_>>(),
                expected[..limit],
            );
        }
    }

    #[test]
    fn ordered_workers_observe_the_parent_deadline() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let mut context = PassContext::new()
            .with_deadline(std::time::Instant::now())
            .with_thread_pool(&pool);
        let mut items = [false; 2];
        let error = for_each(
            items.iter_mut(),
            &mut context,
            2,
            |_, _, worker, edit| {
                worker.check_cancelled()?;
                *edit = true;
                Ok(())
            },
            |item, edit| *item = edit,
        )
        .unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
        assert_eq!(items, [false; 2]);
    }

    #[test]
    fn active_workers_observe_cancellation_and_only_commit_the_serial_prefix() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        {
            let token = CancellationToken::new();
            let mut context = PassContext::new()
                .with_cancellation(token.clone())
                .with_thread_pool(&pool);
            let mut items = [0; 3];
            let (started, wait_started) = mpsc::channel();
            let (cancelled, wait_cancelled) = mpsc::channel();
            let wait_started = Mutex::new(wait_started);
            let wait_cancelled = Mutex::new(wait_cancelled);
            let timeout = Duration::from_secs(10);
            let error = for_each(
                items.iter_mut(),
                &mut context,
                2,
                |index, _, worker, edit| {
                    worker.check_cancelled()?;
                    *edit = index + 1;
                    worker.warn("worker", index.to_string());
                    if index == 0 {
                        started.send(()).unwrap();
                        wait_cancelled
                            .lock()
                            .unwrap()
                            .recv_timeout(timeout)
                            .unwrap();
                    } else {
                        wait_started.lock().unwrap().recv_timeout(timeout).unwrap();
                        token.cancel();
                        cancelled.send(()).unwrap();
                    }
                    worker.check_cancelled()
                },
                |item, edit| *item = edit,
            )
            .unwrap_err();
            assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
            assert_eq!(items, [1, 0, 0]);
            assert_eq!(context.diagnostics().len(), 1);
            assert_eq!(context.diagnostics()[0].message, "0");
        }
    }
}
