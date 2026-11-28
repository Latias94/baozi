use baozi_core::{
    Axis, Camera, CameraProjection, LegacyAttenuation, Light, LightKind, LocalAxes, PhysicalOptics,
};
use baozi_import::{ImportContext, ImportError};

use crate::{invalid, properties::PropertySet};

const MM_PER_INCH: f64 = 25.4;

// Standard FBX aperture formats, in inches. Index zero is a custom aperture.
const FILM_SIZES: [[f64; 2]; 12] = [
    [1.0, 1.0],
    [0.404, 0.295],
    [0.493, 0.292],
    [0.864, 0.630],
    [0.816, 0.612],
    [0.980, 0.735],
    [0.825, 0.446],
    [0.864, 0.732],
    [2.066, 0.906],
    [1.485, 0.991],
    [2.080, 1.480],
    [2.772, 2.072],
];

pub(crate) fn camera(
    properties: PropertySet<'_, '_>,
    creator: Option<&str>,
    context: &mut ImportContext<'_>,
) -> Result<Camera, ImportError> {
    let ortho = camera_enum(properties, "CameraProjectionType", 0, 2, context)? == 1;
    let znear = properties.number("NearPlane")?.unwrap_or(10.0);
    let zfar = properties.number("FarPlane")?.unwrap_or(4000.0);
    if znear < 0.0 || (!ortho && znear == 0.0) || zfar <= znear {
        return Err(invalid(
            "camera near and far clipping distances are invalid",
        ));
    }
    let focal = properties.number("FocalLength")?;
    if focal.is_some_and(|focal| focal < 0.0) {
        return Err(invalid("camera FocalLength must be nonnegative"));
    }
    for key in [
        "FilmOffsetX",
        "FilmOffsetY",
        "FilmTranslateX",
        "FilmTranslateY",
        "FilmRollValue",
        "Roll",
    ] {
        if properties.number(key)?.is_some_and(|value| value != 0.0) {
            context.recover(
                "fbx.camera_gate",
                format!("camera {key} changes the projection center or orientation. Lenient import uses the centered, unrolled projection"),
                None,
            )?;
        }
    }
    let gate = CameraGate::read(properties, context)?;
    let projection = if ortho {
        let size = if let Some(width) = properties.number("OrthoWidth")? {
            // OrthoWidth gives the full horizontal span directly.
            [width, width / gate.aspect]
        } else {
            let zoom = properties
                .number_any(&["OrthoZoom", "CameraOrthoZoom"])?
                .unwrap_or(1.0);
            // Blender's binary writer stores a full span in scene units. SDK writers
            // use a zoom factor relative to a default 30-unit orthographic span.
            let extent = zoom
                * if creator.is_some_and(blender_binary_creator) {
                    1.0
                } else {
                    30.0
                };
            gate.fit([extent; 2])
        };
        CameraProjection::Orthographic {
            xmag: (size[0] * 0.5) as f32,
            ymag: (size[1] * 0.5) as f32,
            znear: znear as f32,
            zfar: zfar as f32,
        }
    } else {
        let [tan_x, tan_y] = gate.perspective_tangents(properties, focal, context)?;
        CameraProjection::Perspective {
            yfov: (2.0 * tan_y.atan()) as f32,
            // This ratio preserves both horizontal and vertical projection angles,
            // including independent FOVs and a film gate that differs from the viewport.
            aspect_ratio: Some((tan_x / tan_y) as f32),
            znear: znear as f32,
            zfar: Some(zfar as f32),
        }
    };
    let mut camera = Camera::new(projection);
    camera.local_axes = LocalAxes {
        right: Axis::PosZ,
        up: Axis::PosY,
        forward: Axis::PosX,
    };
    camera.physical_optics = focal.filter(|value| *value > 0.0).map(|focal| {
        PhysicalOptics::new(
            focal as f32,
            (gate.film[0] * MM_PER_INCH) as f32,
            (gate.film[1] * MM_PER_INCH) as f32,
        )
    });
    if !camera.is_valid() {
        return Err(invalid(
            "camera projection or optical measurements are invalid or out of range",
        ));
    }
    Ok(camera)
}

#[derive(Clone, Copy)]
enum GateFit {
    Film,
    Vertical,
    Horizontal,
}

