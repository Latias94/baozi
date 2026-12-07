use std::collections::{HashMap, hash_map::Entry};

use crate::{ExportContext, ExportError};

const PREAMBLE_BYTES: usize = 84;
const FACET_BYTES: usize = 50;
type Facet = [u8; FACET_BYTES];
type Vertex = [u32; 3];
pub(super) type Point = [f64; 3];

pub(super) struct Source {
    pub(super) primitive: usize,
    pub(super) facets: u32,
}

pub(super) struct Shell {
    pub(super) bytes: Vec<u8>,
    pub(super) sources: Vec<Source>,
    facet_count: u32,
}

impl Shell {
    fn from_primitive(primitive: usize, bytes: Vec<u8>) -> Self {
        let facet_count = u32::from_le_bytes(bytes[80..PREAMBLE_BYTES].try_into().unwrap());
        Self {
            bytes,
            sources: vec![Source {
                primitive,
                facets: facet_count,
            }],
            facet_count,
        }
    }

    fn empty(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes[..PREAMBLE_BYTES].to_vec(),
            sources: Vec::new(),
            facet_count: 0,
        }
    }

    fn push(&mut self, primitive: usize, facet: &Facet) -> Result<(), ExportError> {
        self.facet_count = self
            .facet_count
            .checked_add(1)
            .ok_or_else(|| ExportError::invalid_data("binary STL facet count exceeds u32"))?;
        self.bytes
            .try_reserve(FACET_BYTES)
            .map_err(|_| ExportError::invalid_data("could not reserve merged STL facets"))?;
        self.bytes.extend_from_slice(facet);
        if let Some(source) = self.sources.last_mut().filter(|s| s.primitive == primitive) {
            source.facets += 1;
        } else {
            self.sources.push(Source {
                primitive,
                facets: 1,
            });
        }
        Ok(())
    }
}

/// Reassembles closed shells from the exact vertices encoded for a single placement.
pub(super) fn join_fragments(
    payloads: Vec<Vec<u8>>,
    ctx: &ExportContext<'_>,
) -> Result<Vec<Shell>, ExportError> {
    if payloads.len() <= 1 {
        return Ok(payloads
            .into_iter()
            .map(|bytes| Shell::from_primitive(0, bytes))
            .collect());
    }

    let mut open = MeshTopology::default();
    let mut fragment_ids = Vec::with_capacity(payloads.len());
    for bytes in &payloads {
        let faces = facets(bytes);
        let mut primitive = MeshTopology::default();
        for face in faces {
            ctx.check_cancelled()?;
            primitive.push(face);
        }
        // A primitive can contain both closed components and open fragments. Closed components
        // retain their material and stay independent even when a proxy touches them exactly.
        let mut ids = primitive.closed_components(ctx)?;
        for (facet, id) in faces.iter().zip(&mut ids) {
            ctx.check_cancelled()?;
            *id = id.is_none().then(|| open.push(facet));
        }
        fragment_ids.push(ids);
    }

    let closed = open.closed_components(ctx)?;
    let mut volumes = HashMap::new();
    for (bytes, ids) in payloads.iter().zip(&mut fragment_ids) {
        for (facet, id) in facets(bytes).iter().zip(ids) {
            ctx.check_cancelled()?;
            *id = id.and_then(|facet_id| closed[facet_id]);
            if let Some(shell) = *id {
                let [a, b, c] = facet_points(facet);
                let (anchor, volume) = volumes.entry(shell).or_insert((a, 0.0));
                *volume += dot(sub(a, *anchor), cross(sub(b, a), sub(c, a)));
            }
        }
    }

    let mut shells = Vec::new();
    let mut joined = HashMap::new();
    for (primitive, (bytes, mut ids)) in payloads.into_iter().zip(fragment_ids).enumerate() {
        let mut has_joined_shell = false;
        for id in &mut ids {
            ctx.check_cancelled()?;
            *id = id.filter(|id| volumes[id].1 != 0.0);
            has_joined_shell |= id.is_some();
        }
        if !has_joined_shell {
            shells.push(Shell::from_primitive(primitive, bytes));
            continue;
        }
        let mut remainder = None;
        for (facet, id) in facets(&bytes).iter().zip(ids) {
            ctx.check_cancelled()?;
            let start = || {
                let index = shells.len();
                shells.push(Shell::empty(&bytes));
                index
            };
            let index = match id {
                Some(id) => *joined.entry(id).or_insert_with(start),
                None => *remainder.get_or_insert_with(start),
            };
            shells[index].push(primitive, facet)?;
        }
    }
    for shell in &mut shells {
        ctx.check_cancelled()?;
        shell.bytes[80..PREAMBLE_BYTES].copy_from_slice(&shell.facet_count.to_le_bytes());
    }
    Ok(shells)
}

