//! Procedural HD "materials" for the menus and HUD.
//!
//! The original N-Gage UI art (`Bg.tc`, `Header2.tc`, `2line-*-badge.tc`, `*-soft-badge.tc`,
//! `Game-overlay.tc`…) is only 176 px wide, so stretched to a 1080p/4K screen it turns into a blurry,
//! blocky smear. Instead of upscaling it, we synthesise tileable textures with the *same palette and
//! feel* (weathered khaki concrete, dark water-stained grunge, film grain) once at startup, map them
//! 1 texel : 1 screen pixel so they stay razor sharp at any resolution, and cut every plate, tab and
//! soft-key out of them as vector polygons with crisp bevels and soft drop shadows.

use macroquad::miniquad::TextureWrap;
use macroquad::prelude::*;
use std::cell::RefCell;

const TILE: usize = 512;
const GRAIN_TILE: usize = 256;

#[derive(Clone)]
struct Skin {
    concrete: Texture2D,
    grunge: Texture2D,
    grain: Texture2D,
}

thread_local! {
    static SKIN: RefCell<Option<Skin>> = const { RefCell::new(None) };
}

fn skin() -> Skin {
    SKIN.with(|s| {
        let mut s = s.borrow_mut();
        if s.is_none() {
            *s = Some(Skin {
                concrete: make_texture(TILE, &gen_concrete()),
                grunge: make_texture(TILE, &gen_grunge()),
                grain: make_texture(GRAIN_TILE, &gen_grain()),
            });
        }
        s.clone().unwrap()
    })
}

fn make_texture(size: usize, rgba: &[u8]) -> Texture2D {
    let tex = Texture2D::from_rgba8(size as u16, size as u16, rgba);
    tex.set_filter(FilterMode::Linear);
    // SAFETY: only touches the GL wrap state of a texture we own, on the render thread.
    let ctx = unsafe { get_internal_gl() }.quad_context;
    ctx.texture_set_wrap(tex.raw_miniquad_id(), TextureWrap::Repeat, TextureWrap::Repeat);
    tex
}

// ---------------------------------------------------------------------------------------------
// Tileable noise
// ---------------------------------------------------------------------------------------------

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393)
        ^ (y as u32).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0x00FF_FFFF) as f32 / 16_777_215.0
}

/// Value noise on a lattice that wraps every `px` × `py` cells (so the result tiles).
fn vnoise(x: f32, y: f32, px: i32, py: i32, seed: u32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - xi as f32, y - yi as f32);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let g = |ix: i32, iy: i32| hash(ix.rem_euclid(px), iy.rem_euclid(py), seed);
    let a = g(xi, yi) + (g(xi + 1, yi) - g(xi, yi)) * sx;
    let b = g(xi, yi + 1) + (g(xi + 1, yi + 1) - g(xi, yi + 1)) * sx;
    a + (b - a) * sy
}

/// Fractal noise in `[0,1]` for `u, v ∈ [0,1)`, tiling on the unit square.
fn fbm(u: f32, v: f32, px: i32, py: i32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut norm) = (0.0, 1.0, 0.0);
    let (mut fx, mut fy) = (px, py);
    for o in 0..octaves {
        sum += amp * vnoise(u * fx as f32, v * fy as f32, fx, fy, seed.wrapping_add(o * 101));
        norm += amp;
        amp *= 0.5;
        fx *= 2;
        fy *= 2;
    }
    sum / norm
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Weathered khaki-grey cast concrete (palette sampled from `2line-over-badge.tc` / `Header2.tc`).
fn gen_concrete() -> Vec<u8> {
    let mut out = vec![0u8; TILE * TILE * 4];
    for y in 0..TILE {
        for x in 0..TILE {
            let (u, v) = (x as f32 / TILE as f32, y as f32 / TILE as f32);
            let mottle = fbm(u, v, 4, 4, 5, 11) - 0.5;
            let stain = fbm(u, v, 3, 3, 4, 23);
            let streak = fbm(u, v, 6, 1, 3, 37) - 0.5; // long vertical rain streaks
            let fine = hash(x as i32, y as i32, 41) - 0.5;
            let pit = hash(x as i32, y as i32, 53);
            let mut l = 1.0 + mottle * 0.30 + streak * 0.10 + fine * 0.10;
            if stain > 0.58 {
                l -= (stain - 0.58) * 0.85;
            }
            if pit > 0.988 {
                l -= 0.28;
            } else if pit < 0.008 {
                l += 0.16;
            }
            // Warm brownish tint where it is stained/darker, cooler grey where clean.
            let warm = ((1.0 - l) * 0.6).clamp(0.0, 0.25);
            let (r, g, b) = (0.63 * l, 0.61 * l - warm * 0.03, 0.52 * l - warm * 0.10);
            let o = (y * TILE + x) * 4;
            out[o] = to_u8(r);
            out[o + 1] = to_u8(g);
            out[o + 2] = to_u8(b);
            out[o + 3] = 255;
        }
    }
    out
}

