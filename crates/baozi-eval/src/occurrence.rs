use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt::Write;

use baozi_core::{CancellationToken, MeshId, MeshInstance, MeshInstanceId, NodeId, Scene};

use crate::{EvalError, ScenePose, check_cancelled, checkpoint};

#[derive(Clone, Copy)]
pub(crate) struct MeshPlacements<'a> {
    pub(crate) mesh: MeshId,
    pub(crate) instance: Option<(MeshInstanceId, &'a MeshInstance)>,
}

pub(crate) fn mesh_sources(scene: &Scene) -> impl Iterator<Item = MeshPlacements<'_>> {
    let unplaced = if scene.mesh_instances.is_empty() {
        scene.meshes.len()
    } else {
        0
    };
    scene
        .mesh_instances_iter()
        .map(|(id, instance)| MeshPlacements {
            mesh: instance.mesh,
            instance: Some((id, instance)),
        })
        .chain(
            scene
                .meshes_iter()
                .take(unplaced)
                .map(|(id, _)| MeshPlacements {
                    mesh: id,
                    instance: None,
                }),
        )
}

pub(crate) fn visible_sources<'a>(
    scene: &'a Scene,
    pose: Option<&'a ScenePose>,
    cancellation: Option<&'a CancellationToken>,
) -> impl Iterator<Item = Result<MeshPlacements<'a>, EvalError>> {
    mesh_sources(scene)
        .enumerate()
        .filter_map(move |(index, source)| {
            let visible = checkpoint(cancellation, index).and_then(|()| {
                if source.count() == 0 {
                    Ok(false)
                } else {
                    source.visible(scene, pose, cancellation)
                }
            });
            match visible {
                Ok(true) => Some(Ok(source)),
                Ok(false) => None,
                Err(error) => Some(Err(error)),
            }
        })
}

/// A visible mesh source as `(mesh, instance, placement_count)`.
pub type VisibleMeshSource = (MeshId, Option<MeshInstanceId>, usize);

/// Iterates over visible mesh sources in source order.
/// When the scene has no mesh instances, each authored mesh contributes one unplaced occurrence.
/// Pass a pose sampled from the same scene, or `None` to use authored visibility.
pub fn visible_mesh_placements<'a>(
    scene: &'a Scene,
    pose: Option<&'a ScenePose>,
    cancellation: Option<&'a CancellationToken>,
) -> Result<impl Iterator<Item = Result<VisibleMeshSource, EvalError>> + 'a, EvalError> {
    if let Some(pose) = pose {
        pose.check_scene_match(scene)?;
    }
    Ok(visible_sources(scene, pose, cancellation).map(|source| {
        let source = source?;
        Ok((
            source.mesh,
            source.instance.map(|(id, _)| id),
            source.count(),
        ))
    }))
}

