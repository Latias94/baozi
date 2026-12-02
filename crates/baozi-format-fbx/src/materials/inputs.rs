use std::collections::HashMap;

use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{invalid, scene::reserve_map, tree::FbxNode};

use super::legacy::number;
use super::shader::{Profile, Shader};
use super::slots::{PropertyName, local_name};

type Color = ([f64; 3], Option<f64>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    BaseColor,
    BaseWeight,
    Metallic,
    PackedMetalRough,
    Roughness,
    Glossiness,
    RoughnessInverted,
    UseGlossiness,
    Opacity,
    AlphaMode,
    AlphaCutoff,
    DoubleSided,
    Normal,
    NormalStrength,
    Height,
    Displacement,
    DisplacementStrength,
    Occlusion,
    Emissive,
    EmissionWeight,
    EmissionLuminance,
    Coat,
    CoatRoughness,
    CoatRoughnessInverted,
    CoatNormal,
    CoatNormalStrength,
    CoatColor,
    CoatIor,
    Sheen,
    SheenColor,
    SheenRoughness,
    Specular,
    SpecularColor,
    Ior,
    Transmission,
    TransmissionColor,
    TransmissionDepth,
    TransmissionDispersion,
    TransmissionScatter,
    Thickness,
    Anisotropy,
    AnisotropyRotation,
    Film,
    FilmThickness,
    FilmIor,
    Subsurface,
    DiffuseRoughness,
    UseColorMap,
    UseMetallicMap,
    UseRoughnessMap,
    UseNormalMap,
    UseEmissiveMap,
    UseOcclusionMap,
    UseOpacityMap,
    EnableCoat,
    EnableSheen,
    EnableSpecular,
    EnableIor,
    EnableTransmission,
    EnableVolume,
    Unlit,
}

impl Field {
    const COUNT: usize = Self::Unlit as usize + 1;