/// Dark olive-brown water-stained grunge (palette of `Bg.tc`).
fn gen_grunge() -> Vec<u8> {
    let mut out = vec![0u8; TILE * TILE * 4];
    for y in 0..TILE {
        for x in 0..TILE {
            let (u, v) = (x as f32 / TILE as f32, y as f32 / TILE as f32);
            let base = fbm(u, v, 3, 3, 6, 71);
            let drip = fbm(u, v, 9, 2, 4, 83) - 0.5;
            let blot = fbm(u, v, 5, 5, 4, 97);
            let fine = hash(x as i32, y as i32, 101) - 0.5;
            let mut l = 0.70 + (base - 0.5) * 0.75 + drip * 0.30 + fine * 0.12;
            if blot > 0.62 {
                l -= (blot - 0.62) * 1.2;
            }
            let l = l.clamp(0.15, 1.3);
            let o = (y * TILE + x) * 4;
            out[o] = to_u8(0.30 * l);
            out[o + 1] = to_u8(0.27 * l);
            out[o + 2] = to_u8(0.19 * l);
            out[o + 3] = 255;
        }
    }
    out
}

/// Monochrome film grain: random light/dark specks with low alpha.
fn gen_grain() -> Vec<u8> {
    let mut out = vec![0u8; GRAIN_TILE * GRAIN_TILE * 4];
    for y in 0..GRAIN_TILE {
        for x in 0..GRAIN_TILE {
            let n = hash(x as i32, y as i32, 131);
            let o = (y * GRAIN_TILE + x) * 4;
            let light = n > 0.5;
            let c = if light { 255 } else { 0 };
            out[o] = c;
            out[o + 1] = c;
            out[o + 2] = c;
            out[o + 3] = to_u8((n - 0.5).abs() * 2.0 * 0.11);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Vector shapes
// ---------------------------------------------------------------------------------------------

/// Plate silhouettes, all modelled on the original N-Gage badge art.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Plain rectangle with tiny chamfered corners.
    Rect,
    /// Selected menu item (`2line-over-badge.tc`): the top edge steps down on the right.
    Tab,
    /// Left soft key (`L-soft-badge.tc`): right end slanted.
    SoftLeft,
    /// Right soft key (`R-soft-badge.tc`): left end slanted.
    SoftRight,
    /// Header banner (`Header2.tc`): torn, jagged bottom edge.
    Torn,
}

fn shape_points(shape: Shape, x: f32, y: f32, w: f32, h: f32) -> Vec<Vec2> {
    let c = 2.5f32.min(h * 0.2);
    match shape {
        Shape::Rect => vec![
            vec2(x + c, y),
            vec2(x + w - c, y),
            vec2(x + w, y + c),
            vec2(x + w, y + h - c),
            vec2(x + w - c, y + h),
            vec2(x + c, y + h),
            vec2(x, y + h - c),
            vec2(x, y + c),
        ],
        Shape::Tab => {
            let s = (h * 0.20).clamp(4.0, 10.0);
            let k = x + w * 0.72;
            vec![
                vec2(x + c, y),
                vec2(k, y),
                vec2(k + s * 1.4, y + s),
                vec2(x + w - c, y + s),
                vec2(x + w, y + s + c),
                vec2(x + w, y + h - c),
                vec2(x + w - c, y + h),
                vec2(x + c, y + h),
                vec2(x, y + h - c),
                vec2(x, y + c),
            ]
        }
        Shape::SoftLeft => {
            let k = (h * 0.55).min(w * 0.3);
            vec![vec2(x, y), vec2(x + w, y), vec2(x + w - k, y + h), vec2(x, y + h)]
        }
        Shape::SoftRight => {
            let k = (h * 0.55).min(w * 0.3);
            vec![vec2(x + k, y), vec2(x + w, y), vec2(x + w, y + h), vec2(x, y + h)]
        }
        Shape::Torn => {
            let mut pts = vec![vec2(x, y), vec2(x + w, y)];
            // Jagged bottom edge, right -> left, deterministic per width so it doesn't flicker.
            let seed = w as i32;
            let mut px = x + w;
            let mut i = 0;
            pts.push(vec2(px, y + h - 3.0));
            while px > x + 8.0 {
                px -= 5.0 + hash(i, seed, 7) * 11.0;
                let tear = hash(i, seed, 13);
                let dy = if tear > 0.86 { 6.0 } else { tear * 3.5 };
                pts.push(vec2(px.max(x), y + h - dy));
                i += 1;
            }
            pts.push(vec2(x, y + h - 2.0));
            pts
        }
    }
}

fn shade(c: Color, k: f32) -> Color {
    Color::new(c.r * k, c.g * k, c.b * k, c.a)
}

/// Fills a star-shaped polygon with `tex` tiled 1:1 in screen space, with a top→bottom light gradient.
fn fill_poly(tex: &Texture2D, pts: &[Vec2], tile: f32, tint: Color, y0: f32, h: f32, grad: f32) {
    if pts.len() < 3 {
        return;
    }
    let cx = pts.iter().map(|p| p.x).sum::<f32>() / pts.len() as f32;
    let cy = y0 + h * 0.35;
    let vert = |p: Vec2| {
        let t = ((p.y - y0) / h.max(1.0)).clamp(0.0, 1.0);
        let col = shade(tint, 1.0 + grad * (0.5 - t));
        Vertex::new(p.x, p.y, 0.0, p.x / tile, p.y / tile, col)
    };
    let mut vertices = Vec::with_capacity(pts.len() + 1);
    vertices.push(vert(vec2(cx, cy)));
    vertices.extend(pts.iter().map(|&p| vert(p)));
    let n = pts.len() as u16;
    let mut indices = Vec::with_capacity(pts.len() * 3);
    for i in 0..n {
        indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % n]);
    }
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: Some(tex.clone()),
    });
}

