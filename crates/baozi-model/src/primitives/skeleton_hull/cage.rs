use std::cmp::Ordering::{Equal, Greater};
use std::f64::consts::FRAC_1_SQRT_2;

use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, TagId, TagInterner};
use crate::math::{Vec3D, add, is_finite, mul_scalar};
use crate::mesh::{Corner, EdgeId, Face, FaceId, PolyMesh, VertId};
use crate::ops::{planar_face, quad_triangles};

use super::frames::{Frame, Layout};
use super::junction::junction_shell;
use super::rings::{Alignment, Ring};
use super::tree::Tree;
use super::{HullCapStyle, Plan, unembeddable};

pub(super) const NODE_TAG_PREFIX: &str = "skeleton_node:";

pub(super) type Tessellation = (FaceId, [[u32; 3]; 2]);

pub(super) struct Cage<'a, 'control> {
    positions: Vec<Vec3D>,
    faces: Vec<Face>,
    tessellations: Vec<Tessellation>,
    tags: TagInterner,
    samples: &'a [[f64; 2]],
    control: CsgControl<'control>,
}

impl<'a, 'control> Cage<'a, 'control> {
    pub(super) fn build(
        tree: &Tree<'_>,
        layout: &Layout,
        plan: &Plan,
        samples: &'a [[f64; 2]],
        cap_style: HullCapStyle,
        control: CsgControl<'control>,
    ) -> Result<PolyMesh, ModelError> {
        let mut cage = Self {
            positions: Vec::with_capacity(plan.vertices),
            faces: Vec::with_capacity(plan.faces),
            tessellations: Vec::with_capacity(plan.quads),
            tags: TagInterner::default(),
            samples,
            control,
        };
        let bone_tag = cage.tags.intern("bone");
        let junction_tag = cage.tags.intern("junction");
        let tip_tag = cage.tags.intern("tip");
        let mut tags = Vec::with_capacity(tree.joints.len());
        let mut ends = vec![[None; 2]; tree.joints.len()];
        for joint in &tree.joints {
            control.check()?;
            tags.push(
                cage.tags
                    .intern(format!("{NODE_TAG_PREFIX}{}", joint.node.id)),
            );
        }

        for &index in &tree.order {
            control.check()?;
            let joint = &tree.joints[index];
            let node = joint.node;
            if joint.valence() >= 3 {
                cage.junction(tree, layout, index, [junction_tag, tags[index]], &mut ends)?;
            } else {
                let frame = layout.joints[index].rolled(node.roll_deg);
                let error =
                    |message: &str| unembeddable(format!("node {:?} ring: {message}", node.id));
                let ring = cage.ring(node.position, node.radius, frame, error)?;
                for (i, port) in tree.ports(index).enumerate() {
                    let reverse = joint.incoming.is_none() && joint.valence() == 2 && i == 0;
                    ends[port.bone][port.end] = Some(if reverse { ring.reversed() } else { ring });
                }
                if joint.valence() == 1 {
                    let port = tree.ports(index).next().expect("tip has one port");
                    let (ring, frame) = if port.end == 0 {
                        (ring.reversed(), frame.reversed())
                    } else {
                        (ring, frame)
                    };
                    let error = |message: &str| {
                        unembeddable(format!(
                            "tip {:?} on bone toward {:?}: {message}",
                            node.id,
                            tree.id(port.neighbor(tree))
                        ))
                    };
                    cage.cap(
                        ring,
                        frame,
                        node.radius,
                        cap_style,
                        [tip_tag, tags[index]],
                        error,
                    )?;
                }
            }
        }

        for &child in &tree.order[1..] {
            control.check()?;
            let bone = tree.bone(child);
            let error = |message: &str| {
                unembeddable(format!(
                    "bone {:?} -> {:?}: {message}",
                    tree.id(bone.parent),
                    tree.id(child)
                ))
            };
            cage.strip(
                ends[child].map(|ring| ring.expect("each bone endpoint has a ring")),
                bone.tangent,
                &[bone_tag, tags[bone.parent], tags[child]],
                error,
            )?;
        }
        cage.finish(junction_tag)
    }