    pub(super) fn read(profile: Profile, key: &str, texture: bool) -> Option<Self> {
        use Field::*;

        let name = PropertyName::new(key, texture)?;
        Some(match name.as_bytes() {
            b"basecolor" | b"color" => BaseColor,
            b"baseweight" | b"basefactor" => BaseWeight,
            b"base" if profile.standard_surface() || profile == Profile::MaxPhysical => BaseWeight,
            b"metallic" | b"metalness" | b"basemetalness" => Metallic,
            b"metallicroughness" => PackedMetalRough,
            b"roughness" | b"specularroughness" => Roughness,
            b"glossiness" => Glossiness,
            b"roughnessinv" => RoughnessInverted,
            b"useglossiness" => UseGlossiness,
            b"opacity" | b"alpha" | b"cutout" | b"geometryopacity" => Opacity,
            b"alphamode" => AlphaMode,
            b"alphacutoff" | b"alphathreshold" => AlphaCutoff,
            b"doublesided" => DoubleSided,
            b"norm" | b"normal" | b"normalmap" | b"normalcamera" | b"geometrynormal" => Normal,
            b"bump" | b"bumpmap" if profile.uses_max_map_switches() => Normal,
            b"height" | b"bump" | b"bumpmap" => Height,
            b"normalstrength" | b"normalscale" | b"bumpmapamt" => NormalStrength,
            b"displacement" => Displacement,
            b"displacementamt" | b"displacementmapamt" => DisplacementStrength,
            b"occlusion" | b"ambientocclusion" | b"ao" => Occlusion,
            b"emissive" | b"emissivecolor" | b"emissioncolor" | b"emitcolor" => Emissive,
            b"emission" if profile == Profile::MaxGltf => Emissive,
            b"emission" | b"emissiveintensity" | b"emissivestrength" | b"emissionstrength"
            | b"emissionweight" => EmissionWeight,
            b"emissionluminance" => EmissionLuminance,
            b"coat" | b"coating" | b"coatweight" | b"clearcoat" | b"clearcoatfactor"
            | b"coatfactor" => Coat,
            b"coatroughness" | b"coatrough" | b"clearcoatroughness" => CoatRoughness,
            b"coatroughnessinv" => CoatRoughnessInverted,
            b"coatbump" | b"coatnormal" | b"clearcoatnormal" | b"geometrycoatnormal" => CoatNormal,
            b"coatbumpmapamt" | b"clearcoatbumpmapamt" => CoatNormalStrength,
            b"coatcolor" => CoatColor,
            b"coatior" => CoatIor,
            b"sheen" | b"sheenweight" | b"fuzzweight" => Sheen,
            b"sheencolor" | b"sheentint" | b"fuzzcolor" => SheenColor,
            b"sheenroughness" | b"fuzzroughness" => SheenRoughness,
            b"specular" if profile == Profile::MaxSpecGloss => SpecularColor,
            b"specular" | b"specularfactor" | b"speculariorlevel" | b"reflectivity"
            | b"specularweight" => Specular,
            b"specularcolor" | b"reflcolor" => SpecularColor,
            b"ior" | b"specularior" | b"transior" | b"indexofrefraction" => Ior,
            b"transmission" | b"transparency" | b"transmissionweight" => Transmission,
            b"transmissioncolor" | b"transcolor" | b"volumecolor" => TransmissionColor,
            b"transmissiondepth" | b"transdepth" | b"volumedistance" => TransmissionDepth,
            b"transmissiondispersion" if profile == Profile::Arnold => TransmissionDispersion,
            b"transmissionscatter" => TransmissionScatter,
            b"volumethickness" => Thickness,
            b"anisotropy" | b"specularanisotropy" | b"specularroughnessanisotropy" => Anisotropy,
            b"anisoangle" | b"specularrotation" => AnisotropyRotation,
            b"thinfilm" | b"thinfilmweight" => Film,
            b"thinfilmthickness" => FilmThickness,
            b"thinfilmior" => FilmIor,
            b"subsurface" | b"subsurfaceweight" | b"scattering" => Subsurface,
            b"diffuseroughness" | b"diffrough" | b"diffroughness" | b"basediffuseroughness" => {
                DiffuseRoughness
            }
            b"usecolormap" => UseColorMap,
            b"usemetallicmap" => UseMetallicMap,
            b"useroughnessmap" => UseRoughnessMap,
            b"usenormalmap" => UseNormalMap,
            b"useemissivemap" => UseEmissiveMap,
            b"useaomap" => UseOcclusionMap,
            b"useopacitymap" => UseOpacityMap,
            b"enableclearcoat" => EnableCoat,
            b"enablesheen" => EnableSheen,
            b"enablespecular" => EnableSpecular,
            b"enableindexofrefraction" => EnableIor,
            b"enabletransmission" => EnableTransmission,
            b"enablevolume" => EnableVolume,
            b"unlit" => Unlit,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy)]
struct Value<'tree, 'source> {
    node: &'tree FbxNode<'source>,
    index: usize,
    priority: u8,
}

impl Value<'_, '_> {
    fn number(self) -> Result<f64, ImportError> {
        number(self.node, self.index)
    }

    fn color(self, allow_scalar: bool) -> Result<([f64; 3], Option<f64>), ImportError> {
        let r = self.number()?;
        if allow_scalar && self.node.properties.len() == self.index + 1 {
            return Ok(([r; 3], None));
        }
        let [g, b] = [
            number(self.node, self.index + 1)?,
            number(self.node, self.index + 2)?,
        ];
        let alpha = self
            .node
            .properties
            .get(self.index + 3)
            .map(|_| number(self.node, self.index + 3))
            .transpose()?;
        Ok(([r, g, b], alpha))
    }
}

pub(super) struct Inputs<'tree, 'source> {
    fields: [Option<Value<'tree, 'source>>; Field::COUNT],
    max_map_switches: HashMap<&'tree str, Value<'tree, 'source>>,
}

impl<'tree, 'source> Inputs<'tree, 'source> {
    pub(super) fn read(
        object: &'tree FbxNode<'source>,
        template: Option<&'tree FbxNode<'source>>,
        shader: &Shader<'_, 'tree>,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut inputs = Self {
            fields: [None; Field::COUNT],
            max_map_switches: HashMap::new(),
        };
        for (source, priority) in [(Some(object), 2), (template, 0)] {
            let Some(source) = source else { continue };
            for (table, tag, start) in [("Properties70", "P", 4), ("Properties60", "Property", 3)] {
                if let Some(table) = source.child(table) {
                    for row in table.children.iter().rev().filter(|row| row.name == tag) {
                        context.check_cancelled()?;
                        if matches!(row.text(1), Some("Reference" | "object")) {
                            continue;
                        }
                        if let Some(key) = row.text(0) {
                            inputs.add(
                                key,
                                Value {
                                    node: row,
                                    index: start,
                                    priority,
                                },
                                shader,
                                budget,
                            )?;
                        }
                    }
                }
            }
            for node in &source.children {
                context.check_cancelled()?;
                inputs.add(
                    node.name,
                    Value {
                        node,
                        index: 0,
                        priority,
                    },
                    shader,
                    budget,
                )?;
            }
        }
        Ok(inputs)
    }

    fn add(
        &mut self,
        key: &'tree str,
        mut value: Value<'tree, 'source>,
        shader: &Shader<'_, 'tree>,
        budget: &DecodeBudget,
    ) -> Result<(), ImportError> {
        let semantic = shader.binding(key);
        if shader.profile.uses_max_map_switches() {
            for name in [Some(key), semantic].into_iter().flatten() {
                if let Some(stem) = local_name(name).strip_suffix("_map_on") {
                    if let Some(previous) = self.max_map_switches.get_mut(stem) {
                        if previous.priority < value.priority {
                            *previous = value;
                        }
                    } else {
                        reserve_map(
                            &mut self.max_map_switches,
                            budget,
                            "FBX material map switches",
                        )?;
                        self.max_map_switches.insert(stem, value);
                    }
                }
            }
        }
        if semantic.is_some() {
            value.priority += 1;
        } else if matches!(
            key,
            "Emissive"
                | "EmissiveColor"
                | "Specular"
                | "SpecularFactor"
                | "SpecularColor"
                | "Opacity"
                | "Reflectivity"
                | "NormalMap"
                | "Bump"
        ) {
            // Compatibility properties are fallback values on recognized DCC shaders.
            return Ok(());
        }
        if let Some(field) = Field::read(shader.profile, semantic.unwrap_or(key), false) {
            let slot = &mut self.fields[field as usize];
            if slot.is_none_or(|previous| previous.priority < value.priority) {
                *slot = Some(value);
            }
        }
        Ok(())
    }

    pub(super) fn number(&self, field: Field) -> Result<Option<f64>, ImportError> {
        self.fields[field as usize].map(Value::number).transpose()
    }

    pub(super) fn color(&self, field: Field) -> Result<Option<Color>, ImportError> {
        self.fields[field as usize]
            .map(|value| value.color(false))
            .transpose()
    }

    pub(super) fn rgb_or_scalar(&self, field: Field) -> Result<Option<[f64; 3]>, ImportError> {
        self.fields[field as usize]
            .map(|value| value.color(true).map(|(rgb, _)| rgb))
            .transpose()
    }

    pub(super) fn switch(&self, field: Field) -> Result<Option<bool>, ImportError> {
        self.number(field)?
            .map(|value| match value {
                value if value.fract() == 0.0 => Ok(value != 0.0),
                _ => Err(invalid("material switch requires an integer")),
            })
            .transpose()
    }

    pub(super) fn max_map_enabled(&self, property: &str) -> Result<bool, ImportError> {
        let name = local_name(property);
        let stem = name.strip_suffix("_map").unwrap_or(name);
        Ok(self
            .max_map_switches
            .get(stem)
            .copied()
            .map(Value::number)
            .transpose()?
            != Some(0.0))
    }
}