impl MeshPlacements<'_> {
    pub(crate) fn count(self) -> usize {
        self.instance
            .and_then(|(_, instance)| instance.instance_transforms.as_ref())
            .map_or(1, Vec::len)
    }

    pub(crate) fn visible(
        self,
        scene: &Scene,
        pose: Option<&ScenePose>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<bool, EvalError> {
        for ancestor in self.ancestors(scene, cancellation) {
            let (id, node) = ancestor?;
            if !pose.map_or(node.visible, |pose| pose.local_visibility()[id.index()]) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn ancestors<'a, 'control>(
        self,
        scene: &'a Scene,
        cancellation: Option<&'control CancellationToken>,
    ) -> impl Iterator<Item = Result<(NodeId, &'a baozi_core::Node), EvalError>> + use<'a, 'control>
    {
        let mut next = self.instance.map(|(_, instance)| instance.node);
        let mut depth = 0;
        std::iter::from_fn(move || {
            let id = next.take()?;
            let result = checkpoint(cancellation, depth).and_then(|()| {
                if depth == scene.nodes.len() {
                    return Err(EvalError::InvalidData("cyclic mesh occurrence ancestry"));
                }
                let node = scene.node(id).ok_or(EvalError::InvalidData(
                    "mesh occurrence ancestry references an unknown node",
                ))?;
                next = node.parent;
                depth += 1;
                Ok((id, node))
            });
            Some(result)
        })
    }

    fn names<'a, 'control>(
        self,
        scene: &'a Scene,
        cancellation: Option<&'control CancellationToken>,
    ) -> impl Iterator<Item = Result<&'a str, EvalError>> + use<'a, 'control> {
        self.ancestors(scene, cancellation)
            .filter_map(|ancestor| match ancestor {
                Ok((_, node)) => node.name.as_deref().filter(|name| !name.is_empty()).map(Ok),
                Err(error) => Some(Err(error)),
            })
    }

    fn path<'a>(
        self,
        scene: &'a Scene,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Path<'a>, EvalError> {
        let mut names = self.names(scene, cancellation);
        let Some(leaf) = names.next().transpose()? else {
            return Ok(Path::Mesh(self.mesh.index()));
        };
        let Some(parent) = names.next().transpose()? else {
            return Ok(Path::Borrowed(leaf));
        };
        let length = names.try_fold(join_length(leaf.len(), parent.len())?, |len, name| {
            join_length(len, name?.len())
        })?;
        Ok(Path::Joined(length))
    }
}

fn join_length(left: usize, right: usize) -> Result<usize, EvalError> {
    left.checked_add(right)
        .and_then(|size| size.checked_add(1))
        .ok_or(EvalError::LimitExceeded("mesh occurrence label bytes"))
}

enum Path<'a> {
    Borrowed(&'a str),
    Joined(usize),
    Mesh(usize),
}

impl Path<'_> {
    fn owned_bytes(&self) -> usize {
        match *self {
            Self::Borrowed(_) => 0,
            Self::Joined(length) => length,
            Self::Mesh(id) => 5 + digits(id),
        }
    }
}

fn digits(value: usize) -> usize {
    value.checked_ilog10().map_or(1, |log| log as usize + 1)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct LabelBudget {
    pub(crate) occurrences: usize,
    paths: usize,
    path_bytes: usize,
}

impl LabelBudget {
    pub(crate) fn add(
        &mut self,
        scene: &Scene,
        source: MeshPlacements<'_>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        let limit = EvalError::LimitExceeded("mesh occurrence label bytes");
        self.occurrences = self.occurrences.checked_add(source.count()).ok_or(limit)?;
        self.paths += 1;
        self.path_bytes = self
            .path_bytes
            .checked_add(source.path(scene, cancellation)?.owned_bytes())
            .ok_or(EvalError::LimitExceeded("mesh occurrence label bytes"))?;
        Ok(())
    }

    pub(crate) fn bytes(self) -> Option<usize> {
        self.occurrences
            .checked_mul(size_of::<Row>())?
            .checked_add(self.paths.checked_mul(size_of::<Cow<'_, str>>())?)?
            .checked_add(self.path_bytes)
    }
}

struct Row {
    path: usize,
    source_index: usize,
    ordinal: usize,
}

pub(crate) struct Labels<'a> {
    paths: Vec<Cow<'a, str>>,
    rows: Vec<Row>,
}

impl<'a> Labels<'a> {
    pub(crate) fn build(
        scene: &'a Scene,
        pose: Option<&ScenePose>,
        budget: LabelBudget,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Self, EvalError> {
        check_cancelled(cancellation)?;
        let mut paths = Vec::new();
        let mut rows = Vec::new();
        paths.try_reserve_exact(budget.paths)?;
        rows.try_reserve_exact(budget.occurrences)?;
        for source in visible_sources(scene, pose, cancellation) {
            let source = source?;
            for placement in 0..source.count() {
                checkpoint(cancellation, placement)?;
                rows.push(Row {
                    path: paths.len(),
                    source_index: rows.len(),
                    ordinal: 0,
                });
            }
            paths.push(make_path(scene, source, cancellation)?);
        }
        rows.sort_unstable_by(|a, b| {
            let path_order = if a.path == b.path {
                Ordering::Equal
            } else {
                paths[a.path].cmp(&paths[b.path])
            };
            path_order.then_with(|| a.source_index.cmp(&b.source_index))
        });
        check_cancelled(cancellation)?;
        let mut first = 0;
        while first < rows.len() {
            checkpoint(cancellation, first)?;
            let path = paths[rows[first].path].as_ref();
            let mut end = first + 1;
            while end < rows.len()
                && (rows[end].path == rows[first].path || paths[rows[end].path] == path)
            {
                checkpoint(cancellation, end)?;
                end += 1;
            }
            if end - first > 1 {
                let mut ordinal = 0;
                for index in first..end {
                    loop {
                        ordinal += 1;
                        checkpoint(cancellation, ordinal)?;
                        // An authored path can already use a suffix such as `lid#1`.
                        let label = Label { path, ordinal };
                        if rows[end..]
                            .binary_search_by(|row| label.compare_path(&paths[row.path]))
                            .is_err()
                        {
                            break;
                        }
                    }
                    rows[index].ordinal = ordinal;
                }
            }
            first = end;
        }
        Ok(Self { paths, rows })
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = (usize, Label<'_>)> {
        self.rows.iter().map(|row| {
            (
                row.source_index,
                Label {
                    path: &self.paths[row.path],
                    ordinal: row.ordinal,
                },
            )
        })
    }
}

fn make_path<'a>(
    scene: &'a Scene,
    source: MeshPlacements<'_>,
    cancellation: Option<&CancellationToken>,
) -> Result<Cow<'a, str>, EvalError> {
    let path = source.path(scene, cancellation)?;
    match path {
        Path::Borrowed(name) => Ok(Cow::Borrowed(name)),
        Path::Joined(length) => {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(length)?;
            bytes.resize(length, b'/');
            // Traverse leaf to root and fill backward to keep one allocation per path.
            let mut end = length;
            for name in source.names(scene, cancellation) {
                let name = name?.as_bytes();
                let start = end - name.len();
                bytes[start..end].copy_from_slice(name);
                end = start.saturating_sub(1);
            }
            Ok(Cow::Owned(
                String::from_utf8(bytes).expect("UTF-8 path components"),
            ))
        }
        Path::Mesh(id) => {
            let mut text = String::new();
            text.try_reserve_exact(path.owned_bytes())?;
            write!(text, "mesh_{id}").expect("writing to String succeeds");
            Ok(Cow::Owned(text))
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Label<'a> {
    pub(crate) path: &'a str,
    pub(crate) ordinal: usize,
}

impl Label<'_> {
    pub(crate) fn len(self) -> usize {
        self.path.len()
            + if self.ordinal == 0 {
                0
            } else {
                1 + digits(self.ordinal)
            }
    }

    pub(crate) fn to_owned(self) -> Result<String, EvalError> {
        let mut text = String::new();
        text.try_reserve_exact(self.len())?;
        text.push_str(self.path);
        text.push_str(self.suffix(&mut [0; 21]));
        Ok(text)
    }

    pub(crate) fn suffix(self, buffer: &mut [u8; 21]) -> &str {
        if self.ordinal == 0 {
            return "";
        }
        let mut value = self.ordinal;
        let start = buffer.len() - digits(value) - 1;
        buffer[start] = b'#';
        for byte in buffer[start + 1..].iter_mut().rev() {
            *byte = b'0' + (value % 10) as u8;
            value /= 10;
        }
        std::str::from_utf8(&buffer[start..]).expect("ASCII ordinal")
    }

    fn compare_path(self, other: &str) -> Ordering {
        // Compare an existing path with the generated `path#ordinal` without allocating it.
        let prefix = self.path.len().min(other.len());
        other.as_bytes()[..prefix]
            .cmp(&self.path.as_bytes()[..prefix])
            .then_with(|| {
                if other.len() < self.path.len() {
                    Ordering::Less
                } else {
                    other.as_bytes()[prefix..].cmp(self.suffix(&mut [0; 21]).as_bytes())
                }
            })
    }
}