    fn ring(
        &mut self,
        center: Vec3D,
        radius: [f64; 2],
        frame: Frame,
        error: impl Fn(&str) -> ModelError,
    ) -> Result<Ring, ModelError> {
        Ring::append(
            &mut self.positions,
            center,
            radius,
            frame,
            self.samples,
            self.control,
            error,
        )
    }

    fn junction(
        &mut self,
        tree: &Tree<'_>,
        layout: &Layout,
        index: usize,
        tags: [TagId; 2],
        ends: &mut [[Option<Ring>; 2]],
    ) -> Result<(), ModelError> {
        let node = tree.joints[index].node;
        let start = self.positions.len();
        for port in tree.ports(index) {
            self.control.check()?;
            let other = tree.joints[port.neighbor(tree)].node;
            let frame = layout.port_frame(port, node.roll_deg);
            let inset = layout.insets[port.bone][port.end];
            let t = inset / tree.bone(port.bone).length;
            let radius = std::array::from_fn(|i| node.radius[i] * (1.0 - t) + other.radius[i] * t);
            let center = add(node.position, mul_scalar(frame.tangent, inset));
            let ring = self.ring(center, radius, frame, |message| {
                unembeddable(format!(
                    "junction {:?} port toward {:?}: {message}",
                    node.id, other.id
                ))
            })?;
            ends[port.bone][port.end] = Some(if port.end == 0 { ring } else { ring.reversed() });
        }
        let shell = junction_shell(
            &self.positions[start..],
            self.samples.len(),
            tree,
            index,
            self.control,
        )?;
        let uv = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        for triangle in shell {
            self.control.check()?;
            self.face(
                triangle.map(|vertex| start + vertex).into_iter().zip(uv),
                &tags,
            );
        }
        Ok(())
    }

    fn strip(
        &mut self,
        [a, b]: [Ring; 2],
        tangent: Vec3D,
        tags: &[TagId],
        error: impl Fn(&str) -> ModelError,
    ) -> Result<(), ModelError> {
        let segments = self.samples.len();
        let alignment = Alignment::new(
            &self.positions,
            [a, b],
            tangent,
            segments,
            self.control,
            &error,
        )?;
        for i in 0..segments {
            self.control.check()?;
            let next = (i + 1) % segments;
            let j = (i + alignment.shift) % segments;
            let next_j = (j + 1) % segments;
            let vertices = [
                a.index(i, segments),
                a.index(next, segments),
                b.index(next_j, segments),
                b.index(j, segments),
            ];
            let normal = alignment.outward(i, next, next_j, j);
            let triangles = quad_triangles(vertices.map(|v| self.positions[v]), normal)
                .ok_or_else(|| error(&format!("quad at ring edge {i} is flipped or collapsed")))?;
            self.tessellations
                .push((FaceId(self.faces.len() as u32), triangles));
            let [u0, u1] = [i, i + 1].map(|i| i as f32 / segments as f32);
            let uv = [[u0, 0.0], [u1, 0.0], [u1, 1.0], [u0, 1.0]];
            self.face(vertices.into_iter().zip(uv), tags);
        }
        Ok(())
    }

    fn cap(
        &mut self,
        ring: Ring,
        frame: Frame,
        radius: [f64; 2],
        style: HullCapStyle,
        tags: [TagId; 2],
        error: impl Fn(&str) -> ModelError,
    ) -> Result<(), ModelError> {
        let samples = self.samples;
        let segments = samples.len();
        let uv = |i: usize| samples[i].map(|component| (0.5 + 0.5 * component) as f32);
        match style {
            HullCapStyle::Flat => self.face(
                (0..segments).map(|i| (ring.index(i, segments), uv(i))),
                &tags,
            ),
            HullCapStyle::Domed => {
                let height = radius[0].min(radius[1]);
                let upper = self.ring(
                    add(
                        ring.center,
                        mul_scalar(frame.tangent, height * FRAC_1_SQRT_2),
                    ),
                    radius.map(|r| r * FRAC_1_SQRT_2),
                    frame,
                    &error,
                )?;
                self.strip([ring, upper], frame.tangent, &tags, &error)?;
                let tip = add(ring.center, mul_scalar(frame.tangent, height));
                if !is_finite(tip) {
                    return Err(error("dome pole exceeds finite coordinate range"));
                }
                let plane = std::array::from_fn(|i| self.positions[upper.start + i]);
                if PolyMesh::sweep_orientation(plane, tip) != Greater {
                    return Err(error("dome pole collapses onto or behind its last ring"));
                }
                let pole = self.positions.len();
                self.positions.push(tip);
                for i in 0..segments {
                    self.control.check()?;
                    let next = (i + 1) % segments;
                    self.face(
                        [
                            (upper.index(i, segments), uv(i)),
                            (upper.index(next, segments), uv(next)),
                            (pole, [0.5; 2]),
                        ],
                        &tags,
                    );
                }
            }
        }
        Ok(())
    }