fn fill_poly_flat(pts: &[Vec2], col: Color) {
    if pts.len() < 3 {
        return;
    }
    let cx = pts.iter().map(|p| p.x).sum::<f32>() / pts.len() as f32;
    let cy = pts.iter().map(|p| p.y).sum::<f32>() / pts.len() as f32;
    let mut vertices = vec![Vertex::new(cx, cy, 0.0, 0.0, 0.0, col)];
    vertices.extend(pts.iter().map(|p| Vertex::new(p.x, p.y, 0.0, 0.0, 0.0, col)));
    let n = pts.len() as u16;
    let mut indices = Vec::new();
    for i in 0..n {
        indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % n]);
    }
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: None,
    });
}

/// Embossed bevel: edges facing the light (top-left) get a catch-light, the others a dark rim.
fn bevel(pts: &[Vec2], strength: f32, inset_too: bool) {
    let n = pts.len();
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let d = b - a;
        let len = d.length();
        if len < 0.5 {
            continue;
        }
        // Points are clockwise on screen, so (dy, -dx) is the outward normal.
        let nrm = vec2(d.y, -d.x) / len;
        let lit = -(nrm.x * 0.55 + nrm.y * 0.83);
        let col = if lit > 0.15 {
            Color::new(1.0, 0.96, 0.84, 0.50 * strength * lit.min(1.0))
        } else {
            Color::new(0.02, 0.02, 0.015, 0.85 * strength * (0.4 + (-lit).max(0.0) * 0.6))
        };
        let inward = -nrm * 0.75;
        draw_line(a.x + inward.x, a.y + inward.y, b.x + inward.x, b.y + inward.y, 1.5, col);
        if inset_too {
            let inward2 = -nrm * 2.4;
            draw_line(
                a.x + inward2.x,
                a.y + inward2.y,
                b.x + inward2.x,
                b.y + inward2.y,
                1.0,
                Color::new(col.r, col.g, col.b, col.a * 0.35),
            );
        }
    }
}

fn offset(pts: &[Vec2], d: Vec2) -> Vec<Vec2> {
    pts.iter().map(|&p| p + d).collect()
}

