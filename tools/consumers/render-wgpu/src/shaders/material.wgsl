struct Light {
    position_range: vec4<f32>,
    outgoing_kind: vec4<f32>,
    irradiance: vec4<f32>,
    cone_units: vec4<f32>,
}

struct Frame {
    view_projection: mat4x4<f32>,
    camera: vec4<f32>,
    ambient: vec4<f32>,
    light_count: vec4<u32>,
    lights: array<Light, 8>,
}

struct Surface {
    base: vec4<f32>,
    emissive_metallic: vec4<f32>,
    parameters: vec4<f32>,
    flags: vec4<u32>,
    textures: array<vec4<u32>, 5>,
    normal_tangent_frame: vec4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> surface: Surface;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;
@group(1) @binding(3) var mr_texture: texture_2d<f32>;
@group(1) @binding(4) var mr_sampler: sampler;
@group(1) @binding(5) var normal_texture: texture_2d<f32>;
@group(1) @binding(6) var normal_sampler: sampler;
@group(1) @binding(7) var emissive_texture: texture_2d<f32>;
@group(1) @binding(8) var emissive_sampler: sampler;
@group(1) @binding(9) var occlusion_texture: texture_2d<f32>;
@group(1) @binding(10) var occlusion_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) base_uv: vec2<f32>,
    @location(4) mr_uv: vec2<f32>,
    @location(5) normal_uv: vec2<f32>,
    @location(6) emissive_uv: vec2<f32>,
    @location(7) occlusion_uv: vec2<f32>,
    @location(8) tangent: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) base_uv: vec2<f32>,
    @location(4) mr_uv: vec2<f32>,
    @location(5) normal_uv: vec2<f32>,
    @location(6) emissive_uv: vec2<f32>,
    @location(7) occlusion_uv: vec2<f32>,
    @location(8) tangent: vec4<f32>,
}

@vertex fn vs_main(input: VertexInput) -> VertexOutput {
    return VertexOutput(
        frame.view_projection * vec4(input.position, 1.0),
        input.position, input.normal, input.color, input.base_uv,
        input.mr_uv, input.normal_uv, input.emissive_uv, input.occlusion_uv, input.tangent,
    );
}

fn channel(raw: vec4<f32>, code: u32) -> f32 {
    switch code {
        case 0u: { return raw.r; }
        case 1u: { return raw.g; }
        case 2u: { return raw.b; }
        case 3u: { return raw.a; }
        case 4u: { return 0.0; }
        default: { return 1.0; }
    }
}

fn swizzle(raw: vec4<f32>, slot: u32) -> vec4<f32> {
    let selected = surface.textures[slot].y;
    return vec4(channel(raw, selected & 15u), channel(raw, (selected >> 4u) & 15u),
        channel(raw, (selected >> 8u) & 15u), channel(raw, (selected >> 12u) & 15u));
}

fn component_scale(v: vec3<f32>) -> f32 {
    return max(abs(v.x), max(abs(v.y), abs(v.z)));
}

fn unit(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let scale = component_scale(v);
    if !(scale > 0.0 && scale <= 3.4028234663852886e38) { return fallback; }
    return normalize(v / scale);
}

fn derivative_tangent(n: vec3<f32>, px: vec3<f32>, py: vec3<f32>, ux: vec2<f32>, uy: vec2<f32>) -> vec4<f32> {
    let uv_scale = max(max(abs(ux.x), abs(ux.y)), max(abs(uy.x), abs(uy.y)));
    let position_scale = max(component_scale(px), component_scale(py));
    if !(uv_scale > 0.0 && position_scale > 0.0) { return vec4(0.0); }
    let u = ux / uv_scale;
    let v = uy / uv_scale;
    let x = px / position_scale;
    let y = py / position_scale;
    let determinant = u.x * v.y - u.y * v.x;
    if determinant == 0.0 { return vec4(0.0); }
    let raw_tangent = (x * v.y - y * u.y) * sign(determinant);
    let raw_bitangent = (x * v.x - y * u.x) * sign(determinant);
    let tangent = unit(raw_tangent - n * dot(n, raw_tangent), vec3(0.0));
    let orientation = sign(dot(cross(n, tangent), raw_bitangent));
    return vec4(tangent, orientation);
}