#[derive(Default)]
struct MeshTopology {
    edges: HashMap<[Vertex; 2], (usize, EdgeUse)>,
    parents: Vec<usize>,
    valid: Vec<bool>,
}

#[derive(PartialEq, Eq)]
enum EdgeUse {
    Single(bool),
    Paired,
    Invalid,
}

impl MeshTopology {
    fn push(&mut self, facet: &Facet) -> usize {
        let face = self.parents.len();
        self.parents.push(face);
        // The sidecar encoder writes a zero geometric normal for degenerate facets.
        let valid = facet[..12] != [0; 12];
        self.valid.push(valid);
        if valid {
            let [a, b, c] = facet_points(facet).map(vertex_key);
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let forward = from < to;
                let key = if forward { [from, to] } else { [to, from] };
                match self.edges.entry(key) {
                    Entry::Vacant(edge) => {
                        edge.insert((face, EdgeUse::Single(forward)));
                    }
                    Entry::Occupied(mut edge) => {
                        let (other, usage) = edge.get_mut();
                        let this_root = root(&mut self.parents, face);
                        let other_root = root(&mut self.parents, *other);
                        self.parents[this_root] = other_root;
                        *usage = if *usage == EdgeUse::Single(!forward) {
                            EdgeUse::Paired
                        } else {
                            EdgeUse::Invalid
                        };
                    }
                }
            }
        }
        face
    }

    fn closed_components(
        mut self,
        ctx: &ExportContext<'_>,
    ) -> Result<Vec<Option<usize>>, ExportError> {
        for (face, usage) in self.edges.into_values() {
            ctx.check_cancelled()?;
            if usage != EdgeUse::Paired {
                self.valid[root(&mut self.parents, face)] = false;
            }
        }
        (0..self.parents.len())
            .map(|face| {
                ctx.check_cancelled()?;
                let root = root(&mut self.parents, face);
                Ok(self.valid[root].then_some(root))
            })
            .collect()
    }
}

pub(super) fn root(parents: &mut [usize], mut node: usize) -> usize {
    while node != parents[node] {
        parents[node] = parents[parents[node]];
        node = parents[node];
    }
    node
}

pub(super) fn facets(bytes: &[u8]) -> &[Facet] {
    bytes[PREAMBLE_BYTES..].as_chunks::<FACET_BYTES>().0
}

pub(super) fn facet_points(facet: &Facet) -> [Point; 3] {
    let positions = facet[12..48].as_chunks::<4>().0;
    std::array::from_fn(|i| {
        std::array::from_fn(|j| f64::from(f32::from_le_bytes(positions[3 * i + j])))
    })
}

pub(super) fn vertex_key(point: Point) -> Vertex {
    point.map(|value| {
        if value == 0.0 {
            0
        } else {
            (value as f32).to_bits()
        }
    })
}

pub(super) fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(super) fn dot([ax, ay, az]: Point, [bx, by, bz]: Point) -> f64 {
    ax * bx + ay * by + az * bz
}

pub(super) fn cross([ax, ay, az]: Point, [bx, by, bz]: Point) -> Point {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}