// ---------------------------------------------------------------------------------------------
// Public drawing API
// ---------------------------------------------------------------------------------------------

/// A weathered concrete plate (buttons, banners, HUD chassis). `tint` multiplies the material,
/// exactly like the old code tinted the original badge textures, so existing colour choices carry over.
pub fn concrete_plate(shape: Shape, x: f32, y: f32, w: f32, h: f32, tint: Color, shadow: bool) {
    if w < 2.0 || h < 2.0 {
        return;
    }
    let sk = skin();
    let pts = shape_points(shape, x, y, w, h);
    if shadow {
        fill_poly_flat(&offset(&pts, vec2(4.0, 5.0)), Color::new(0.0, 0.0, 0.0, 0.22 * tint.a));
        fill_poly_flat(&offset(&pts, vec2(2.0, 2.5)), Color::new(0.0, 0.0, 0.0, 0.38 * tint.a));
    }
    fill_poly(&sk.concrete, &pts, TILE as f32, tint, y, h, 0.22);
    bevel(&pts, tint.a, h >= 26.0);
}

/// Dark grunge panel with a brass double frame, corner brackets and rivets.
pub fn dark_panel(x: f32, y: f32, w: f32, h: f32) {
    if w < 4.0 || h < 4.0 {
        return;
    }
    let sk = skin();
    // Soft two-step drop shadow
    draw_rectangle(x + 6.0, y + 7.0, w, h, Color::new(0.0, 0.0, 0.0, 0.22));
    draw_rectangle(x + 3.0, y + 3.0, w, h, Color::new(0.0, 0.0, 0.0, 0.32));
    let pts = shape_points(Shape::Rect, x, y, w, h);
    fill_poly(&sk.grunge, &pts, TILE as f32, Color::new(0.50, 0.49, 0.47, 0.93), y, h, 0.30);
    // Inner glow at the top edge (light falling in) and darkening at the bottom
    draw_rectangle(x + 2.0, y + 2.0, w - 4.0, 2.0, Color::new(0.95, 0.88, 0.62, 0.10));
    draw_rectangle(x + 2.0, y + h - 10.0, w - 4.0, 8.0, Color::new(0.0, 0.0, 0.0, 0.14));
    // Frame: dark outer rim, brass line, dark inner rim
    draw_rectangle_lines(x, y, w, h, 1.0, Color::new(0.02, 0.02, 0.015, 0.95));
    draw_rectangle_lines(x + 1.0, y + 1.0, w - 2.0, h - 2.0, 1.5, Color::new(0.62, 0.55, 0.38, 0.85));
    draw_rectangle_lines(x + 3.5, y + 3.5, w - 7.0, h - 7.0, 1.0, Color::new(0.03, 0.03, 0.02, 0.70));
    draw_rectangle_lines(x + 5.0, y + 5.0, w - 10.0, h - 10.0, 1.0, Color::new(0.80, 0.72, 0.50, 0.12));
    // Brass corner brackets with rivets
    let l = (w.min(h) * 0.12).clamp(8.0, 18.0);
    let brass = Color::new(0.80, 0.68, 0.40, 0.95);
    let brass_dk = Color::new(0.20, 0.16, 0.08, 0.95);
    for (cx, cy, sx, sy) in [(x, y, 1.0, 1.0), (x + w, y, -1.0, 1.0), (x, y + h, 1.0, -1.0), (x + w, y + h, -1.0, -1.0)] {
        let (ox, oy) = (cx + sx * 1.5, cy + sy * 1.5);
        draw_rectangle(ox.min(ox + sx * l), oy.min(oy + sy * 3.0), l, 3.0, brass_dk);
        draw_rectangle(ox.min(ox + sx * 3.0), oy.min(oy + sy * l), 3.0, l, brass_dk);
        draw_line(ox, oy + sy * 0.5, ox + sx * l, oy + sy * 0.5, 1.2, brass);
        draw_line(ox + sx * 0.5, oy, ox + sx * 0.5, oy + sy * l, 1.2, brass);
        let (rx, ry) = (cx + sx * 6.5, cy + sy * 6.5);
        draw_circle(rx + 0.6, ry + 0.8, 2.3, Color::new(0.0, 0.0, 0.0, 0.6));
        draw_circle(rx, ry, 2.1, Color::new(0.55, 0.46, 0.27, 1.0));
        draw_circle(rx - 0.6, ry - 0.6, 0.9, Color::new(1.0, 0.93, 0.70, 0.85));
    }
}