    fn face(&mut self, corners: impl IntoIterator<Item = (usize, [f32; 2])>, tags: &[TagId]) {
        self.faces.push(Face {
            corners: corners
                .into_iter()
                .map(|(vertex, uv0)| Corner {
                    vertex: VertId(vertex as u32),
                    uv0,
                })
                .collect(),
            meta: FaceMeta {
                smoothing_group: 1,
                tags: tags.to_vec(),
                ..FaceMeta::default()
            },
        });
    }

    fn finish(self, junction_tag: TagId) -> Result<PolyMesh, ModelError> {
        let mut mesh =
            PolyMesh::new_with_control(self.positions, self.faces, self.tags, self.control)?;
        for (id, triangles) in self.tessellations {
            self.control.check()?;
            let plane =
                planar_face(&mesh, id, self.control).map_err(|e| with_face_context(e, &mesh))?;
            if plane.is_none() {
                mesh.set_face_tessellation(id, triangles.into())?;
            }
        }
        // Hide coplanar junction triangulation diagonals from edge selectors.
        for index in 0..mesh.edges().len() {
            self.control.check()?;
            let [a, b] = mesh.edges()[index].vertices;
            let Some([first, second]) = mesh.edge_half_edges(EdgeId(index as u32)) else {
                continue;
            };
            let [left, right] = [first, second]
                .map(|id| &mesh.faces[mesh.half_edges()[id.0 as usize].face.0 as usize]);
            if left.meta.tags.first() == Some(&junction_tag) && left.meta.tags == right.meta.tags {
                let plane =
                    std::array::from_fn(|i| mesh.positions[left.corners[i].vertex.0 as usize]);
                let opposite = right
                    .corners
                    .iter()
                    .find(|c| c.vertex != a && c.vertex != b)
                    .expect("triangle opposite corner");
                if PolyMesh::sweep_orientation(plane, mesh.positions[opposite.vertex.0 as usize])
                    == Equal
                {
                    mesh.mark_construction_edge(a, b);
                }
            }
        }
        Ok(mesh)
    }
}

pub(super) fn with_face_context(mut error: ModelError, mesh: &PolyMesh) -> ModelError {
    if error.kind != ModelErrorKind::NonManifoldInput {
        return error;
    }
    // The surface validator reports logical face IDs in its diagnostics.
    if let Some((a, b)) = error
        .message
        .strip_prefix("triangles of faces ")
        .and_then(|text| text.split_once(" and "))
        .and_then(|(a, rest)| rest.split_once(" intersect ").map(|(b, _)| (a, b)))
        .and_then(|(a, b)| face_label(mesh, a).zip(face_label(mesh, b)))
    {
        error.message = format!(
            "skeleton_hull collision between {a} and {b}: {}",
            error.message
        );
    } else if let Some(label) = error
        .message
        .strip_prefix("face ")
        .and_then(|text| text.split([' ', ':']).next())
        .and_then(|id| face_label(mesh, id))
    {
        error.message = format!("skeleton_hull {label}: {}", error.message);
    }
    error
}

fn face_label(mesh: &PolyMesh, index: &str) -> Option<String> {
    let face = mesh.faces.get(index.parse::<usize>().ok()?)?;
    let tags = &face.meta.tags;
    let tag = |i: usize| mesh.tags.resolve(*tags.get(i)?);
    let node = |i| tag(i)?.strip_prefix(NODE_TAG_PREFIX);
    let (role, first) = (tag(0)?, node(1)?);
    Some(if let Some(second) = node(2) {
        format!("{role} {first:?} -> {second:?}")
    } else {
        format!("{role} {first:?}")
    })
}
