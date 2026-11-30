use baozi_core::{LogicalMesh, Scene};
use baozi_import::{CancellationToken, ImportError};

use super::MeshProjection;
use crate::geometry::Prepared;

pub(super) trait ProjectionQueue<'tree> {
    fn admit(
        &mut self,
        _scene: &mut Scene,
        _projections: &mut [MeshProjection],
    ) -> Result<bool, ImportError> {
        Ok(false)
    }

    fn submit(
        &mut self,
        work: Prepared<'tree>,
        mesh: &mut LogicalMesh,
        projection: &mut MeshProjection,
        token: &CancellationToken,
    ) -> Result<(), ImportError> {
        work.fill(&mut mesh.primitives, &projection.control_points, token)
    }

    fn finish(
        &mut self,
        _scene: &mut Scene,
        _projections: &mut [MeshProjection],
    ) -> Result<(), ImportError> {
        Ok(())
    }
}

pub(super) struct Serial;
impl ProjectionQueue<'_> for Serial {}

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
pub(super) use parallel::Host;

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
mod parallel {
    use std::{
        mem,
        sync::mpsc::{Receiver, TryRecvError, sync_channel},
    };

    use baozi_core::{MeshId, Primitive};
    use rayon::{ScopeFifo, Yield};

    use super::{
        CancellationToken, ImportError, LogicalMesh, MeshProjection, Prepared, ProjectionQueue,
        Scene,
    };

    const MAX_PENDING: usize = 8;

    pub(in crate::scene) struct Host<'scope, 'host> {
        scope: &'host ScopeFifo<'scope>,
        pending: [Option<Pending>; MAX_PENDING],
        head: usize,
        count: usize,
        width: usize,
    }

    struct Pending {
        mesh: MeshId,
        receiver: Receiver<Result<Projected, ImportError>>,
    }

    struct Projected {
        primitives: Vec<Primitive>,
        control_points: Vec<Vec<u32>>,
    }

    impl<'scope, 'host> Host<'scope, 'host> {
        pub(in crate::scene) fn new(scope: &'host ScopeFifo<'scope>, workers: usize) -> Self {
            Self {
                scope,
                pending: std::array::from_fn(|_| None),
                head: 0,
                count: 0,
                width: workers.min(MAX_PENDING),
            }
        }

        fn drain(
            &mut self,
            keep: usize,
            scene: &mut Scene,
            projections: &mut [MeshProjection],
        ) -> Result<(), ImportError> {
            while self.count != 0 {
                let pending = self.pending[self.head].as_ref().expect("pending mesh slot");
                let projected = match pending.receiver.try_recv() {
                    Ok(result) => result?,
                    Err(TryRecvError::Empty) if self.count <= keep => break,
                    Err(TryRecvError::Empty) => wait(&pending.receiver)?,
                    Err(TryRecvError::Disconnected) => {
                        unreachable!("mesh projection worker stopped")
                    }
                };
                scene[pending.mesh].primitives = projected.primitives;
                projections[pending.mesh.index()].control_points = projected.control_points;
                self.pending[self.head] = None;
                self.head = (self.head + 1) % self.width;
                self.count -= 1;
            }
            Ok(())
        }
    }

    impl<'tree: 'scope, 'scope> ProjectionQueue<'tree> for Host<'scope, '_> {
        fn admit(
            &mut self,
            scene: &mut Scene,
            projections: &mut [MeshProjection],
        ) -> Result<bool, ImportError> {
            self.drain(self.width - 1, scene, projections)?;
            Ok(true)
        }

        fn submit(
            &mut self,
            work: Prepared<'tree>,
            mesh: &mut LogicalMesh,
            projection: &mut MeshProjection,
            token: &CancellationToken,
        ) -> Result<(), ImportError> {
            let mut primitives = mem::take(&mut mesh.primitives);
            let control_points = mem::take(&mut projection.control_points);
            let token = token.clone();
            let (sender, receiver) = sync_channel(1);
            self.scope.spawn_fifo(move |_| {
                let result = work.fill(&mut primitives, &control_points, &token);
                drop(work);
                let _ = sender.send(result.map(|()| Projected {
                    primitives,
                    control_points,
                }));
            });
            self.pending[(self.head + self.count) % self.width] = Some(Pending {
                mesh: projection.mesh,
                receiver,
            });
            self.count += 1;
            Ok(())
        }

        fn finish(
            &mut self,
            scene: &mut Scene,
            projections: &mut [MeshProjection],
        ) -> Result<(), ImportError> {
            self.drain(0, scene, projections)
        }
    }

    fn wait(receiver: &Receiver<Result<Projected, ImportError>>) -> Result<Projected, ImportError> {
        loop {
            match rayon::yield_now() {
                None => return receiver.recv().expect("mesh projection worker stopped"),
                Some(Yield::Executed) => {}
                Some(Yield::Idle) => std::thread::yield_now(),
            }
            match receiver.try_recv() {
                Ok(result) => return result,
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => unreachable!("mesh projection worker stopped"),
            }
        }
    }
}