/// Engraved divider line with brass end studs (replaces the 5 px tall `Horizontal-line-01.tc`).
pub fn divider(x: f32, y: f32, w: f32) {
    let yy = y + 2.0;
    draw_line(x + 4.0, yy, x + w - 4.0, yy, 1.0, Color::new(0.02, 0.02, 0.015, 0.85));
    draw_line(x + 4.0, yy + 1.0, x + w - 4.0, yy + 1.0, 1.0, Color::new(0.75, 0.68, 0.48, 0.45));
    let mid = Color::new(0.85, 0.72, 0.40, 0.55);
    draw_line(x + w * 0.25, yy + 0.5, x + w * 0.75, yy + 0.5, 1.0, mid);
    for ex in [x + 3.0, x + w - 3.0] {
        draw_poly(ex, yy + 0.5, 4, 3.2, 45.0, Color::new(0.0, 0.0, 0.0, 0.6));
        draw_poly(ex, yy, 4, 2.6, 45.0, Color::new(0.82, 0.68, 0.38, 1.0));
    }
}

/// Crisp grunge detail, vignette and film grain over a menu backdrop. The (blurry) original
/// `Bg.tc` underneath keeps the colour/vibe; this layer supplies all the high-frequency detail.
pub fn backdrop_overlay(sw: f32, sh: f32) {
    let sk = skin();
    let rect = [vec2(0.0, 0.0), vec2(sw, 0.0), vec2(sw, sh), vec2(0.0, sh)];
    fill_poly(&sk.grunge, &rect, TILE as f32, Color::new(1.0, 1.0, 1.0, 0.38), 0.0, sh, 0.0);
    vignette(sw, sh, 0.62);
    grain(sw, sh);
}

/// Radial darkening towards the screen edges.
pub fn vignette(sw: f32, sh: f32, strength: f32) {
    let (cx, cy) = (sw * 0.5, sh * 0.48);
    let segs = 48u16;
    let inner = Color::new(0.0, 0.0, 0.0, 0.0);
    let outer = Color::new(0.0, 0.0, 0.0, strength);
    let mut vertices = Vec::with_capacity(segs as usize * 2);
    for i in 0..segs {
        let a = i as f32 / segs as f32 * std::f32::consts::TAU;
        let (ca, sa) = (a.cos(), a.sin());
        vertices.push(Vertex::new(cx + ca * sw * 0.36, cy + sa * sh * 0.34, 0.0, 0.0, 0.0, inner));
        vertices.push(Vertex::new(cx + ca * sw * 0.80, cy + sa * sh * 0.80, 0.0, 0.0, 0.0, outer));
    }
    let mut indices = Vec::with_capacity(segs as usize * 6);
    for i in 0..segs {
        let j = (i + 1) % segs;
        let (a0, a1, b0, b1) = (i * 2, i * 2 + 1, j * 2, j * 2 + 1);
        indices.extend_from_slice(&[a0, a1, b1, a0, b1, b0]);
    }
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: None,
    });
}

/// Static film grain over the whole screen.
pub fn grain(sw: f32, sh: f32) {
    let sk = skin();
    let rect = [vec2(0.0, 0.0), vec2(sw, 0.0), vec2(sw, sh), vec2(0.0, sh)];
    fill_poly(&sk.grain, &rect, GRAIN_TILE as f32, WHITE, 0.0, sh, 0.0);
}

// ---------------------------------------------------------------------------------------------
// In-game HUD pieces
// ---------------------------------------------------------------------------------------------

/// Vertical gradient quad (`top` colour at the top edge, `bot` at the bottom).
pub fn vgrad(x: f32, y: f32, w: f32, h: f32, top: Color, bot: Color) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    draw_mesh(&Mesh {
        vertices: vec![
            Vertex::new(x, y, 0.0, 0.0, 0.0, top),
            Vertex::new(x + w, y, 0.0, 0.0, 0.0, top),
            Vertex::new(x + w, y + h, 0.0, 0.0, 0.0, bot),
            Vertex::new(x, y + h, 0.0, 0.0, 0.0, bot),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        texture: None,
    });
}