struct CameraGate {
    film: [f64; 2],
    squeezed_film: [f64; 2],
    aspect: f64,
    fit: GateFit,
}

impl CameraGate {
    fn read(
        properties: PropertySet<'_, '_>,
        context: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let format = camera_enum(properties, "ApertureFormat", 0, FILM_SIZES.len(), context)?;
        let [default_width, default_height] = FILM_SIZES[format];
        let film_width = properties.number("FilmWidth")?.unwrap_or(default_width);
        let film_height = properties.number("FilmHeight")?.unwrap_or(default_height);
        let squeeze = properties
            .number("FilmSqueezeRatio")?
            .unwrap_or(if format == 7 { 2.0 } else { 1.0 });
        if film_width <= 0.0 || film_height <= 0.0 || squeeze <= 0.0 {
            return Err(invalid(
                "camera film dimensions and squeeze ratio must be positive",
            ));
        }
        let film = [film_width, film_height];
        let squeezed_film = [film_width, film_height * squeeze];
        let film_aspect = film_width / film_height;
        let width = properties.number_any(&["AspectWidth", "AspectW"])?;
        let height = properties.number_any(&["AspectHeight", "AspectH"])?;
        if width
            .into_iter()
            .chain(height)
            .any(|dimension| dimension < 0.0)
        {
            return Err(invalid("camera aspect dimensions must be nonnegative"));
        }
        let (width, height) = (
            width.filter(|value| *value > 0.0),
            height.filter(|value| *value > 0.0),
        );
        let (width, height) = match (width, height) {
            (Some(width), Some(height)) => (width, height),
            (Some(width), None) => (width, width / film_aspect),
            (None, Some(height)) => (height * film_aspect, height),
            (None, None) => (film_width, film_height),
        };
        let pixel_aspect = properties.number("PixelAspectRatio")?.unwrap_or(1.0);
        if pixel_aspect <= 0.0 {
            return Err(invalid("camera PixelAspectRatio must be positive"));
        }
        if pixel_aspect != 1.0 {
            context.recover(
                "fbx.camera_gate",
                "non-square camera pixels are unsupported. Lenient import uses square pixels",
                None,
            )?;
        }
        let aspect = match camera_enum(properties, "AspectRatioMode", 0, 5, context)? {
            3 => 1.0 / height,
            4 => width,
            _ => width / height,
        };
        let squeezed_aspect = film_width / squeezed_film[1];
        if !aspect.is_finite()
            || aspect <= 0.0
            || !squeezed_aspect.is_finite()
            || squeezed_aspect <= 0.0
        {
            return Err(invalid(
                "camera film and viewport aspect ratios must be finite and positive",
            ));
        }
        let fit = match camera_enum(properties, "GateFit", 0, 6, context)? {
            1 => GateFit::Vertical,
            2 => GateFit::Horizontal,
            3 if aspect > squeezed_aspect => GateFit::Horizontal,
            4 if aspect < squeezed_aspect => GateFit::Horizontal,
            3 | 4 => GateFit::Vertical,
            _ => GateFit::Film,
        };
        Ok(Self {
            film,
            squeezed_film,
            aspect,
            fit,
        })
    }

    fn perspective_tangents(
        &self,
        properties: PropertySet<'_, '_>,
        focal: Option<f64>,
        context: &mut ImportContext<'_>,
    ) -> Result<[f64; 2], ImportError> {
        let fov = properties.number("FieldOfView")?;
        let x = properties.number("FieldOfViewX")?;
        let y = properties.number("FieldOfViewY")?;
        let focal = focal.filter(|value| *value > 0.0);
        let default_mode = match (fov, x, y, focal) {
            (Some(_), _, _, _) => 2,
            (_, Some(_), _, _) | (_, _, Some(_), _) => 0,
            (_, _, _, Some(_)) => 3,
            _ => 2,
        };
        Ok(
            match camera_enum(properties, "ApertureMode", default_mode, 4, context)? {
                0 => {
                    let x = x.or(fov).map(half_fov_tangent).transpose()?;
                    let y = y.or(fov).map(half_fov_tangent).transpose()?;
                    match (x, y) {
                        (Some(x), Some(y)) => [x, y],
                        (Some(x), None) => [x, x / self.aspect],
                        (None, Some(y)) => [y * self.aspect, y],
                        (None, None) => [half_fov_tangent(45.0)?; 2],
                    }
                }
                1 => {
                    let x = half_fov_tangent(fov.or(x).unwrap_or(45.0))?;
                    [x, x / self.aspect]
                }
                2 => {
                    let y = half_fov_tangent(fov.or(y).unwrap_or(45.0))?;
                    [y * self.aspect, y]
                }
                _ => {
                    let focal = focal.ok_or_else(|| {
                        invalid("focal-length camera requires a positive FocalLength")
                    })?;
                    self.fit(self.squeezed_film)
                        .map(|inches| (inches * MM_PER_INCH / focal) * 0.5)
                }
            },
        )
    }

