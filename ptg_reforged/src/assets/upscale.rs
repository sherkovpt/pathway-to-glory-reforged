//! Authentic 4x HD upscaling for Pathway to Glory sprites & UI assets.
//! Implements edge-directed EPX / Scale2x applied twice (1x -> 2x -> 4x) with
//! perceptual color-distance tolerance (xBR/HQ-inspired) so diagonal WWII silhouettes,
//! faces, medals, flags, and terrain details become razor-sharp 4x HD while keeping
//! the exact authentic hand-painted palette and aesthetic of the original game.

#[inline]
fn color_close(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
    let da = (a[3] as i32 - b[3] as i32).abs();
    if da > tol * 2 {
        return false;
    }
    let dr = (a[0] as i32 - b[0] as i32).abs();
    let dg = (a[1] as i32 - b[1] as i32).abs();
    let db = (a[2] as i32 - b[2] as i32).abs();
    dr + dg + db <= tol
}

#[inline]
fn blend2(a: [u8; 4], b: [u8; 4]) -> [u8; 4] {
    [
        ((a[0] as u16 + b[0] as u16) >> 1) as u8,
        ((a[1] as u16 + b[1] as u16) >> 1) as u8,
        ((a[2] as u16 + b[2] as u16) >> 1) as u8,
        ((a[3] as u16 + b[3] as u16) >> 1) as u8,
    ]
}

#[inline]
fn get_px(src: &[u8], w: usize, h: usize, x: isize, y: isize) -> [u8; 4] {
    let cx = x.clamp(0, (w as isize) - 1) as usize;
    let cy = y.clamp(0, (h as isize) - 1) as usize;
    let o = (cy * w + cx) * 4;
    [src[o], src[o + 1], src[o + 2], src[o + 3]]
}

/// One pass of perceptual Scale2x / HQ-EPX (2x width, 2x height).
pub fn upscale_epx_2x(src: &[u8], w: usize, h: usize, tol: i32) -> (usize, usize, Vec<u8>) {
    let nw = w * 2;
    let nh = h * 2;
    let mut dst = vec![0u8; nw * nh * 4];
    for y in 0..h {
        let iy = y as isize;
        for x in 0..w {
            let ix = x as isize;
            let p = get_px(src, w, h, ix, iy);
            let a = get_px(src, w, h, ix, iy - 1); // N
            let b = get_px(src, w, h, ix + 1, iy); // E
            let c = get_px(src, w, h, ix - 1, iy); // W
            let d = get_px(src, w, h, ix, iy + 1); // S

            let mut p0 = p;
            let mut p1 = p;
            let mut p2 = p;
            let mut p3 = p;

            if !color_close(c, b, tol) && !color_close(a, d, tol) {
                if color_close(c, a, tol) {
                    p0 = blend2(c, a);
                }
                if color_close(a, b, tol) {
                    p1 = blend2(a, b);
                }
                if color_close(d, c, tol) {
                    p2 = blend2(d, c);
                }
                if color_close(b, d, tol) {
                    p3 = blend2(b, d);
                }
            }

            let o0 = ((y * 2) * nw + (x * 2)) * 4;
            let o1 = o0 + 4;
            let o2 = ((y * 2 + 1) * nw + (x * 2)) * 4;
            let o3 = o2 + 4;
            dst[o0..o0 + 4].copy_from_slice(&p0);
            dst[o1..o1 + 4].copy_from_slice(&p1);
            dst[o2..o2 + 4].copy_from_slice(&p2);
            dst[o3..o3 + 4].copy_from_slice(&p3);
        }
    }
    (nw, nh, dst)
}

/// Full 4x HD edge-directed upscale (EPX-2x twice -> 4x width, 4x height).
pub fn upscale_4x_hd(src: &[u8], w: usize, h: usize) -> (usize, usize, Vec<u8>) {
    let (w2, h2, mid) = upscale_epx_2x(src, w, h, 42);
    upscale_epx_2x(&mid, w2, h2, 24)
}

