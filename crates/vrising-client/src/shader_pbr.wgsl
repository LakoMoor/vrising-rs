// 1:1 V Rising wgpu Cook-Torrance GGX PBR + 2048x2048 PCF Directional Shadow Map
// + 4 Dynamic Point Lights + Foliage Wind Sway + ACES Filmic Tone-Mapping + Additive VFX shader.

struct Frame {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,             // xyz = pos, w = elapsed time (seconds) for wind/shimmer
    light_dir: vec4<f32>,              // xyz = sun/moon dir, w = directional strength
    ambient: vec4<f32>,                // rgb = hemisphere ambient, w = unused
    fog_color: vec4<f32>,              // rgb = fog color, w = fog density
    point_light_pos: array<vec4<f32>, 4>,   // xyz = world pos, w = radius (<= 0 disables)
    point_light_color: array<vec4<f32>, 4>, // rgb = color, w = intensity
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

// Wind-animated vertex entry for cutout foliage & branches.
@vertex
fn vs_cutout_wind(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) model_col0: vec4<f32>,
    @location(4) model_col1: vec4<f32>,
    @location(5) model_col2: vec4<f32>,
    @location(6) model_col3: vec4<f32>,
) -> In {
    let model = mat4x4<f32>(model_col0, model_col1, model_col2, model_col3);
    var world = model * vec4<f32>(position, 1.0);
    let t = frame.camera_pos.w;
    let sway = sin(t * 2.1 + world.x * 0.45 + world.z * 0.35) * 0.06 * clamp(position.y * 0.35, 0.0, 1.0);
    world.x = world.x + sway;
    world.z = world.z + sway * 0.6;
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

fn ggx_specular(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32) -> f32 {
    let h = normalize(l + v);
    let ndh = max(dot(n, h), 0.0);
    let ndv = max(dot(n, v), 0.001);
    let ndl = max(dot(n, l), 0.001);
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let d = a2 / (3.14159265 * denom * denom + 1e-4);
    let f = 0.04 + 0.96 * pow(1.0 - max(dot(h, v), 0.0), 5.0);
    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let gv = ndv / (ndv * (1.0 - k) + k);
    let gl = ndl / (ndl * (1.0 - k) + k);
    return (d * f * gv * gl) / (4.0 * ndv * ndl + 1e-4);
}

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn shade(in: In, albedo: vec4<f32>) -> vec4<f32> {
    let n = normalize(in.normal);
    let l = normalize(frame.light_dir.xyz);
    let v = normalize(frame.camera_pos.xyz - in.world);

    let ndl = max(dot(n, l), 0.0);
    let half_lambert = dot(n, l) * 0.5 + 0.5;
    let shadow = sample_shadow_pcf(in.shadow_pos, n, l);
    let roughness = 0.58;
    let spec = ggx_specular(n, v, l, roughness) * 0.55 * shadow * frame.light_dir.w;

    // Gothic hemisphere sky/ground ambient + subtle moonlit rim light on silhouettes.
    let sky_t = n.y * 0.5 + 0.5;
    let hemi = mix(frame.ambient.rgb * 0.42, frame.ambient.rgb * 1.15, sky_t);
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.4) * 0.16 * frame.ambient.rgb;
    let direct = frame.light_dir.w * mix(0.20, 1.0, shadow) * (ndl * 0.76 + half_lambert * 0.24);
    var lit = hemi + vec3<f32>(direct) + rim;
    var spec_acc = vec3<f32>(spec);

    // Up to 4 simultaneous dynamic point lights (Shadowbolt, Castle Heart, Hit flashes).
    for (var idx = 0u; idx < 4u; idx = idx + 1u) {
        let lp = frame.point_light_pos[idx];
        let lc = frame.point_light_color[idx];
        if (lp.w > 0.01 && lc.w > 0.01) {
            let to_p = lp.xyz - in.world;
            let p_dist = length(to_p);
            if (p_dist < lp.w) {
                let p_dir = to_p / max(p_dist, 1e-4);
                let atten = pow(1.0 - p_dist / lp.w, 2.0);
                let p_ndl = max(dot(n, p_dir), 0.0) * 0.82 + 0.18;
                lit = lit + lc.rgb * (lc.w * atten * p_ndl);
                spec_acc = spec_acc + lc.rgb * (ggx_specular(n, v, p_dir, 0.42) * lc.w * atten * 0.5);
            }
        }
    }

    let hdr = albedo.rgb * lit + spec_acc;

    // Gothic atmospheric distance fog synchronized with DayNightCycle.
    let dist = length(frame.camera_pos.xyz - in.world);
    let fog_factor = clamp(1.0 - exp(-dist * frame.fog_color.w), 0.0, 0.82);
    let fogged = mix(hdr, frame.fog_color.rgb, fog_factor);

    // ACES Filmic Tone-Mapping for rich V Rising dark-gothic contrast.
    let mapped = aces_filmic(fogged * 1.18);
    return vec4<f32>(mapped, albedo.a);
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

// Additive glowing energy VFX fragment shader (Shadowbolt core, Castle Heart aura & sparks).
@fragment
fn fs_vfx_additive(in: In) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let v = normalize(frame.camera_pos.xyz - in.world);
    let rim = abs(dot(n, v));
    let core = pow(rim, 1.35);
    let tint = textureSample(albedo_map, albedo_sampler, in.uv).rgb;
    let hot = mix(tint * 1.7, vec3<f32>(1.0, 0.84, 0.96), pow(rim, 3.8));
    return vec4<f32>(hot * core * 1.55, core * 0.92);
}
