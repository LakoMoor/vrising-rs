// 1:1 V Rising wgpu PBR-lite + 2048x2048 PCF Directional Shadow Map + Dynamic Point Light
// + Atmospheric Fog + Additive VFX shader.

struct Frame {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    ambient: vec4<f32>,
    fog_color: vec4<f32>,         // rgb = fog color, w = fog density
    point_light_pos: vec4<f32>,   // xyz = world pos, w = radius (<= 0 disables)
    point_light_color: vec4<f32>, // rgb = color, w = intensity
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var albedo_map: texture_2d<f32>;
@group(0) @binding(2) var albedo_sampler: sampler;
@group(0) @binding(3) var shadow_map: texture_depth_2d;
@group(0) @binding(4) var shadow_sampler: sampler_comparison;

struct ShadowOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_shadow(
    @location(0) position: vec3<f32>,
    @location(1) _normal: vec3<f32>,
    @location(2) _uv: vec2<f32>,
    @location(3) model_col0: vec4<f32>,
    @location(4) model_col1: vec4<f32>,
    @location(5) model_col2: vec4<f32>,
    @location(6) model_col3: vec4<f32>,
) -> ShadowOut {
    let model = mat4x4<f32>(model_col0, model_col1, model_col2, model_col3);
    let world = model * vec4<f32>(position, 1.0);
    var out: ShadowOut;
    out.pos = frame.light_view_proj * world;
    return out;
}

struct In {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) shadow_pos: vec4<f32>,
};

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) model_col0: vec4<f32>,
    @location(4) model_col1: vec4<f32>,
    @location(5) model_col2: vec4<f32>,
    @location(6) model_col3: vec4<f32>,
) -> In {
    let model = mat4x4<f32>(model_col0, model_col1, model_col2, model_col3);
    let world = model * vec4<f32>(position, 1.0);
    let rot = mat3x3<f32>(model_col0.xyz, model_col1.xyz, model_col2.xyz);
    var out: In;
    out.pos = frame.view_proj * world;
    out.world = world.xyz;
    out.normal = normalize(rot * normal);
    out.uv = uv;
    out.shadow_pos = frame.light_view_proj * world;
    return out;
}

fn sample_shadow_pcf(shadow_pos: vec4<f32>, n: vec3<f32>, l: vec3<f32>) -> f32 {
    let proj = shadow_pos.xyz / max(shadow_pos.w, 1e-5);
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, 0.5 - proj.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z < 0.0 || proj.z > 1.0) {
        return 1.0;
    }
    let bias = max(0.0018 * (1.0 - max(dot(n, l), 0.0)), 0.0005);
    let texel = 1.0 / 2048.0;
    var acc = 0.0;
    for (var ox = -1; ox <= 1; ox = ox + 1) {
        for (var oy = -1; oy <= 1; oy = oy + 1) {
            let offset = vec2<f32>(f32(ox), f32(oy)) * texel;
            acc = acc + textureSampleCompare(shadow_map, shadow_sampler, uv + offset, proj.z - bias);
        }
    }
    return acc / 9.0;
}

fn shade(in: In, albedo: vec4<f32>) -> vec4<f32> {
    let n = normalize(in.normal);
    let l = normalize(frame.light_dir.xyz);
    let v = normalize(frame.camera_pos.xyz - in.world);
    let h = normalize(l + v);

    let ndl = max(dot(n, l), 0.0);
    let half_lambert = dot(n, l) * 0.5 + 0.5;
    let shadow = sample_shadow_pcf(in.shadow_pos, n, l);
    let spec = pow(max(dot(n, h), 0.0), 28.0) * 0.22 * shadow * frame.light_dir.w;

    let sky = mix(0.38, 1.0, n.y * 0.5 + 0.5);
    let direct = frame.light_dir.w * mix(0.22, 1.0, shadow) * (ndl * 0.72 + half_lambert * 0.28);
    var lit = frame.ambient.rgb * sky + vec3<f32>(direct) + vec3<f32>(spec);

    // Dynamic spell point light (e.g. Shadowbolt crimson-violet illumination on terrain & enemies).
    if (frame.point_light_pos.w > 0.01 && frame.point_light_color.w > 0.01) {
        let to_p = frame.point_light_pos.xyz - in.world;
        let p_dist = length(to_p);
        let rad = frame.point_light_pos.w;
        if (p_dist < rad) {
            let p_dir = to_p / max(p_dist, 1e-4);
            let atten = pow(1.0 - p_dist / rad, 2.0);
            let p_ndl = max(dot(n, p_dir), 0.0) * 0.8 + 0.2;
            lit = lit + frame.point_light_color.rgb * (frame.point_light_color.w * atten * p_ndl);
        }
    }

    let base_rgb = albedo.rgb * lit;

    // Gothic atmospheric distance fog synchronized with DayNightCycle.
    let dist = length(frame.camera_pos.xyz - in.world);
    let fog_factor = clamp(1.0 - exp(-dist * frame.fog_color.w), 0.0, 0.78);
    let rgb = mix(base_rgb, frame.fog_color.rgb, fog_factor);
    return vec4<f32>(rgb, albedo.a);
}

@fragment
fn fs_main(in: In) -> @location(0) vec4<f32> {
    return shade(in, textureSample(albedo_map, albedo_sampler, in.uv));
}

@fragment
fn fs_cutout(in: In) -> @location(0) vec4<f32> {
    let albedo = textureSample(albedo_map, albedo_sampler, in.uv);
    if (albedo.a < 0.5) {
        discard;
    }
    return shade(in, albedo);
}

// Additive glowing energy VFX fragment shader (Shadowbolt core, crimson-violet aura & sparks).
@fragment
fn fs_vfx_additive(in: In) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let v = normalize(frame.camera_pos.xyz - in.world);
    let rim = abs(dot(n, v));
    let core = pow(rim, 1.4);
    let tint = textureSample(albedo_map, albedo_sampler, in.uv).rgb;
    let hot = mix(tint * 1.6, vec3<f32>(1.0, 0.82, 0.96), pow(rim, 4.0));
    return vec4<f32>(hot * core * 1.45, core * 0.92);
}