fn mapped_normal(n: vec3<f32>, authored: vec4<f32>, px: vec3<f32>, py: vec3<f32>, ux: vec2<f32>, uy: vec2<f32>, raw: vec3<f32>) -> vec3<f32> {
    let uv_frame = surface.normal_tangent_frame;
    var basis = vec4(0.0);
    if abs(authored.w) >= 0.999 && uv_frame.z != 0.0 {
        let tangent = unit(authored.xyz - n * dot(n, authored.xyz), vec3(0.0));
        let bitangent = cross(n, tangent) * sign(authored.w);
        let mapped = unit(uv_frame.x * tangent + uv_frame.y * bitangent, vec3(0.0));
        basis = vec4(mapped, sign(authored.w) * uv_frame.z);
    }
    if component_scale(basis.xyz) == 0.0 { basis = derivative_tangent(n, px, py, ux, uy); }
    if basis.w == 0.0 { return n; }
    let bitangent = cross(n, basis.xyz) * basis.w;
    var sample = raw * 2.0 - 1.0;
    if surface.textures[2].z == 2u {
        sample.z = sqrt(max(0.0, 1.0 - dot(sample.xy, sample.xy)));
    }
    let strength = bitcast<f32>(surface.textures[2].w);
    return unit(strength * (basis.xyz * sample.x + bitangent * sample.y) + n * sample.z, n);
}

const PI: f32 = 3.141592653589793;

fn mr(base: vec3<f32>, metallic: f32, roughness: f32, nv: f32, nl: f32, nh: f32, vh: f32) -> vec3<f32> {
    let alpha_squared = pow(max(roughness, 0.045), 4.0);
    let ggx_denominator = nh * nh * (alpha_squared - 1.0) + 1.0;
    let distribution = alpha_squared / (PI * ggx_denominator * ggx_denominator);
    let visibility = 0.5 / max(1e-20,
        nl * sqrt(nv * nv * (1.0 - alpha_squared) + alpha_squared)
        + nv * sqrt(nl * nl * (1.0 - alpha_squared) + alpha_squared));
    let f0 = mix(vec3(0.04), base, metallic);
    let fresnel = f0 + (1.0 - f0) * pow(1.0 - clamp(vh, 0.0, 1.0), 5.0);
    return (1.0 - metallic) * (1.0 - fresnel) * base / PI + distribution * visibility * fresnel;
}

fn light_contribution(light: Light, world: vec3<f32>, n: vec3<f32>, v: vec3<f32>, base: vec3<f32>, metallic: f32, roughness: f32) -> vec3<f32> {
    var l = -light.outgoing_kind.xyz;
    var attenuation = 1.0;
    if light.outgoing_kind.w > 0.5 {
        let delta = light.position_range.xyz - world;
        l = unit(delta, vec3(0.0));
        let scale = component_scale(delta);
        let length_in_units = select(0.0, length(delta / max(scale, 1e-30)), scale > 0.0);
        let meters = max(0.001, (scale * light.cone_units.z) * length_in_units);
        let inverse_meters = 1.0 / meters;
        attenuation = inverse_meters * inverse_meters;
        if light.position_range.w > 0.0 {
            let ratio = (scale / light.position_range.w) * length_in_units;
            attenuation *= pow(clamp(1.0 - pow(ratio, 4.0), 0.0, 1.0), 2.0);
        }
        if light.outgoing_kind.w > 1.5 {
            let cosine = dot(-l, light.outgoing_kind.xyz);
            let limit = light.cone_units.y;
            let width = light.cone_units.x - limit;
            if width > 0.0 { attenuation *= pow(clamp((cosine - limit) / width, 0.0, 1.0), 2.0); }
            else { attenuation *= select(0.0, 1.0, cosine >= limit); }
        }
    }
    let nl = dot(n, l);
    if nl <= 0.0 || attenuation == 0.0 { return vec3(0.0); }
    let half_vector = unit(v + l, n);
    return mr(base, metallic, roughness, max(dot(n, v), 1e-5), nl,
        clamp(dot(n, half_vector), 0.0, 1.0), dot(v, half_vector))
        * nl * light.irradiance.rgb * attenuation;
}

struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @location(1) draw_id: u32,
}

struct AlbedoOutput {
    @location(0) color: vec4<f32>,
    @location(1) draw_id: u32,
    @location(2) depth_and_facing: u32,
}

@fragment fn fs_albedo(input: VertexOutput, @builtin(front_facing) front: bool) -> AlbedoOutput {
    var base = surface.base * input.color;
    if surface.textures[0].x != 0u {
        let sample = textureSampleLevel(base_texture, base_sampler, input.base_uv, 0.0);
        base *= vec4(sample.rgb * bitcast<f32>(surface.textures[0].w), sample.a);
    }
    if surface.flags.y == 1u && base.a < surface.parameters.y { discard; }
    let depth = bitcast<u32>(input.clip.z) & 0x7fffffffu;
    return AlbedoOutput(vec4(base.rgb, 1.0), surface.flags.z,
        depth | select(0x80000000u, 0u, front));
}

@fragment fn fs_main(input: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    // Sampling and derivatives must precede branches or discards that vary per fragment.
    let base_sample = swizzle(textureSample(base_texture, base_sampler, input.base_uv), 0u);
    let mr_sample = swizzle(textureSample(mr_texture, mr_sampler, input.mr_uv), 1u);
    let normal_sample = swizzle(textureSample(normal_texture, normal_sampler, input.normal_uv), 2u);
    let emissive_sample = swizzle(textureSample(emissive_texture, emissive_sampler, input.emissive_uv), 3u);
    let occlusion_sample = swizzle(textureSample(occlusion_texture, occlusion_sampler, input.occlusion_uv), 4u);
    let px = dpdx(input.world);
    let py = dpdy(input.world);
    let ux = dpdx(input.normal_uv);
    let uy = dpdy(input.normal_uv);

    var base = surface.base * input.color;
    if surface.textures[0].x != 0u {
        base *= vec4(base_sample.rgb * bitcast<f32>(surface.textures[0].w), base_sample.a);
    }
    if surface.flags.y == 1u && base.a < surface.parameters.y { discard; }
    if surface.flags.y == 2u && base.a <= 0.0 { discard; }
    let opacity = select(1.0, base.a, surface.flags.y == 2u);
    if surface.flags.x != 0u { return FragmentOutput(vec4(base.rgb, opacity), surface.flags.z); }

    let camera_delta = select(frame.camera.xyz - input.world, frame.camera.xyz, frame.camera.w > 0.5);
    let view = unit(camera_delta, vec3(0.0, 0.0, 1.0));
    let geometric = unit(cross(py, px), view);
    let facing_view = select(-geometric, geometric, dot(geometric, view) >= 0.0);
    var normal = unit(input.normal, select(-facing_view, facing_view, front));
    if surface.textures[2].x != 0u { normal = mapped_normal(normal, input.tangent, px, py, ux, uy, normal_sample.rgb); }
    if !front { normal = -normal; }

    var metallic = surface.emissive_metallic.w;
    var roughness = surface.parameters.x;
    if surface.textures[1].x != 0u { metallic *= mr_sample.x; roughness *= mr_sample.y; }
    var emissive = surface.emissive_metallic.rgb;
    if surface.textures[3].x != 0u { emissive *= emissive_sample.rgb * bitcast<f32>(surface.textures[3].w); }
    var ao = 1.0;
    if surface.textures[4].x != 0u { ao = mix(1.0, occlusion_sample.x, bitcast<f32>(surface.textures[4].w)); }
    var color = emissive + frame.ambient.rgb * base.rgb * ao;
    for (var i = 0u; i < frame.light_count.x; i++) {
        color += light_contribution(frame.lights[i], input.world, normal, view, base.rgb, metallic, roughness);
    }
    return FragmentOutput(vec4(color, opacity), surface.flags.z);
}
