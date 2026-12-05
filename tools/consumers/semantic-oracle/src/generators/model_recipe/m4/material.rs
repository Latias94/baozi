use std::{fmt::Debug, io::Cursor};

use baozi_core::{
    ColorInterpretation, ImageData, ImageId, Material, Scene, TextureChannelSwizzle, TextureRole,
    TextureTransform,
};

use super::M4Profile;
use crate::{OracleCheck, OracleError};

const ALBEDO: [[u8; 4]; 4] = [
    [255, 137, 0, 255],
    [0, 188, 255, 255],
    [0, 188, 255, 255],
    [255, 137, 0, 255],
];
const EMISSION: [[u8; 4]; 2] = [[0, 255, 0, 255], [255, 0, 0, 255]];
const NORMAL: [[u8; 4]; 4] = [
    [128, 170, 248, 255],
    [128, 85, 248, 255],
    [128, 85, 248, 255],
    [128, 170, 248, 255],
];
const ORM: [[u8; 4]; 1] = [[51, 102, 204, 255]];

/// Verifies the observable shader inputs and image bindings of a showcase delivery.
/// USD Preview Surface folds emissive strength into its emissive color, omits
/// transmission, and shares the base normal with a nonzero clearcoat lobe.
pub fn verify_m4_materials(
    scene: &Scene,
    profile: M4Profile,
    usd: bool,
) -> Result<(), OracleError> {
    use ColorInterpretation::{Data, SrgbColor};
    use TextureChannelSwizzle as Swizzle;
    use TextureRole as Role;

    let coating = material(scene, [0.75, 0.5, 0.25, 1.0])?;
    let pbr = coating.pbr_metallic_roughness.unwrap();
    expect(
        [pbr.metallic, pbr.roughness],
        [0.5, 0.75],
        "Coated metallic/roughness",
    )?;
    expect(coating.ior, Some(1.375), "Coated IOR")?;
    let full = profile == M4Profile::Full;
    expect(
        coating.clearcoat.map(|coat| [coat.factor, coat.roughness]),
        full.then_some([0.5, 0.25]),
        "Coated clearcoat factors",
    )?;
    expect(
        coating.transmission.map(|transmission| transmission.factor),
        (full && !usd).then_some(0.25),
        "Coated transmission",
    )?;
    let (emission, strength) = match (full, usd) {
        (true, true) => ([0.75, 1.5, 0.375], 1.0),
        (true, false) => ([0.25, 0.5, 0.125], 3.0),
        (false, _) => ([0.0; 3], 1.0),
    };
    expect(
        (coating.emissive, coating.emissive_strength),
        (emission, strength),
        "Coated emission",
    )?;
    texture(
        scene,
        coating,
        Role::BaseColor,
        (if usd { Swizzle::RGB } else { Swizzle::RGBA }, SrgbColor),
        ([2, 2], &ALBEDO),
    )?;

    // The physical texel has three distinct data lanes. AO reads 51 (R),
    // roughness 102 (G), and metallic 204 (B), regardless of wire layout.
    let mr = texture(
        scene,
        coating,
        Role::MetallicRoughness,
        (Swizzle::BLUE_GREEN, Data),
        ([1, 1], &ORM),
    )?;
    let ao = texture(
        scene,
        coating,
        Role::Occlusion,
        (Swizzle::RED, Data),
        ([1, 1], &ORM),
    )?;
    expect(mr, ao, "shared packed ORM image")?;

    let blade = material(scene, [0.125, 0.75, 1.0, 1.0])?;
    if full {
        let normal = texture(
            scene,
            coating,
            Role::Normal,
            (Swizzle::RGB, Data),
            ([1, 4], &NORMAL),
        )?;
        let blade_normal = texture(
            scene,
            blade,
            Role::Normal,
            (Swizzle::RGB, Data),
            ([1, 4], &NORMAL),
        )?;
        expect(normal, blade_normal, "animated blade normal image")?;
        if usd {
            let coat_normal = texture(
                scene,
                coating,
                Role::ClearcoatNormal,
                (Swizzle::RGB, Data),
                ([1, 4], &NORMAL),
            )?;
            expect(normal, coat_normal, "shared clearcoat normal")?;
        }
        texture(
            scene,
            coating,
            Role::Emissive,
            (Swizzle::RGB, SrgbColor),
            ([2, 1], &EMISSION),
        )?;
    }
    expect(
        coating.bindings.len(),
        if full { 5 + usize::from(usd) } else { 3 },
        "Coated binding count",
    )?;
    expect(
        blade.bindings.len(),
        usize::from(full),
        "Blade binding count",
    )
}

