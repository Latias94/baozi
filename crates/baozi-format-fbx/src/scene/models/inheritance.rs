use baozi_core::{AnimationTarget, AuthoredTransform, Quat, Scene, Vec3};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{animation::PreparedStack, hierarchy::InheritanceScale, invalid, tree::push};

use super::{Model, Models, child_node};

mod scale_tracks;

use scale_tracks::{ScaleTracks, inverse};

type Stacks<'a, 'tree, 'src> = [PreparedStack<'a, 'tree, 'src>];

pub(super) fn resolve(
    scene: &mut Scene,
    models: &mut Models,
    stacks: &mut Stacks<'_, '_, '_>,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let tracks = ScaleTracks::new(scene.nodes.len(), stacks, budget, ctx)?;
    let mut pending = budget.array(models.entries.len(), "FBX inheritance traversal")?;
    pending.extend(
        scene
            .roots
            .iter()
            .map(|&node| (node, None::<(usize, InheritanceScale)>, true)),
    );
    let mut visited = 0;
    while let Some((anchor, parent, ancestors_visible)) = pending.pop() {
        ctx.check_cancelled()?;
        let parent_model = parent.map(|(index, _)| {
            let parent = &models.entries[index];
            (parent.targets[2], parent.transform.scale.x)
        });
        let inherited = parent.map(|(_, scale)| scale);
        let model = &mut models.entries[anchor.index()];
        let visible = scene[model.node].visible;
        if visible && !ancestors_visible && !model.inherits_visibility {
            ctx.recover(
                "fbx.visibility_inheritance",
                format!(
                    "FBX model {} uses Visibility Inheritance=0 under a hidden ancestor",
                    model.source
                ),
                None,
            )?;
        }
        // Lenient import keeps Baozi's inherited visibility when an override is unsupported.
        let effective_visible = ancestors_visible && visible;
        let uniform = tracks.uniform(model.targets[2], model.transform.scale, stacks, ctx)?;
        let (local, mut scale, dynamic) = model.transform.resolve_inheritance(
            inherited,
            model.rotation_animated,
            model.scale_animated,
            uniform,
            ctx,
        )?;
        let compensated = local != model.transform.local();
        let needs_helper = dynamic || model.animated && compensated;
        let mut handled = false;
        if needs_helper
            && model.transform.ignores_parent_scale()
            && inherited.is_some_and(InheritanceScale::can_cancel_uniform_parent)
            && let Some((source, authored)) = parent_model
            && let Some(rest) = inverse(f64::from(authored))
            && let Some(reciprocals) = tracks.reciprocals(source, stacks, budget, ctx)?
        {
            append_host(
                model,
                scene,
                AuthoredTransform::Trs {
                    translation: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::from_array([rest; 3]),
                },
                ctx,
            )?;
            for (stack, mut channel) in reciprocals {
                channel.target = AnimationTarget::NodeScale(model.node);
                push(&mut stacks[stack].channels, channel, ctx)?;
            }
            handled = true;
        } else if !dynamic
            && compensated
            && model.animated
            && !model.rotation_animated
            && !model.scale_animated
        {
            translate_with_static_basis(model, scene, local, ctx)?;
            handled = true;
        }
        if !handled {
            if needs_helper {
                ctx.recover(
                    "fbx.animated_inheritance",
                    format!(
                        "FBX model {} requires dynamic scale inheritance compensation",
                        model.source
                    ),
                    None,
                )?;
                if model.animated || !compensated {
                    scale = model
                        .transform
                        .uncompensated_scale(model.scale_animated, uniform);
                }
            }
            if !model.animated && compensated {
                scene[anchor].transform = local;
            }
        }
        visited += 1;
        pending.extend(
            scene[model.node]
                .children
                .iter()
                .map(|&node| (node, Some((anchor.index(), scale)), effective_visible)),
        );
    }
    if visited != models.entries.len() {
        return Err(invalid("model hierarchy contains a cycle"));
    }
    Ok(())
}

fn translate_with_static_basis(
    model: &mut Model,
    scene: &mut Scene,
    local: AuthoredTransform,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let anchor = model.anchor;
    let AuthoredTransform::Trs { translation, .. } = scene[anchor].transform else {
        return Err(invalid("animated translation anchor must use TRS"));
    };
    let mut basis = local.to_matrix();
    for (lane, offset) in basis.columns[3][..3].iter_mut().zip(translation.to_array()) {
        *lane -= offset;
    }
    if !basis.is_finite() {
        return Err(invalid("translation compensation exceeds scene precision"));
    }
    scene[anchor].transform = AuthoredTransform::Trs {
        translation,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let basis = AuthoredTransform::Matrix(basis);
    if anchor == model.node {
        append_host(model, scene, basis, ctx)?;
    } else {
        let mut cursor = anchor;
        while cursor != model.node {
            ctx.check_cancelled()?;
            cursor = *scene[cursor]
                .children
                .first()
                .ok_or_else(|| invalid("incomplete FBX pivot chain"))?;
            scene[cursor].transform = AuthoredTransform::IDENTITY;
        }
        scene[model.node].transform = basis;
    }
    Ok(())
}

fn append_host(
    model: &mut Model,
    scene: &mut Scene,
    transform: AuthoredTransform,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let old = model.node;
    let children = std::mem::take(&mut scene[old].children);
    let host = child_node(scene, old, transform, ctx)?;
    for &child in &children {
        ctx.check_cancelled()?;
        scene[child].parent = Some(host);
    }
    scene[host].children = children;
    model.move_host(scene, host);
    Ok(())
}