    fn fit(&self, [width, height]: [f64; 2]) -> [f64; 2] {
        match self.fit {
            GateFit::Film => [width, height],
            GateFit::Vertical => [height * self.aspect, height],
            GateFit::Horizontal => [width, width / self.aspect],
        }
    }
}

fn camera_enum(
    properties: PropertySet<'_, '_>,
    key: &str,
    default: usize,
    count: usize,
    context: &mut ImportContext<'_>,
) -> Result<usize, ImportError> {
    let Some(value) = properties.integer(key)? else {
        return Ok(default);
    };
    if let Ok(valid) = usize::try_from(value)
        && valid < count
    {
        return Ok(valid);
    }
    context.recover(
        "fbx.camera_mode",
        format!("unsupported camera {key} {value}. Lenient import uses {default}"),
        None,
    )?;
    Ok(default)
}

fn half_fov_tangent(degrees: f64) -> Result<f64, ImportError> {
    if !(0.0 < degrees && degrees < 180.0) {
        return Err(invalid(
            "camera field of view must be between 0 and 180 degrees",
        ));
    }
    Ok((degrees.to_radians() * 0.5).tan())
}

fn blender_binary_creator(creator: &str) -> bool {
    creator
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("blender"))
        && creator.split('-').skip(1).take(2).any(|version| {
            version
                .trim_ascii_start()
                .split_once('.')
                .is_some_and(|(major, rest)| {
                    !major.is_empty()
                        && major.bytes().all(|digit| digit.is_ascii_digit())
                        && rest.as_bytes().first().is_some_and(u8::is_ascii_digit)
                })
        })
}

pub(crate) fn light(
    properties: PropertySet<'_, '_>,
    context: &mut ImportContext<'_>,
) -> Result<Light, ImportError> {
    let color = properties.vec3("Color")?.unwrap_or([1.0; 3]);
    let intensity = properties.number("Intensity")?.unwrap_or(100.0) / 100.0;
    if intensity < 0.0 || color.into_iter().any(|value| value < 0.0) {
        return Err(invalid("light color and intensity must be nonnegative"));
    }
    let light_type = properties.integer("LightType")?.unwrap_or(0);
    let kind = match light_type {
        0 => LightKind::Point {
            range: light_range(properties, context)?,
        },
        1 => LightKind::Directional,
        2 => {
            let inner = properties
                .number_any(&["InnerAngle", "HotSpot"])?
                .unwrap_or(0.0);
            let outer = properties
                .number_any(&["OuterAngle", "ConeAngle", "Cone angle"])?
                .unwrap_or(45.0);
            if inner < 0.0 || inner > outer || outer <= 0.0 || outer > 180.0 {
                return Err(invalid(
                    "spot light cone angles must be ordered within 0 to 180 degrees",
                ));
            }
            LightKind::Spot {
                range: light_range(properties, context)?,
                inner_cone_angle: (0.5 * inner.to_radians()) as f32,
                outer_cone_angle: (0.5 * outer.to_radians()) as f32,
            }
        }
        3 => {
            let shape = properties.integer("AreaLightShape")?.unwrap_or(0);
            if shape != 0 {
                context.recover(
                    "fbx.light_shape",
                    format!(
                        "unsupported FBX area light shape {shape}. Lenient import uses a rectangle"
                    ),
                    None,
                )?;
            }
            if properties.integer("EnableFarAttenuation")?.unwrap_or(0) != 0 {
                context.recover(
                    "fbx.light_attenuation",
                    "area light far attenuation is unsupported. Lenient import ignores the distance limit",
                    None,
                )?;
            }
            LightKind::Area {
                // A plain rectangular FBX light is unit-sized in its local frame.
                width: properties.number("AreaLightWidth")?.unwrap_or(1.0) as f32,
                height: properties.number("AreaLightHeight")?.unwrap_or(1.0) as f32,
            }
        }
        _ => {
            context.recover(
                "fbx.light_type",
                format!("unsupported FBX LightType {light_type}. Lenient import disables emission"),
                None,
            )?;
            LightKind::Point { range: None }
        }
    };
    let enabled = (0..=3).contains(&light_type)
        && properties
            .integer_any(&["CastLight", "CastLightOnObject"])?
            .unwrap_or(1)
            != 0;
    let intensity = intensity as f32;
    if !intensity.is_finite() {
        return Err(invalid(
            "light intensity exceeds the supported finite range",
        ));
    }
    let mut light = Light::new(
        kind,
        color.map(|value| value as f32),
        if enabled { intensity } else { 0.0 },
    );
    light.local_axes = LocalAxes {
        right: Axis::PosX,
        up: Axis::NegZ,
        forward: Axis::NegY,
    };
    if enabled {
        if properties
            .text("FileName")?
            .is_some_and(|name| !name.is_empty())
        {
            context.recover(
                "fbx.light_emission",
                "a projected light texture is unsupported. Lenient import uses untextured emission",
                None,
            )?;
        }
        for key in ["EnableBarnDoor", "UseColorTemperature"] {
            if properties.integer(key)?.unwrap_or(0) != 0 {
                context.recover(
                    "fbx.light_emission",
                    format!("light {key} is unsupported. Lenient import uses unmodified emission"),
                    None,
                )?;
            }
        }
        if light_type != 1 {
            light.attenuation = Some(light_decay(properties, context)?);
        }
    }
    if !light.is_valid() {
        return Err(invalid(
            "light color, shape, or attenuation is invalid or out of range",
        ));
    }
    Ok(light)
}

