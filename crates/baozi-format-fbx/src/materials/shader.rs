use std::collections::HashMap;

use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::document::{Document, Object};
use crate::properties::PropertySet;
use crate::scene::reserve_map;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Profile {
    Generic,
    MaxPhysical,
    MaxMetalRough,
    MaxSpecGloss,
    MaxGltf,
    OpenPbr,
    Arnold,
    Osl,
    Stingray,
}

impl Profile {
    pub(super) fn standard_surface(self) -> bool {
        matches!(self, Self::Arnold | Self::Osl)
    }

    pub(super) fn uses_max_map_switches(self) -> bool {
        matches!(self, Self::MaxPhysical | Self::OpenPbr)
    }
}

type Bindings<'tree> = HashMap<&'tree str, &'tree str>;

#[derive(Default)]
pub(super) struct Classifier<'tree> {
    bindings: HashMap<i64, Bindings<'tree>>,
}

pub(super) struct Shader<'a, 'tree> {
    pub(super) profile: Profile,
    bindings: Option<&'a Bindings<'tree>>,
}

impl<'tree> Shader<'_, 'tree> {
    pub(super) fn binding(&self, property: &str) -> Option<&'tree str> {
        self.bindings?.get(property).copied()
    }

    pub(super) fn semantic(&self, property: &'tree str) -> &'tree str {
        self.binding(property).unwrap_or(property)
    }
}

impl<'tree> Classifier<'tree> {
    pub(super) fn classify(
        &mut self,
        doc: &Document<'tree, '_>,
        material: Object<'tree, '_>,
        model: &str,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Shader<'_, 'tree>, ImportError> {
        for id in oo_neighbors(doc, material.id) {
            context.check_cancelled()?;
            let Some(implementation) = doc.object(id).filter(|obj| obj.kind() == "Implementation")
            else {
                continue;
            };
            let props = PropertySet::new(
                implementation.element,
                doc.template("Implementation", Some("FbxImplementation")),
            );
            let profile = match props.text("RenderAPI")? {
                Some("ARNOLD_SHADER_ID") => Profile::Arnold,
                Some("OSL") => max_profile(material)?.unwrap_or(Profile::Osl),
                Some("SFX_PBS_SHADER") => Profile::Stingray,
                _ => continue,
            };
            if !self.bindings.contains_key(&id) {
                let bindings = read_bindings(doc, id, budget, context)?;
                reserve_map(&mut self.bindings, budget, "FBX shader implementations")?;
                self.bindings.insert(id, bindings);
            }
            return Ok(Shader {
                profile,
                bindings: self.bindings.get(&id),
            });
        }
        let profile = if let Some(profile) = max_profile(material)? {
            profile
        } else if model.eq_ignore_ascii_case("StingrayPBS") {
            Profile::Stingray
        } else if model.eq_ignore_ascii_case("standard_surface") {
            Profile::Arnold
        } else {
            Profile::Generic
        };
        Ok(Shader {
            profile,
            bindings: None,
        })
    }
}

fn max_profile(material: Object<'_, '_>) -> Result<Option<Profile>, ImportError> {
    let props = PropertySet::new(material.element, None);
    let class_id = |name| {
        props.integer(name).map(|value| {
            value.and_then(|id| {
                u32::try_from(id)
                    .ok()
                    .or_else(|| i32::try_from(id).ok().map(|id| id as u32))
            })
        })
    };
    let Some(a) = class_id("3dsMax|ClassIDa")? else {
        return Ok(None);
    };
    Ok(match (a, class_id("3dsMax|ClassIDb")?) {
        (0x3d6b1cec, Some(0xdeadc001)) => Some(Profile::MaxPhysical),
        (0xd00f1e00, Some(0xbe77e500)) => Some(Profile::MaxMetalRough),
        (0xd00f1e00, Some(0x01dbad33)) => Some(Profile::MaxSpecGloss),
        (0x38420192, Some(0x45fe4e1b)) => Some(Profile::MaxGltf),
        (0xf1551e33, Some(0x37fb1337)) => Some(Profile::OpenPbr),
        _ => None,
    })
}

fn oo_neighbors<'a>(doc: &'a Document<'_, '_>, id: i64) -> impl Iterator<Item = i64> + 'a {
    // FBX writers use both OO directions for the implementation and its binding table.
    doc.incoming(id)
        .filter(|link| link.property.is_none())
        .map(|link| link.source)
        .chain(
            doc.outgoing(id)
                .filter(|link| link.property.is_none())
                .map(|link| link.target),
        )
}

fn read_bindings<'tree>(
    doc: &Document<'tree, '_>,
    implementation: i64,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Bindings<'tree>, ImportError> {
    let mut bindings = HashMap::new();
    let mut visited = HashMap::new();
    for id in oo_neighbors(doc, implementation) {
        context.check_cancelled()?;
        let Some(table) = doc.object(id).filter(|obj| obj.kind() == "BindingTable") else {
            continue;
        };
        if visited.contains_key(&id) {
            continue;
        }
        reserve_map(&mut visited, budget, "FBX shader binding tables")?;
        visited.insert(id, ());
        for row in &table.element.children {
            context.check_cancelled()?;
            if row.name != "Entry" {
                continue;
            }
            let (Some(a), Some(b)) = (row.text(0), row.text(2)) else {
                continue;
            };
            let (property, semantic) = match (row.text(1), row.text(3)) {
                (Some("FbxPropertyEntry"), Some("FbxSemanticEntry")) => (a, b),
                (Some("FbxSemanticEntry"), Some("FbxPropertyEntry")) => (b, a),
                _ => continue,
            };
            if !property.is_empty() && !semantic.is_empty() && !bindings.contains_key(property) {
                reserve_map(&mut bindings, budget, "FBX shader property bindings")?;
                bindings.insert(property, semantic);
            }
        }
    }
    Ok(bindings)
}
