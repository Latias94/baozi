use baozi::Scene;
use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::recipe::MotionDef;
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use baozi_postprocess::{
    NarrowPositionsToF32, PassContext, PostProcessPass, RemoveRedundantMaterials,
};

const SHOWCASE: &[u8] = include_bytes!("../../../fixtures/m4-showcase.json");

/// Delivery profiles for the procedural showcase.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum M4Profile {
    /// The shared strict glTF and USD subset with explicit f32 mesh positions.
    Universal,
    /// The original f64 geometry, extended PBR factors, and additional motion channels.
    Full,
}

/// Compiles the procedural showcase with the specified signed rotor sweep.
pub fn m4_scene(profile: M4Profile, rotor_degrees: f64) -> Scene {
    let budget = ModelBudget::default();
    let mut recipe = Recipe::from_json_bounded(SHOWCASE, &budget).expect("M4 showcase recipe");
    if profile == M4Profile::Universal {
        recipe
            .motions
            .retain(|motion| matches!(motion, MotionDef::Spin { .. }));
        recipe
            .textures
            .retain(|name, _| matches!(name.as_str(), "albedo" | "orm"));
        let coating = recipe.materials.get_mut("Coated").unwrap();
        coating.normal_texture = None;
        coating.emissive_texture = None;
        coating.emissive = [0.0; 3];
        coating.emissive_strength = None;
        coating.transmission = None;
        coating.clearcoat = None;
        coating.clearcoat_roughness = None;
    }
    let spin = recipe.motions.iter_mut().find_map(|motion| match motion {
        MotionDef::Spin { angle_deg, .. } => Some(angle_deg),
        _ => None,
    });
    *spin.expect("showcase rotor track") = rotor_degrees;
    let mut scene = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .expect("compile M4 showcase")
    .scene;
    let mut context = PassContext::new();
    RemoveRedundantMaterials::default()
        .run(&mut scene, &mut context)
        .expect("prune unbound compiler default material");
    if profile == M4Profile::Universal {
        NarrowPositionsToF32
            .run(&mut scene, &mut context)
            .expect("narrow M4 positions for strict delivery");
    }
    scene
}