fn light_range(
    properties: PropertySet<'_, '_>,
    context: &mut ImportContext<'_>,
) -> Result<Option<f32>, ImportError> {
    if properties.integer("EnableFarAttenuation")?.unwrap_or(0) == 0 {
        return Ok(None);
    }
    let end = properties.number("FarAttenuationEnd")?.unwrap_or(0.0);
    let start = properties.number("FarAttenuationStart")?.unwrap_or(0.0);
    if start < 0.0 || end <= 0.0 || start > end {
        return Err(invalid(
            "light far attenuation distances must be positive and ordered",
        ));
    }
    if start != end {
        context.recover(
            "fbx.light_attenuation",
            "light far attenuation ramp is unsupported. Lenient import keeps its end as the range",
            None,
        )?;
    }
    Ok(Some(end as f32))
}

fn light_decay(
    properties: PropertySet<'_, '_>,
    context: &mut ImportContext<'_>,
) -> Result<LegacyAttenuation, ImportError> {
    if properties.integer("EnableNearAttenuation")?.unwrap_or(0) != 0 {
        context.recover(
            "fbx.light_attenuation",
            "light near attenuation is unsupported. Lenient import omits it",
            None,
        )?;
    }
    let decay = match properties.integer("DecayType")?.unwrap_or(0) {
        value @ 0..=2 => value,
        value => {
            context.recover(
                "fbx.light_decay",
                format!(
                    "unsupported FBX light DecayType {value}. Lenient import uses quadratic decay"
                ),
                None,
            )?;
            2
        }
    };
    if decay == 0 {
        return Ok(LegacyAttenuation::default());
    }
    let start = properties.number("DecayStart")?.unwrap_or(0.0);
    if start < 0.0 {
        return Err(invalid("light DecayStart must be nonnegative"));
    }
    if start > 0.0 {
        context.recover("fbx.light_decay", "a positive light DecayStart requires a piecewise falloff. Lenient import approximates it with distance-only decay", None)?;
    }
    // FBX falloff distances are measured in source scene units.
    let distance = if start > 0.0 { start.recip() } else { 1.0 };
    Ok(LegacyAttenuation {
        constant: 0.0,
        linear: if decay == 1 { distance as f32 } else { 0.0 },
        quadratic: if decay == 2 {
            (distance * distance) as f32
        } else {
            0.0
        },
    })
}
