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
    _workers: usize,
    prepare: impl Fn(usize, &T, &mut PassContext<'_>, &mut Edit) -> Result<(), PostProcessError> + Sync,
    apply: impl Fn(&mut T, Edit),
) -> Result<(), PostProcessError> {
    let items = items.enumerate();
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
                        (edit, worker.into_diagnostics(), status)
                    })
                    .collect_into_vec(&mut edits);
            });
            for ((_, item), (edit, diagnostics, status)) in batch.drain(..).zip(edits.drain(..)) {
                apply(item, edit);
                context.merge_diagnostics(diagnostics);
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
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };

    use super::*;
    use crate::{CancellationToken, PostProcessErrorKind};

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
    fn active_workers_observe_cancellation_and_only_commit_the_serial_prefix() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        for use_token in [true, false] {
            let token = CancellationToken::new();
            let flag = AtomicBool::new(false);
            let mut context = PassContext::new(Some(&flag))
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
                        if use_token {
                            token.cancel();
                        } else {
                            flag.store(true, Ordering::Relaxed);
                        }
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