/// Horizontal gradient quad (`left` -> `right`).
pub fn hgrad(x: f32, y: f32, w: f32, h: f32, left: Color, right: Color) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    draw_mesh(&Mesh {
        vertices: vec![
            Vertex::new(x, y, 0.0, 0.0, 0.0, left),
            Vertex::new(x + w, y, 0.0, 0.0, 0.0, right),
            Vertex::new(x + w, y + h, 0.0, 0.0, 0.0, right),
            Vertex::new(x, y + h, 0.0, 0.0, 0.0, left),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        texture: None,
    });
}

/// A recessed well cut into the concrete: dark grunge floor, soft inner shadow falling from the
/// top-left lip and a thin catch-light on the lower-right lip (the `Game-overlay.tc` sockets).
pub fn inset_well(x: f32, y: f32, w: f32, h: f32, fill: Color) {
    if w < 3.0 || h < 3.0 {
        return;
    }
    let sk = skin();
    let pts = shape_points(Shape::Rect, x, y, w, h);
    let k = 0.55 + (fill.r + fill.g + fill.b) * 0.9;
    fill_poly(&sk.grunge, &pts, TILE as f32, Color::new(k, k * 0.98, k * 0.92, fill.a), y, h, -0.18);
    // Soft inner shadow (3 px falloff) from the top and left lips.
    let sh = (h * 0.5).min(7.0);
    vgrad(x + 1.0, y + 1.0, w - 2.0, sh, Color::new(0.0, 0.0, 0.0, 0.55 * fill.a), Color::new(0.0, 0.0, 0.0, 0.0));
    hgrad(x + 1.0, y + 1.0, sh.min(w * 0.3), h - 2.0, Color::new(0.0, 0.0, 0.0, 0.35 * fill.a), Color::new(0.0, 0.0, 0.0, 0.0));
    draw_line(x + 1.0, y + 0.5, x + w - 1.0, y + 0.5, 1.0, Color::new(0.02, 0.02, 0.015, 0.95 * fill.a));
    draw_line(x + 0.5, y + 1.0, x + 0.5, y + h - 1.0, 1.0, Color::new(0.02, 0.02, 0.015, 0.90 * fill.a));
    draw_line(x + 1.0, y + h - 0.5, x + w - 1.0, y + h - 0.5, 1.0, Color::new(0.92, 0.86, 0.70, 0.38 * fill.a));
    draw_line(x + w - 0.5, y + 1.0, x + w - 0.5, y + h - 1.0, 1.0, Color::new(0.92, 0.86, 0.70, 0.30 * fill.a));
}

/// Domed brass rivet.
pub fn rivet(x: f32, y: f32, r: f32) {
    draw_circle(x + r * 0.3, y + r * 0.4, r + 0.4, Color::new(0.0, 0.0, 0.0, 0.55));
    draw_circle(x, y, r, Color::new(0.50, 0.42, 0.25, 1.0));
    draw_circle(x - r * 0.15, y - r * 0.15, r * 0.72, Color::new(0.70, 0.60, 0.36, 1.0));
    draw_circle(x - r * 0.35, y - r * 0.35, r * 0.32, Color::new(1.0, 0.94, 0.74, 0.9));
}

/// Glossy enamel gauge: framed track, gradient fill with a specular stripe and tick marks every
/// `ticks` of the full length (0 = none). Used for HP / AP readouts.
pub fn gauge(x: f32, y: f32, w: f32, h: f32, frac: f32, col: Color, ticks: u32) {
    let frac = frac.clamp(0.0, 1.0);
    draw_rectangle(x - 1.0, y - 1.0, w + 2.0, h + 2.0, Color::new(0.02, 0.02, 0.015, 0.92 * col.a));
    vgrad(x, y, w, h, Color::new(0.10, 0.10, 0.08, col.a), Color::new(0.17, 0.16, 0.13, col.a));
    let fw = w * frac;
    if fw > 0.0 {
        let hi = Color::new((col.r * 1.25).min(1.0), (col.g * 1.25).min(1.0), (col.b * 1.25).min(1.0), col.a);
        let lo = Color::new(col.r * 0.55, col.g * 0.55, col.b * 0.55, col.a);
        vgrad(x, y, fw, h, hi, lo);
        draw_rectangle(x, y + (h * 0.18).max(0.5), fw, (h * 0.22).max(0.8), Color::new(1.0, 1.0, 1.0, 0.28 * col.a));
        draw_line(x + fw, y, x + fw, y + h, 1.0, Color::new(1.0, 0.97, 0.85, 0.55 * col.a));
    }
    if ticks > 1 {
        for i in 1..ticks {
            let tx = (x + w * i as f32 / ticks as f32).round() + 0.5;
            draw_line(tx, y, tx, y + h, 1.0, Color::new(0.0, 0.0, 0.0, 0.55 * col.a));
        }
    }
}

