use std::collections::BTreeMap;
use std::sync::Arc;

use super::{Evaluated, Evaluator, polygon};
use crate::math::Vec3D;
use crate::ops::{lattice::Lattice, transfer_normals::transfer_with_origin};
use crate::selector::FaceSelector;
use crate::socket::Socket;
use crate::{ModelError, NormalTransferMode};

impl Evaluator<'_, '_> {
    pub(super) fn eval_lattice(
        &mut self,
        source: &str,
        dims: [u32; 3],
        offsets: &[Vec3D],
        mirror_x: bool,
    ) -> Result<Evaluated, ModelError> {
        let (mesh, sockets) = self.modifier_input(source, None)?;
        let lattice = Lattice::for_mesh(
            &mesh,
            dims,
            offsets,
            mirror_x,
            &mut self.ledger,
            self.control,
        )?;
        let mesh = lattice.deform_mesh(&mesh, &mut self.ledger, self.control)?;
        let mut mapped = BTreeMap::new();
        for (name, socket) in sockets.iter() {
            self.ledger
                .charge_memory(size_of::<(String, Socket)>() + 32 + name.len())?;
            mapped.insert(
                name.clone(),
                lattice.deform_socket(socket, &mut self.ledger, self.control)?,
            );
        }
        Ok(Evaluated {
            sockets: Arc::new(mapped),
            ..polygon(mesh)
        })
    }

    pub(super) fn eval_normal_transfer(
        &mut self,
        source: &str,
        mode: &NormalTransferMode,
        blend: f64,
        selector: Option<&FaceSelector>,
    ) -> Result<Evaluated, ModelError> {
        mode.validate(blend)?;
        let value = self.eval(source)?;
        let (mesh, sockets) = self.modifier_geometry(&value, None)?;
        let proxy = if let NormalTransferMode::FromSurface { proxy } = mode {
            Some(self.modifier_input(proxy, None)?.0)
        } else {
            None
        };
        let mesh = transfer_with_origin(
            &mesh,
            mode,
            proxy.as_deref(),
            (blend, selector, Some(source)),
            self.options.normal_shading(),
            &mut self.ledger,
            self.control,
        )?;
        Ok(Evaluated {
            sockets,
            packed_uv: value.packed_uv,
            reconcile_mating: value.reconcile_mating,
            decal_cards: value.rebase_decal_cards(&mut self.ledger, self.control)?,
            ..polygon(mesh)
        })
    }
}
