use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};

use super::tree::{Port, Tree};
use super::unembeddable;

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) tangent: Vec3D,
    pub(super) u: Vec3D,
    pub(super) v: Vec3D,
}

impl Frame {
    fn canonical(tangent: Vec3D) -> Self {
        let reference = if tangent[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        Self::from_reference(tangent, reference).expect("non-parallel reference axis")
    }

    fn from_reference(tangent: Vec3D, reference: Vec3D) -> Option<Self> {
        let v = normalize(cross(tangent, reference))?;
        let u = cross(v, tangent);
        Some(Self { tangent, u, v })
    }

    fn transport(self, tangent: Vec3D) -> Self {
        let axis = cross(self.tangent, tangent);
        let sine = length(axis);
        let cosine = dot(self.tangent, tangent).clamp(-1.0, 1.0);
        let reference = if sine > 8.0 * f64::EPSILON {
            let axis = mul_scalar(axis, 1.0 / sine);
            add(
                add(
                    mul_scalar(self.u, cosine),
                    mul_scalar(cross(axis, self.u), sine),
                ),
                mul_scalar(axis, dot(axis, self.u) * (1.0 - cosine)),
            )
        } else {
            // At the antipode, keep u and turn by a half revolution about it.
            self.u
        };
        Self::from_reference(tangent, reference).unwrap_or_else(|| Self::canonical(tangent))
    }

    pub(super) fn reversed(self) -> Self {
        Self {
            tangent: mul_scalar(self.tangent, -1.0),
            v: mul_scalar(self.v, -1.0),
            ..self
        }
    }

    pub(super) fn rolled(self, degrees: f64) -> Self {
        let (sin, cos) = (degrees % 360.0).to_radians().sin_cos();
        Self {
            u: add(mul_scalar(self.u, cos), mul_scalar(self.v, sin)),
            v: add(mul_scalar(self.v, cos), mul_scalar(self.u, -sin)),
            ..self
        }
    }
}

pub(super) struct Layout {
    pub(super) joints: Vec<Frame>,
    pub(super) bones: Vec<Frame>,
    pub(super) insets: Vec<[f64; 2]>,
}

impl Layout {
    pub(super) fn new(
        tree: &Tree<'_>,
        samples: &[[f64; 2]],
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let root = tree.order[0];
        let count = tree.joints.len();
        let first_child = tree.joints[root].children[0];
        let seed_child = tree.joints[root]
            .children
            .iter()
            .copied()
            .min_by(|&a, &b| {
                tree.bone(a).tangent[0]
                    .abs()
                    .total_cmp(&tree.bone(b).tangent[0].abs())
            })
            .expect("root has at least one child");
        let initial = Frame::canonical(tree.bone(seed_child).tangent);
        let mut layout = Self {
            joints: vec![initial; count],
            bones: vec![initial; count],
            insets: vec![[0.0; 2]; count],
        };

        for &index in &tree.order {
            control.check()?;
            let joint = &tree.joints[index];
            let incoming = layout.bones[index];
            let frame = if joint.valence() == 2 {
                let [a, b] = if let Some(bone) = joint.incoming {
                    [bone.parent, joint.children[0]]
                } else {
                    [joint.children[0], joint.children[1]]
                };
                let from = joint.incoming.map_or_else(
                    || mul_scalar(tree.bone(a).tangent, -1.0),
                    |bone| bone.tangent,
                );
                let to = tree.bone(b).tangent;
                let bisector = normalize(add(from, to))
                    .filter(|&tangent| dot(tangent, from) > 0.0 && dot(tangent, to) > 0.0)
                    .ok_or_else(|| {
                        unembeddable(format!(
                            "elbow {:?} has reversing ports toward {:?} and {:?}",
                            tree.id(index),
                            tree.id(a),
                            tree.id(b)
                        ))
                    })?;
                if index == root {
                    Frame::canonical(bisector)
                } else {
                    incoming.transport(bisector)
                }
            } else {
                incoming
            };
            layout.joints[index] = frame;
            for &child in &joint.children {
                control.check()?;
                let frame = if index == root && joint.valence() == 2 && child == first_child {
                    frame.reversed()
                } else {
                    frame
                };
                layout.bones[child] = frame.transport(tree.bone(child).tangent);
            }
        }

        for &index in &tree.order {
            control.check()?;
            if tree.joints[index].valence() >= 3 {
                let inset = layout.junction_inset(index, tree, samples, control)?;
                for port in tree.ports(index) {
                    control.check()?;
                    layout.insets[port.bone][port.end] = inset;
                }
            }
        }
        for &child in &tree.order[1..] {
            control.check()?;
            let bone = tree.bone(child);
            let [start, finish] = layout.insets[child];
            if start + finish >= bone.length {
                return Err(unembeddable(format!(
                    "bone {:?} -> {:?} is too short for its port insets ({start} + {finish} m for {} m)",
                    tree.id(bone.parent),
                    tree.id(child),
                    bone.length
                )));
            }
        }
        Ok(layout)
    }

    pub(super) fn port_frame(&self, port: Port, roll_deg: f64) -> Frame {
        let frame = self.bones[port.bone].rolled(roll_deg);
        if port.end == 0 {
            frame
        } else {
            frame.reversed()
        }
    }

    fn junction_inset(
        &self,
        index: usize,
        tree: &Tree<'_>,
        samples: &[[f64; 2]],
        control: CsgControl<'_>,
    ) -> Result<f64, ModelError> {
        let node = tree.joints[index].node;
        let mut inset = node.radius[0].max(node.radius[1]);
        for port in tree.ports(index) {
            let outward = port.direction(tree);
            for other in tree.ports(index) {
                control.check()?;
                if port.bone == other.bone {
                    continue;
                }
                let neighbor = other.neighbor(tree);
                let other_radius = tree.joints[neighbor].node.radius;
                let other_frame = self.port_frame(other, node.roll_deg);
                let difference = sub(outward, other_frame.tangent);
                let separation = 0.5 * dot(difference, difference);
                let ambiguous = || {
                    unembeddable(format!(
                        "junction {:?} cannot separate ports toward {:?} and {:?}",
                        node.id,
                        tree.id(port.neighbor(tree)),
                        tree.id(neighbor)
                    ))
                };
                if separation == 0.0 {
                    return Err(ambiguous());
                }
                let projection = [dot(outward, other_frame.u), dot(outward, other_frame.v)];
                // With a common inset s, the center separation along the port normal
                // is s * (1 - cos(angle)). Each sampled offset grows linearly with s.
                for &[cos, sin] in samples {
                    let [x, y] = [projection[0] * cos, projection[1] * sin];
                    let initial = x * node.radius[0] + y * node.radius[1];
                    if initial > 0.0 {
                        let change = x * (other_radius[0] - node.radius[0])
                            + y * (other_radius[1] - node.radius[1]);
                        let rate = separation - change / tree.bone(other.bone).length;
                        // Leave clearance for representable, exactly planar rings.
                        let required = 1.01 * initial / rate;
                        if rate <= 0.0 || !required.is_finite() {
                            return Err(ambiguous());
                        }
                        inset = inset.max(required);
                    }
                }
            }
        }
        Ok(inset)
    }
}