fn material(scene: &Scene, color: [f32; 4]) -> Result<&Material, OracleError> {
    let mut matches = scene.materials.iter().filter(|material| {
        material
            .pbr_metallic_roughness
            .is_some_and(|pbr| pbr.base_color == color)
    });
    let material = matches
        .next()
        .ok_or_else(|| fail(format!("missing material {color:?}")))?;
    if matches.next().is_some() {
        return Err(fail(format!("ambiguous material {color:?}")));
    }
    Ok(material)
}

fn texture(
    scene: &Scene,
    material: &Material,
    role: TextureRole,
    layout: (TextureChannelSwizzle, ColorInterpretation),
    image: ([u32; 2], &[[u8; 4]]),
) -> Result<ImageId, OracleError> {
    let label = format!("{:?} {role:?}", material.name);
    expect(material.bindings_for(role).count(), 1, &label)?;
    let binding = material.binding(role).unwrap();
    expect(
        (binding.swizzle, binding.color_interpretation),
        layout,
        &label,
    )?;
    expect(
        (binding.uv_set, binding.transform, binding.strength),
        (0, TextureTransform::IDENTITY, 1.0),
        &label,
    )?;
    let id = scene[binding.texture].image;
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &scene[id].data
    else {
        return Err(fail(format!("{label}: expected an embedded PNG")));
    };
    // A separate glTF image URI may omit mimeType. The PNG decoder checks the
    // encoded format independently of that optional declaration.
    if let Some(mime) = media_type {
        expect(mime.as_str(), "image/png", &label)?;
    }
    let mut decoder = png::Decoder::new(Cursor::new(bytes.as_ref()));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder
        .read_info()
        .map_err(|error| fail(format!("{label}: {error}")))?;
    expect([reader.info().width, reader.info().height], image.0, &label)?;
    let mut buffer = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or_else(|| fail("PNG size overflow"))?
    ];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|error| fail(format!("{label}: {error}")))?;
    expect(frame.bit_depth, png::BitDepth::Eight, &label)?;
    let bytes = &buffer[..frame.buffer_size()];
    let rgba = match frame.color_type {
        png::ColorType::Rgba => {
            let (pixels, remainder) = bytes.as_chunks::<4>();
            expect(remainder.len(), 0, &label)?;
            pixels.to_vec()
        }
        png::ColorType::Rgb => {
            let (pixels, remainder) = bytes.as_chunks::<3>();
            expect(remainder.len(), 0, &label)?;
            pixels
                .iter()
                .map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
                .collect()
        }
        other => {
            return Err(fail(format!(
                "{label}: unexpected PNG color type {other:?}"
            )));
        }
    };
    expect(rgba.as_slice(), image.1, &label)?;
    Ok(id)
}

fn expect<T: Debug + PartialEq>(actual: T, expected: T, label: &str) -> Result<(), OracleError> {
    if actual != expected {
        return Err(fail(format!(
            "{label}: expected {expected:?}, got {actual:?}"
        )));
    }
    Ok(())
}

fn fail(detail: impl Into<String>) -> OracleError {
    OracleError::new(OracleCheck::Faces, detail)
}