/// GLSL vertex shader for real-time 2.5D HD Remaster rendering:
/// passes world-space XY coordinates for dynamic combat lighting & animated water waves!
pub const XBR_HD_VERTEX_SHADER: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;

varying highp vec2 uv;
varying lowp vec4 color;
varying highp vec2 v_world;

uniform mat4 Model;
uniform mat4 Projection;

void main() {
    gl_Position = Projection * Model * vec4(position, 1.0);
    color = color0 / 255.0;
    uv = texcoord;
    v_world = position.xy;
}
"#;

/// GLSL fragment shader for 2.5D HD Remaster:
/// - Real-time edge-directed xBR 4x HD filtering (or Classic Crisp Pixel via [F2])
/// - Procedural Sobel bump-mapping + directional WWII sun lighting
/// - Animated water ripples & sunlit specular glints on sea/river terrain
/// - Up to 4 real-time dynamic battlefield point lights (explosions, muzzle flashes, flames)
/// - Theater-specific WWII cinematic color grading
pub const XBR_HD_FRAGMENT_SHADER: &str = r#"#version 100
precision highp float;

varying highp vec2 uv;
varying lowp vec4 color;
varying highp vec2 v_world;

uniform sampler2D Texture;
uniform vec2 TexSize;
uniform float Mode;         // 0.0 = 2.5D HD Remaster, 1.0 = 4x Crisp Pixel
uniform vec2 TileRepeat;    // (repeat_u, repeat_v): 1.0 = repeat, 0.0 = clamp
uniform float UvMaxY;       // 1.0 normally; < 1.0 clips trench boots cleanly inside xBR kernel
uniform float IsWater;      // 1.0 = animated sea/river water terrain
uniform float BumpStrength; // 0.0..1.0 procedural normal relief intensity
uniform float Time;
uniform vec3 SunTint;       // Theater atmospheric light tint
uniform vec4 Light0;        // (wx, wy_vis, radius, intensity)
uniform vec3 LightCol0;
uniform vec4 Light1;
uniform vec3 LightCol1;
uniform vec4 Light2;
uniform vec3 LightCol2;
uniform vec4 Light3;
uniform vec3 LightCol3;

float cdist(vec4 a, vec4 b) {
    vec3 d = abs(a.rgb - b.rgb);
    return d.r * 0.30 + d.g * 0.59 + d.b * 0.11 + abs(a.a - b.a) * 1.2;
}

