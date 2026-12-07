use baozi_core::Scene;
use baozi_export::{ExportContext, ExportError};

#[derive(Clone, Copy, Default)]
pub(crate) struct MeshUsage {
    pub(super) placed: bool,
    pub(super) rigid: bool,
    pub(super) skinned: bool,
}

impl MeshUsage {
    pub(crate) fn is_visual(self) -> bool {
        // A collision-only mesh is placed, so it does not take the loose mesh export path.
        !self.placed || self.rigid || self.skinned
    }
}

pub(crate) fn mesh_usage(
    scene: &Scene,
    ctx: &ExportContext<'_>,
) -> Result<Vec<MeshUsage>, ExportError> {
    let mut usage = vec![MeshUsage::default(); scene.meshes.len()];
    for instance in &scene.mesh_instances {
        ctx.check_cancelled()?;
        let entry = &mut usage[instance.mesh.index()];
        entry.placed = true;
        if !instance.collision_role.is_visual() {
            continue;
        }
        if instance.skin.is_some() {
            entry.skinned = true;
        } else {
            entry.rigid = true;
        }
    }
    Ok(usage)
}
