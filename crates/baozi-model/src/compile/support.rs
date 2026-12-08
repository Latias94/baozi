use baozi_core::{FrontFaceWinding, Handedness};

use super::{Evaluated, Evaluator, Placement, Shape};
use crate::budget::overflow;
use crate::error::ModelError;
use crate::external::scene_space_matrix;
use crate::lower::transpose;
use crate::math::{IDENTITY, Mat4D, Vec3D, det3, mul, transform_point};
use crate::mating::{SupportNormal, active_instance, mating_visibility, visit_triangles};
use crate::mesh::FaceId;

impl Evaluator<'_, '_> {
    pub(super) fn support_normal(
        &mut self,
        target: &Evaluated,
        point: Vec3D,
        preferred: Vec3D,
    ) -> Result<Vec3D, ModelError> {
        let mut probe = SupportNormal::new(point, preferred);
        self.probe_shape(target, &IDENTITY, &mut probe, 1)?;
        Ok(probe.normal())
    }

    fn probe_shape(
        &mut self,
        target: &Evaluated,
        parent: &Mat4D,
        probe: &mut SupportNormal,
        depth: usize,
    ) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        self.ledger.charge_work(1)?;
        let mat = mul(parent, &target.mat);
        match &target.shape {
            Shape::Polygon(mesh, (_, triangles)) => {
                self.ledger.charge_work(*triangles)?;
                self.ledger
                    .charge_buffer(*triangles, size_of::<[crate::mesh::Corner; 3]>())?;
                for (index, _) in mesh.faces.iter().enumerate() {
                    self.control.check()?;
                    let face = FaceId(u32::try_from(index).map_err(|_| overflow())?);
                    for corners in mesh.triangulated_corners(face)? {
                        let mut points = corners
                            .map(|v| transform_point(&mat, mesh.positions[v.vertex.0 as usize]));
                        if det3(&mat) < 0.0 {
                            points.swap(1, 2);
                        }
                        probe.consider(points);
                    }
                }
            }
            Shape::Solid(solid) => {
                solid.visit_raw_triangles(&mat, &mut self.ledger, self.control, |points| {
                    probe.consider(points);
                })?;
            }
            Shape::Group(children) => self.probe_children(children, &mat, probe, depth + 1)?,
            Shape::External(external) => {
                let scene = &external.scene;
                let visible = mating_visibility(scene, &mut self.ledger, self.control)?;
                self.ledger
                    .charge_buffer(scene.nodes.len(), 3 * size_of::<Mat4D>())?;
                self.ledger.charge_work(scene.nodes.len())?;
                let world = scene.compute_world_transforms_f64();
                let basis = mul(&mat, &scene_space_matrix(scene.space)?);
                let reverse = (scene.space.handedness == Some(Handedness::LeftHanded))
                    ^ (scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise));
                self.ledger.charge_work(scene.mesh_instances.len())?;
                for (id, instance) in scene.mesh_instances_iter() {
                    self.control.check()?;
                    if !instance.collision_role.is_structural_mass()
                        || !active_instance(instance, &visible)
                    {
                        continue;
                    }
                    for placement in scene.instance_transforms_f64(id, &world) {
                        self.control.check()?;
                        let local = transpose(&placement);
                        let transform = mul(&basis, &local);
                        for primitive in &scene[instance.mesh].primitives {
                            visit_triangles(
                                primitive,
                                &transform,
                                reverse,
                                &mut self.ledger,
                                self.control,
                                |points, _| {
                                    probe.consider(points);
                                    Ok(())
                                },
                            )?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn probe_children(
        &mut self,
        children: &[Placement],
        parent: &Mat4D,
        probe: &mut SupportNormal,
        depth: usize,
    ) -> Result<(), ModelError> {
        for child in children {
            let matrix = mul(parent, &child.mat);
            self.probe_shape(&child.value, &matrix, probe, depth)?;
            self.probe_children(&child.children, &matrix, probe, depth + 1)?;
        }
        Ok(())
    }
}
