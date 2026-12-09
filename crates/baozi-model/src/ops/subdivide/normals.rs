use crate::csg::CsgControl;
use crate::lower::corner_shading;
use crate::math::{Vec3D, add, normalize};
use crate::mesh::{FaceId, PolyMesh};
use crate::{ModelError, ModelLedger, NormalWeighting};

use super::{SubdivisionScheme, invalid};

pub(super) fn propagate(
    source: &PolyMesh,
    child: &mut PolyMesh,
    scheme: SubdivisionScheme,
    shading: (f64, NormalWeighting),
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if !source.has_corner_normals() {
        return Ok(());
    }
    ledger.charge_work(source.half_edges().len())?;
    let base = if source.has_partial_corner_normals(ledger, control)? {
        Some(corner_shading(source, shading, ledger, control)?)
    } else {
        None
    };
    let mut first_child = 0;
    for (i, face) in source.faces.iter().enumerate() {
        control.check()?;
        let id = FaceId(i as u32);
        let n = face.corners.len();
        if source.face_has_corner_normals(id) {
            let original = |j| source.corner_normal(id, j);
            let value = |j: usize| {
                original(j)
                    .unwrap_or_else(|| base.as_ref().unwrap()[i][j])
                    .map(f64::from)
            };
            let midpoint = |j| {
                let k = (j + 1) % n;
                if original(j).is_none() && original(k).is_none() {
                    Ok(None)
                } else {
                    unit(add(value(j), value(k))).map(Some)
                }
            };
            let mut set = |face, normals: &[Option<[f32; 3]>]| -> Result<(), ModelError> {
                for (corner, &normal) in normals.iter().enumerate() {
                    if let Some(normal) = normal {
                        child.insert_corner_normal(FaceId(face), corner, normal, ledger)?;
                    }
                }
                Ok(())
            };
            match scheme {
                SubdivisionScheme::CatmullClark => {
                    let mut sum = [0.0; 3];
                    for j in 0..n {
                        control.check()?;
                        sum = add(sum, value(j));
                    }
                    let center = Some(unit(sum)?);
                    let last = midpoint(n - 1)?;
                    let mut previous = last;
                    for j in 0..n {
                        control.check()?;
                        let next = if j == n - 1 { last } else { midpoint(j)? };
                        set(
                            first_child + j as u32,
                            &[original(j), next, center, previous],
                        )?;
                        previous = next;
                    }
                }
                SubdivisionScheme::Loop => {
                    let (ab, bc, ca) = (midpoint(0)?, midpoint(1)?, midpoint(2)?);
                    set(first_child, &[original(0), ab, ca])?;
                    set(first_child + 1, &[original(1), bc, ab])?;
                    set(first_child + 2, &[original(2), ca, bc])?;
                    set(first_child + 3, &[ab, bc, ca])?;
                }
            }
        }
        first_child += match scheme {
            SubdivisionScheme::CatmullClark => n as u32,
            SubdivisionScheme::Loop => 4,
        };
    }
    Ok(())
}

fn unit(sum: Vec3D) -> Result<[f32; 3], ModelError> {
    normalize(sum)
        .map(|n| n.map(|v| v as f32))
        .ok_or_else(|| invalid("subdivision interpolated opposing corner normals"))
}