/// Stance icon (stand / kneel / prone): a bold soldier silhouette with helmet and rifle,
/// built from round-capped strokes so it stays crisp at any size.
pub fn stance_glyph(cx: f32, cy: f32, size: f32, stance: u8, col: Color) {
    let s = size / 20.0;
    let p = |x: f32, y: f32| vec2(cx + x * s, cy + y * s);
    let limb = |a: Vec2, b: Vec2, w: f32| {
        draw_line(a.x, a.y, b.x, b.y, w * s, col);
        draw_circle(a.x, a.y, w * s * 0.5, col);
        draw_circle(b.x, b.y, w * s * 0.5, col);
    };
    let helmet = |c: Vec2| {
        draw_circle(c.x, c.y + 0.6 * s, 2.3 * s, col);
        // Brim: a flat ellipse under the dome.
        draw_ellipse(c.x, c.y + 0.2 * s, 3.4 * s, 1.1 * s, 0.0, col);
    };
    match stance {
        0 => {
            helmet(p(0.0, -8.0));
            limb(p(0.0, -5.0), p(0.2, 2.0), 4.2); // torso
            limb(p(0.2, 2.0), p(-1.8, 9.2), 3.0);
            limb(p(0.2, 2.0), p(2.4, 9.2), 3.0);
            limb(p(0.0, -3.6), p(4.0, -1.2), 2.4); // arm
            limb(p(-1.5, 0.5), p(8.0, -6.5), 1.5); // rifle (port arms)
        }
        1 => {
            helmet(p(-1.0, -5.5));
            limb(p(-1.0, -2.6), p(-1.6, 3.4), 4.2);
            limb(p(-1.6, 3.4), p(4.0, 3.8), 3.0); // thigh
            limb(p(4.0, 3.8), p(4.4, 9.2), 3.0); // shin (front leg)
            limb(p(-1.6, 3.4), p(-5.0, 9.0), 3.0); // knee down
            limb(p(-5.0, 9.0), p(-1.8, 9.2), 2.6);
            limb(p(-0.6, -1.4), p(4.5, -2.2), 2.4);
            limb(p(-2.5, -0.6), p(9.0, -3.4), 1.5); // rifle aimed
        }
        _ => {
            helmet(p(-7.2, 3.2));
            limb(p(-4.4, 5.6), p(4.0, 6.6), 4.2);
            limb(p(4.0, 6.6), p(10.0, 7.8), 3.0);
            limb(p(-5.0, 6.4), p(-9.0, 8.6), 2.4); // elbow
            limb(p(-10.0, 5.4), p(-1.0, 4.6), 1.5); // rifle
        }
    }
}