float luma(vec3 c) {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

float hash21(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float vnoise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + vec2(1.0, 0.0));
    float c = hash21(i + vec2(0.0, 1.0));
    float d = hash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

vec2 wrap_uv(vec2 p) {
    float ux = (TileRepeat.x > 0.5) ? fract(p.x) : clamp(p.x, 0.0005, 0.9995);
    float uy = (TileRepeat.y > 0.5) ? fract(p.y) : clamp(p.y, 0.0005, min(0.9995, UvMaxY));
    return vec2(ux, uy);
}

vec3 eval_point_light(vec4 lp, vec3 lc, vec3 N) {
    if (lp.w <= 0.001 || lp.z <= 1.0) {
        return vec3(0.0);
    }
    vec2 dv = lp.xy - v_world;
    float d2 = dot(dv, dv);
    float r2 = lp.z * lp.z;
    if (d2 >= r2) {
        return vec3(0.0);
    }
    float dist = sqrt(d2);
    float att = 1.0 - dist / lp.z;
    att = att * att * lp.w;
    vec3 ldir = normalize(vec3(dv, 34.0));
    float ndl = max(dot(N, ldir), 0.32);
    return lc * att * ndl;
}

vec4 blend_edge(vec4 e, vec4 nb, float t) {
    if (e.a < 0.05 && nb.a > 0.05) {
        return vec4(nb.rgb, mix(e.a, nb.a, t));
    }
    if (nb.a < 0.05 && e.a > 0.05) {
        return vec4(e.rgb, mix(e.a, nb.a, t));
    }
    return mix(e, nb, t);
}

// Premultiplied-alpha mix so transparent texels (whose RGB is undefined/black) never darken edges.
vec4 pm_mix(vec4 a, vec4 b, float t) {
    vec4 pa = vec4(a.rgb * a.a, a.a);
    vec4 pb = vec4(b.rgb * b.a, b.a);
    vec4 r = mix(pa, pb, t);
    return (r.a > 0.001) ? vec4(r.rgb / r.a, r.a) : vec4(mix(a.rgb, b.rgb, t), r.a);
}

float luma_masked(vec4 n, vec4 fallback) {
    return (n.a >= 0.5) ? luma(n.rgb) : luma(fallback.rgb);
}

void main() {
    vec2 suv = wrap_uv(uv);
    if (Mode > 0.5 || TexSize.x < 2.0) {
        // 4x Crisp Pixel mode (exact nearest texel)
        vec2 p = wrap_uv((floor(suv * TexSize) + 0.5) / TexSize);
        gl_FragColor = texture2D(Texture, p) * color;
        return;
    }

    // Real-time xBR / EPX-inspired subpixel edge-aware 4x HD filter
    vec2 texel = 1.0 / TexSize;
    vec2 pos = suv * TexSize;
    vec2 base = floor(pos);
    vec2 f = fract(pos);
    vec2 center = wrap_uv((base + 0.5) / TexSize);

    vec4 E = texture2D(Texture, center);
    vec4 B = texture2D(Texture, wrap_uv(center + vec2(0.0, -texel.y))); // N
    vec4 H = texture2D(Texture, wrap_uv(center + vec2(0.0,  texel.y))); // S
    vec4 D = texture2D(Texture, wrap_uv(center + vec2(-texel.x, 0.0))); // W
    vec4 F = texture2D(Texture, wrap_uv(center + vec2( texel.x, 0.0))); // E

    // Sharp-bilinear base: smooth between texels (no 4x4 blocks on terrain/sprites) while the
    // steepened weights keep each texel's core crisp. The xBR diagonal rules below refine edges.
    vec2 dir = vec2(f.x < 0.5 ? -1.0 : 1.0, f.y < 0.5 ? -1.0 : 1.0);
    vec4 Nx = (dir.x < 0.0) ? D : F;
    vec4 Ny = (dir.y < 0.0) ? B : H;
    vec4 Nd = texture2D(Texture, wrap_uv(center + dir * texel));
    vec2 wgt = clamp(abs(f - 0.5) * 1.30 - 0.04, 0.0, 0.5);
    vec4 res = pm_mix(pm_mix(E, Nx, wgt.x), pm_mix(Ny, Nd, wgt.x), wgt.y);
    float tol = 0.22;

    if (cdist(D, F) > tol && cdist(B, H) > tol) {
        if (f.x + f.y < 0.5 && cdist(D, B) < tol) {
            float w = smoothstep(0.5, 0.2, f.x + f.y);
            res = blend_edge(res, 0.5 * (D + B), w * 0.85);
        } else if ((1.0 - f.x) + f.y < 0.5 && cdist(B, F) < tol) {
            float w = smoothstep(0.5, 0.2, (1.0 - f.x) + f.y);
            res = blend_edge(res, 0.5 * (B + F), w * 0.85);
        } else if (f.x + (1.0 - f.y) < 0.5 && cdist(H, D) < tol) {
            float w = smoothstep(0.5, 0.2, f.x + (1.0 - f.y));
            res = blend_edge(res, 0.5 * (H + D), w * 0.85);
        } else if ((1.0 - f.x) + (1.0 - f.y) < 0.5 && cdist(F, H) < tol) {
            float w = smoothstep(0.5, 0.2, (1.0 - f.x) + (1.0 - f.y));
            res = blend_edge(res, 0.5 * (F + H), w * 0.85);
        }
    }

    // Alpha-masked unsharp micro-contrast to counter 12-bit muddiness without bright silhouette halos
    if (res.a > 0.5) {
        vec3 b_rgb = (B.a >= 0.5) ? B.rgb : res.rgb;
        vec3 h_rgb = (H.a >= 0.5) ? H.rgb : res.rgb;
        vec3 d_rgb = (D.a >= 0.5) ? D.rgb : res.rgb;
        vec3 f_rgb = (F.a >= 0.5) ? F.rgb : res.rgb;
        vec3 avg4 = 0.25 * (b_rgb + h_rgb + d_rgb + f_rgb);
        res.rgb = clamp(res.rgb + (res.rgb - avg4) * 0.16, 0.0, 1.0);
    }

    // Alpha-masked procedural Sobel bump-mapped normal & directional WWII sunlight
    vec3 N = vec3(0.0, 0.0, 1.0);
    if (BumpStrength > 0.01 && res.a > 0.5) {
        float gx = (luma_masked(D, E) - luma_masked(F, E)) * BumpStrength * 3.2;
        float gy = (luma_masked(B, E) - luma_masked(H, E)) * BumpStrength * 3.2;
        N = normalize(vec3(gx, gy, 1.0));
        vec3 sunDir = normalize(vec3(-0.56, -0.44, 0.70));
        float ndl = clamp(dot(N, sunDir), 0.45, 1.15);
        float relief = mix(1.0, ndl / 0.74, BumpStrength * 0.72);
        res.rgb *= relief;
    }

    // Ground detail: two octaves of world-anchored micro-variation give magnified terrain fine,
    // crisp grain instead of flat smeared texels (tiled ground only; sprites/props untouched).
    if (TileRepeat.x > 0.5 && IsWater < 0.5 && res.a > 0.5) {
        float dn = vnoise(v_world * 0.85) * 0.55 + vnoise(v_world * 2.6 + 17.0) * 0.45;
        float lum = luma(res.rgb);
        // Stronger on mid tones (dirt, grass), gentle on very dark/bright areas.
        float amt = 0.085 * (1.0 - abs(lum - 0.45) * 1.2);
        res.rgb = clamp(res.rgb * (1.0 + (dn - 0.5) * amt), 0.0, 1.0);
    }

    // Calm, organic water shimmer (dual-layer drifting value noise, excluding bright snow/ice riverbanks!)
    if (IsWater > 0.5) {
        // Protect sand, rocks, white seafoam AND snowy/icy riverbanks (`rem-water-2.tc`)
        float water_mask = smoothstep(0.06, 0.16, res.b - res.r) * (1.0 - smoothstep(0.62, 0.82, luma(res.rgb)));
        vec2 wp = v_world * vec2(0.028, 0.048);
        float n1 = vnoise(wp + vec2(Time * 0.24, Time * 0.12));
        float n2 = vnoise(wp * 1.85 - vec2(Time * 0.18, -Time * 0.15));
        float shimmer = n1 * n2;
        float glint = smoothstep(0.44, 0.78, shimmer) * water_mask;
        float depth_shift = (n1 - 0.5) * 0.055 * water_mask;
        res.rgb = clamp(res.rgb + vec3(depth_shift * 0.7, depth_shift * 0.9, depth_shift * 1.1), 0.0, 1.0);
        res.rgb += SunTint * (glint * 0.085);
    }

    // Theater atmospheric tint + gentle WWII filmic contrast
    vec3 col = res.rgb * color.rgb * SunTint;

    // Accumulate real-time dynamic battlefield combat lights (explosions, muzzle flashes, flames)
    if (BumpStrength > 0.005) {
        vec3 dyn = eval_point_light(Light0, LightCol0, N)
                 + eval_point_light(Light1, LightCol1, N)
                 + eval_point_light(Light2, LightCol2, N)
                 + eval_point_light(Light3, LightCol3, N);
        col += col * dyn * 1.15 + dyn * 0.24;
    }

    // Soft shoulder tone-mapping so intense explosion highlights glow cleanly
    col = col / (1.0 + max(col - vec3(0.85), vec3(0.0)) * 0.65);

    gl_FragColor = vec4(clamp(col, 0.0, 1.0), res.a * color.a);
}
"#;