/// Order icons for the HUD action buttons: 0 move (boot-print arrow), 1 fire (crosshair),
/// 2 watch (eye), 3 aim (+ scope), 4 reload (magazine with arrow), 5 end turn (hourglass).
pub fn order_icon(kind: u8, cx: f32, cy: f32, size: f32, col: Color) {
    let s = size / 20.0;
    let lw = 2.0 * s;
    let ln = |x0: f32, y0: f32, x1: f32, y1: f32, w: f32| draw_line(cx + x0 * s, cy + y0 * s, cx + x1 * s, cy + y1 * s, w, col);
    match kind {
        0 => {
            // Chevron arrow pointing right with a trailing dash.
            ln(-8.0, 0.0, 4.0, 0.0, lw * 1.2);
            draw_triangle(vec2(cx + 9.0 * s, cy), vec2(cx + 2.0 * s, cy - 6.0 * s), vec2(cx + 2.0 * s, cy + 6.0 * s), col);
        }
        1 => {
            draw_circle_lines(cx, cy, 6.5 * s, lw, col);
            ln(-10.0, 0.0, -3.5, 0.0, lw);
            ln(3.5, 0.0, 10.0, 0.0, lw);
            ln(0.0, -10.0, 0.0, -3.5, lw);
            ln(0.0, 3.5, 0.0, 10.0, lw);
            draw_circle(cx, cy, 1.4 * s, col);
        }
        2 => {
            // Almond eye outline + iris.
            let n = 14;
            for i in 0..n {
                let t0 = i as f32 / n as f32 * std::f32::consts::PI;
                let t1 = (i + 1) as f32 / n as f32 * std::f32::consts::PI;
                let p = |t: f32, sgn: f32| vec2(cx - 9.0 * s * t.cos(), cy - sgn * 5.0 * s * t.sin());
                for sgn in [1.0, -1.0] {
                    let (a, b) = (p(t0, sgn), p(t1, sgn));
                    draw_line(a.x, a.y, b.x, b.y, lw, col);
                }
            }
            draw_circle(cx, cy, 3.2 * s, col);
            draw_circle(cx - 1.0 * s, cy - 1.0 * s, 1.0 * s, Color::new(0.0, 0.0, 0.0, 0.5 * col.a));
        }
        3 => {
            draw_circle_lines(cx - 1.5 * s, cy, 5.0 * s, lw, col);
            ln(-1.5, -7.0, -1.5, 7.0, lw * 0.6);
            ln(-8.5, 0.0, 5.5, 0.0, lw * 0.6);
            ln(6.0, -6.5, 6.0, -1.5, lw);
            ln(3.5, -4.0, 8.5, -4.0, lw);
        }
        4 => {
            // Curved magazine + circular arrow.
            draw_rectangle(cx - 7.0 * s, cy - 6.0 * s, 5.0 * s, 12.0 * s, col);
            let n = 10;
            for i in 0..n {
                let t0 = -0.6 + i as f32 / n as f32 * 4.2;
                let t1 = -0.6 + (i + 1) as f32 / n as f32 * 4.2;
                draw_line(cx + 4.0 * s + 5.0 * s * t0.cos(), cy + 5.0 * s * t0.sin(), cx + 4.0 * s + 5.0 * s * t1.cos(), cy + 5.0 * s * t1.sin(), lw, col);
            }
            let te: f32 = 3.6;
            let tip = vec2(cx + 4.0 * s + 5.0 * s * te.cos(), cy + 5.0 * s * te.sin());
            draw_triangle(tip + vec2(-3.0 * s, 0.5 * s), tip + vec2(3.0 * s, 0.5 * s), tip + vec2(0.0, 4.0 * s), col);
        }
        _ => {
            ln(-6.0, -8.0, 6.0, -8.0, lw * 1.2);
            ln(-6.0, 8.0, 6.0, 8.0, lw * 1.2);
            draw_triangle(vec2(cx - 5.0 * s, cy - 7.0 * s), vec2(cx + 5.0 * s, cy - 7.0 * s), vec2(cx, cy), col);
            ln(-5.0, 7.0, 0.0, 0.0, lw * 0.7);
            ln(5.0, 7.0, 0.0, 0.0, lw * 0.7);
            draw_triangle(vec2(cx - 3.0 * s, cy + 7.0 * s), vec2(cx + 3.0 * s, cy + 7.0 * s), vec2(cx, cy + 3.0 * s), col);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_tiles_seamlessly() {
        // Opposite edges of the unit square must sample the same lattice values.
        for i in 0..16 {
            let t = i as f32 / 16.0;
            assert!((fbm(0.0, t, 4, 4, 4, 9) - fbm(1.0, t, 4, 4, 4, 9)).abs() < 1e-4);
            assert!((fbm(t, 0.0, 6, 1, 3, 9) - fbm(t, 1.0, 6, 1, 3, 9)).abs() < 1e-4);
        }
    }

    #[test]
    fn shapes_are_clockwise() {
        for shape in [Shape::Rect, Shape::Tab, Shape::SoftLeft, Shape::SoftRight, Shape::Torn] {
            let p = shape_points(shape, 10.0, 20.0, 300.0, 44.0);
            let area: f32 = (0..p.len()).map(|i| {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                a.x * b.y - b.x * a.y
            }).sum();
            // Positive shoelace area in y-down screen space == clockwise on screen.
            assert!(area > 0.0, "shape not clockwise");
        }
    }
}
